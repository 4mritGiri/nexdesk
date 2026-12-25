//! Flow control: the agent keeps only a few screen updates in flight and the viewer's acknowledgements release more.
//! Run with: xvfb-run -a cargo test -p nexdesk-peer --test flow. Skipped (passes) when no DISPLAY is available.
// They share a desktop through an X server (Xvfb), so they run on Linux only.
#![cfg(target_os = "linux")]
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use nexdesk_crypto::Identity;
use nexdesk_peer::host::{run, Policy};
use nexdesk_peer::{client, Msg};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ChangeWindowAttributesAux, ConnectionExt as _};

fn start_agent(viewer_fp: String) -> (String, nexdesk_crypto::IdentityPublic) {
    let id = Identity::generate().unwrap();
    let public = id.public().clone();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap().to_string();
    let policy = Policy::new(true, false, vec![viewer_fp], None);
    std::thread::spawn(move || run(l, Arc::new(id), Arc::new(policy), |_| {}));
    (addr, public)
}

/// Keeps repainting the whole screen so every grab finds changes.
fn repaint(stop: Arc<AtomicBool>) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let (xc, n) = x11rb::connect(None).unwrap();
        let root = xc.setup().roots[n].root;
        let mut c = 0u32;
        while !stop.load(Ordering::Relaxed) {
            c = c.wrapping_add(0x0003_0507);
            let _ = xc.change_window_attributes(
                root,
                &ChangeWindowAttributesAux::new().background_pixel(c & 0x00ff_ffff),
            );
            let _ = xc.clear_area(false, root, 0, 0, 0, 0);
            let _ = xc.flush();
            std::thread::sleep(Duration::from_millis(10));
        }
    })
}

/// Connect a viewer and return a channel of everything the agent sends, plus the writer.
fn viewer(
    addr: &str,
    id: Identity,
    pinned: [u8; 32],
) -> (mpsc::Receiver<Msg>, nexdesk_peer::Writer) {
    let (mut reader, writer, _) = client::connect(addr, id, |p| p.fingerprint() == pinned).unwrap();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        while let Ok(m) = reader.recv() {
            if tx.send(m).is_err() {
                break;
            }
        }
    });
    (rx, writer)
}

fn count_frames(rx: &mpsc::Receiver<Msg>, window: Duration, mut on_frame: impl FnMut(u32)) -> u32 {
    let end = Instant::now() + window;
    let mut n = 0;
    while let Some(left) = end.checked_duration_since(Instant::now()) {
        if let Ok(Msg::FrameEnd(k)) = rx.recv_timeout(left) {
            n += 1;
            on_frame(k);
        }
    }
    n
}

#[test]
fn agent_waits_for_acknowledgements_and_resumes_when_they_come() {
    if std::env::var_os("DISPLAY").is_none() {
        eprintln!("no DISPLAY, skipping");
        return;
    }
    let me = Identity::generate().unwrap();
    let (addr, agent) = start_agent(me.public().fingerprint_string());
    let stop = Arc::new(AtomicBool::new(false));
    let painter = repaint(stop.clone());
    let (rx, mut writer) = viewer(&addr, me, agent.fingerprint());

    // a viewer that never acknowledges gets only a few updates, not a stream of them
    let silent = count_frames(&rx, Duration::from_millis(1500), |_| {});
    assert!(
        (1..=3).contains(&silent),
        "an agent without acknowledgements sent {silent} updates in 1.5 s"
    );

    // acknowledging releases more: first what was already received, then each new update as it arrives
    let _ = writer.send(&Msg::FrameAck(silent));
    let live = count_frames(&rx, Duration::from_millis(2000), |k| {
        let _ = writer.send(&Msg::FrameAck(k));
    });
    assert!(live >= 3, "acknowledged viewer saw only {live} updates");

    stop.store(true, Ordering::Relaxed);
    let _ = painter.join();
}
