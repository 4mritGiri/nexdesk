//! Clipboard sync (text and PNG images) over X11 (also works on Wayland desktops through XWayland).
//! Reuses the selection transport of `nexdesk-clipboard`. Clipboard contents are never logged.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use nexdesk_clipboard::transport::{Provider, Reply, Transport, TransportEvent};
use nexdesk_clipboard::X11Transport;

use super::{Image, Last};
use crate::wire::{Msg, MAX_CLIP, MAX_CLIP_IMAGE};

const READ_TOKEN: u64 = 1;
const READ_IMAGE: u64 = 2;
const TEXT_TARGETS: [&str; 3] = ["UTF8_STRING", "text/plain;charset=utf-8", "text/plain"];
const PNG: &str = "image/png";

struct Text(Vec<u8>);
impl Provider for Text {
    fn request(&self, target: &str, reply: Reply) {
        reply(TEXT_TARGETS.contains(&target).then(|| self.0.clone()));
    }
}

struct Png(Vec<u8>);
impl Provider for Png {
    fn request(&self, target: &str, reply: Reply) {
        reply((target == PNG).then(|| self.0.clone()));
    }
}

pub struct ClipSync {
    transport: Arc<X11Transport>,
    last: Arc<Mutex<Option<Last>>>,
    stop: Arc<AtomicBool>,
}

impl ClipSync {
    /// Watch the local clipboard; every new text is sent as `Msg::Clip`, every new picture as
    /// `Msg::ClipImage`, through `out`.
    pub fn start(out: Sender<Msg>) -> Result<Self, String> {
        let (ev_tx, ev_rx) = channel::<TransportEvent>();
        let ev_tx = Mutex::new(ev_tx);
        let transport = Arc::new(X11Transport::spawn(Arc::new(move |e| {
            let _ = ev_tx.lock().map(|t| t.send(e));
        }))?);
        let last: Arc<Mutex<Option<Last>>> = Arc::new(Mutex::new(None));
        let stop = Arc::new(AtomicBool::new(false));
        {
            let (transport, last, stop) = (transport.clone(), last.clone(), stop.clone());
            std::thread::Builder::new()
                .name("clip-sync".into())
                .spawn(move || {
                    while !stop.load(Ordering::Relaxed) {
                        match ev_rx.recv_timeout(Duration::from_millis(500)) {
                            Ok(TransportEvent::OwnerChanged(t)) => {
                                if t.iter().any(|x| x == "UTF8_STRING") {
                                    transport.read(READ_TOKEN, "UTF8_STRING");
                                } else if t.iter().any(|x| x == PNG) {
                                    transport.read(READ_IMAGE, PNG);
                                }
                            }
                            Ok(TransportEvent::ReadDone {
                                token: READ_TOKEN,
                                result: Ok(bytes),
                            }) => {
                                if bytes.is_empty() || bytes.len() > MAX_CLIP {
                                    continue;
                                }
                                let Ok(text) = String::from_utf8(bytes) else {
                                    continue;
                                };
                                let mut l = last.lock().unwrap_or_else(|e| e.into_inner());
                                let now = Some(Last::Text(text.clone()));
                                if *l != now {
                                    *l = now;
                                    drop(l);
                                    if out.send(Msg::Clip(text)).is_err() {
                                        break;
                                    }
                                }
                            }
                            Ok(TransportEvent::ReadDone {
                                token: READ_IMAGE,
                                result: Ok(png),
                            }) => {
                                if png.len() > MAX_CLIP_IMAGE {
                                    continue;
                                }
                                let Some(img) = Image::from_png(&png) else {
                                    continue;
                                };
                                let now = Some(Last::Image(img.key()));
                                let mut l = last.lock().unwrap_or_else(|e| e.into_inner());
                                if *l != now {
                                    *l = now;
                                    drop(l);
                                    if out.send(Msg::ClipImage(png)).is_err() {
                                        break;
                                    }
                                }
                            }
                            Ok(_) | Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                            Err(_) => break,
                        }
                    }
                })
                .map_err(|e| e.to_string())?;
        }
        transport.query();
        Ok(Self {
            transport,
            last,
            stop,
        })
    }

    /// The other side copied `text`: make it the local clipboard.
    pub fn set_remote(&self, text: String) {
        if text.is_empty() || text.len() > MAX_CLIP {
            return;
        }
        {
            let mut l = self.last.lock().unwrap_or_else(|e| e.into_inner());
            let now = Some(Last::Text(text.clone()));
            if *l == now {
                return;
            }
            *l = now;
        }
        self.transport.own(
            TEXT_TARGETS.iter().map(|s| s.to_string()).collect(),
            Arc::new(Text(text.into_bytes())),
        );
    }

    /// The other side copied a picture: check it, re-encode it and make it the local clipboard.
    pub fn set_remote_image(&self, png: Vec<u8>) {
        let Some(img) = Image::from_png(&png) else {
            return;
        };
        let Some(clean) = img.to_png() else {
            return;
        };
        {
            let mut l = self.last.lock().unwrap_or_else(|e| e.into_inner());
            let now = Some(Last::Image(img.key()));
            if *l == now {
                return;
            }
            *l = now;
        }
        self.transport
            .own(vec![PNG.to_string()], Arc::new(Png(clean)));
    }
}

impl Drop for ClipSync {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::Receiver;

    struct Bytes(&'static str, Vec<u8>);
    impl Provider for Bytes {
        fn request(&self, target: &str, reply: Reply) {
            reply((target == self.0).then(|| self.1.clone()));
        }
    }

    fn picture(seed: u8) -> Image {
        Image {
            w: 4,
            h: 3,
            rgba: (0..48u8).map(|i| i.wrapping_mul(seed)).collect(),
        }
    }

    fn other_app() -> (X11Transport, Receiver<TransportEvent>) {
        let (tx, rx) = channel();
        let tx = Mutex::new(tx);
        let t = X11Transport::spawn(Arc::new(move |e| {
            let _ = tx.lock().map(|t| t.send(e));
        }))
        .expect("transport");
        (t, rx)
    }

    /// Run under xvfb-run; skipped without DISPLAY.
    #[test]
    fn pictures_go_both_ways_and_garbage_is_dropped() {
        if std::env::var_os("DISPLAY").is_none() {
            eprintln!("no DISPLAY, skipping");
            return;
        }
        let (out, from_sync) = channel();
        let sync = ClipSync::start(out).expect("clip sync");
        let (app, app_events) = other_app();

        // a local app copies a picture: it goes to the other side as PNG
        let a = picture(3);
        app.own(
            vec![PNG.into()],
            Arc::new(Bytes(PNG, a.to_png().expect("png"))),
        );
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let got = loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            match from_sync.recv_timeout(left).expect("picture never sent") {
                Msg::ClipImage(png) => break png,
                _ => continue,
            }
        };
        assert!(Image::from_png(&got).expect("valid PNG").rgba == a.rgba);

        // garbage from the other side never reaches the local clipboard
        sync.set_remote_image(b"\x89PNG\r\n\x1a\ngarbage".to_vec());
        // a picture from the other side becomes the local clipboard
        let b = picture(7);
        sync.set_remote_image(b.to_png().expect("png"));
        std::thread::sleep(Duration::from_millis(300));
        app.read(9, PNG);
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let read = loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            match app_events.recv_timeout(left).expect("no read result") {
                TransportEvent::ReadDone { token: 9, result } => break result.expect("read"),
                _ => continue,
            }
        };
        assert!(Image::from_png(&read).expect("valid PNG").rgba == b.rgba);

        // and it is not echoed back to where it came from
        while let Ok(m) = from_sync.recv_timeout(Duration::from_millis(500)) {
            assert!(!matches!(m, Msg::ClipImage(_)), "picture echoed back");
        }
    }
}
