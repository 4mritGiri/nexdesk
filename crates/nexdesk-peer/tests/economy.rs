//! Slow-connection picture on a real (virtual) X server: a viewer that shows frames late gets the grey
//! picture and a chat line saying why; when it keeps up again, colour comes back.
//! Run with: NEXDESK_BACKEND=x11 xvfb-run -a cargo test -p nexdesk-peer --test economy.
// They share a desktop through an X server (Xvfb), so they run on Linux only.
#![cfg(target_os = "linux")]
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use nexdesk_crypto::Identity;
use nexdesk_peer::host::{run, Policy};
use nexdesk_peer::wire::unpack_pixels;
use nexdesk_peer::{client, Msg};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ChangeWindowAttributesAux, ConnectionExt as _};

/// Keeps repainting the screen in changing colours so every grab finds changes.
fn repaint(stop: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        let (xc, n) = x11rb::connect(None).unwrap();
        let root = xc.setup().roots[n].root;
        let mut c = 0x0040_80c0u32;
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
    });
}

fn grey(m: &Msg) -> Option<bool> {
    let Msg::Tile { w, h, lz4, .. } = m else {
        return None;
    };
    let px = unpack_pixels(lz4, *w, *h).ok()?;
    Some(px.chunks_exact(4).all(|p| p[0] == p[1] && p[1] == p[2]))
}

#[test]
fn a_slow_viewer_gets_the_grey_picture_and_colour_comes_back() {
    if std::env::var_os("DISPLAY").is_none() {
        eprintln!("no DISPLAY, skipping");
        return;
    }
    let agent = Identity::generate().unwrap();
    let pinned = agent.public().fingerprint();
    let viewer = Identity::generate().unwrap();
    let policy = Policy::new(
        true,
        false,
        vec![viewer.public().fingerprint_string()],
        None,
    );
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap().to_string();
    std::thread::spawn(move || run(l, Arc::new(agent), Arc::new(policy), |_| {}));
    let stop = Arc::new(AtomicBool::new(false));
    repaint(stop.clone());

    let (mut reader, mut writer, _) =
        client::connect(&addr, viewer, |p| p.fingerprint() == pinned).unwrap();
    // read on another thread, so acknowledgements go out on time even while the agent waits
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        while let Ok(m) = reader.recv() {
            if tx.send(m).is_err() {
                break;
            }
        }
    });
    let next = || rx.recv_timeout(Duration::from_millis(50)).ok();
    let mut last_frame = 0u32;
    let mut acked_at = Instant::now();

    // a slow link: frames are shown (acknowledged) only twice a second
    let t = Instant::now();
    let mut slow_said = false;
    let mut colour_seen = false;
    while !slow_said {
        assert!(
            t.elapsed() < Duration::from_secs(20),
            "the grey picture never came"
        );
        match next() {
            Some(Msg::FrameEnd(n)) => last_frame = last_frame.max(n),
            Some(Msg::Chat(c)) if c.contains("connection is slow") => slow_said = true,
            Some(m) => colour_seen |= grey(&m) == Some(false),
            None => {}
        }
        if acked_at.elapsed() >= Duration::from_millis(500) && last_frame > 0 {
            writer.send(&Msg::FrameAck(last_frame)).unwrap();
            acked_at = Instant::now();
        }
    }
    assert!(colour_seen, "colour before the switch");

    // the next tiles are grey; now keep up with every frame, starting with the ones still unconfirmed
    writer.send(&Msg::FrameAck(last_frame)).unwrap();
    let t = Instant::now();
    let (mut grey_tiles, mut back) = (0, false);
    while !back {
        assert!(
            t.elapsed() < Duration::from_secs(30),
            "colour never came back"
        );
        match next() {
            Some(Msg::FrameEnd(n)) => writer.send(&Msg::FrameAck(n)).unwrap(),
            Some(Msg::Chat(c)) if c.contains("fast again") => back = true,
            Some(m) => {
                if let Some(g) = grey(&m) {
                    assert!(g, "only grey tiles while the economy picture is on");
                    grey_tiles += 1;
                }
            }
            None => {}
        }
    }
    assert!(grey_tiles > 0);
    stop.store(true, Ordering::Relaxed);
}
