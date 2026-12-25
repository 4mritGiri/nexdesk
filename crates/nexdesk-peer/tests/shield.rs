//! Scam shield on a real (virtual) X server: the person at the agent ends a session and blocks the
//! viewer, which is then refused even though it is on the allow list.
//! Run with: xvfb-run -a cargo test -p nexdesk-peer --test shield. Skipped without DISPLAY.
// They share a desktop through an X server (Xvfb), so they run on Linux only.
#![cfg(target_os = "linux")]
use std::net::TcpListener;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use nexdesk_crypto::Identity;
use nexdesk_peer::host::{run, Policy};
use nexdesk_peer::{client, Msg};

#[test]
fn stop_and_block_ends_the_session_and_keeps_that_viewer_out() {
    if std::env::var_os("DISPLAY").is_none() {
        eprintln!("no DISPLAY, skipping");
        return;
    }
    let agent = Identity::generate().unwrap();
    let pinned = agent.public().fingerprint();
    let viewer = Identity::generate().unwrap();
    let viewer_seed = viewer.to_seeds();
    let fp = viewer.public().fingerprint_string();

    let mut policy = Policy::new(false, false, vec![fp.clone()], None);
    let sessions = Arc::new(AtomicU32::new(0));
    let s2 = sessions.clone();
    policy.on_session = Some(Arc::new(move |f: Option<&str>| {
        if f.is_some() {
            s2.fetch_add(1, Ordering::SeqCst);
        }
    }));
    let policy = Arc::new(policy);
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap().to_string();
    {
        let policy = policy.clone();
        std::thread::spawn(move || run(l, Arc::new(agent), policy, |_| {}));
    }
    assert_eq!(
        policy.end_session(true).unwrap(),
        None,
        "nobody connected yet"
    );

    let (mut reader, _writer, _) =
        client::connect(&addr, viewer, |p| p.fingerprint() == pinned).unwrap();
    let first = reader.recv().unwrap();
    assert!(matches!(first, Msg::Hello { .. }), "{first:?}");
    let t = Instant::now();
    while sessions.load(Ordering::SeqCst) == 0 {
        assert!(
            t.elapsed() < Duration::from_secs(5),
            "session never reported"
        );
        std::thread::sleep(Duration::from_millis(20));
    }

    assert_eq!(policy.end_session(true).unwrap(), Some(fp.clone()));
    let t = Instant::now();
    let bye = loop {
        assert!(t.elapsed() < Duration::from_secs(5), "session did not end");
        match reader.recv() {
            Ok(Msg::Bye(reason)) => break Some(reason),
            Ok(_) => continue,
            Err(_) => break None, // closed right after the Bye
        }
    };
    if let Some(reason) = bye {
        assert!(reason.contains("ended the session"), "{reason}");
    }

    // the same viewer again: on the allow list, inside the reconnect grace, and still refused
    std::thread::sleep(Duration::from_millis(600));
    let again = Identity::from_seed_bytes(&*viewer_seed).unwrap();
    let r = client::connect(&addr, again, |p| p.fingerprint() == pinned);
    let refused = match r {
        Err(_) => true,
        Ok((mut rd, _w, _)) => rd.recv().is_err(),
    };
    assert!(refused, "a blocked viewer must not get back in");
    assert_eq!(sessions.load(Ordering::SeqCst), 1, "no second session");
}
