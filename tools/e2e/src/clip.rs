//! The local clipboard for scenarios (`copy`, `copy-files`, `expect-clipboard`), through
//! NexDesk's own X11 selection code: the harness plays "another application" on the desktop.

use std::path::Path;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use nexdesk_clipboard::transport::{Provider, Reply, Transport, TransportEvent};
use nexdesk_clipboard::X11Transport;

pub struct Clip {
    t: X11Transport,
    rx: Receiver<TransportEvent>,
    token: u64,
}

/// Serves the same bytes for every target it offers.
struct Fixed(Vec<(String, Vec<u8>)>);

impl Provider for Fixed {
    fn request(&self, target: &str, reply: Reply) {
        reply(self.0.iter().find(|(t, _)| t == target).map(|(_, d)| d.clone()))
    }
}

/// `file://` URI of an absolute path (bytes outside the safe set are %-escaped).
fn uri(path: &Path) -> String {
    let mut s = String::from("file://");
    for &b in path.as_os_str().as_encoded_bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) {
            s.push(b as char);
        } else {
            s.push_str(&format!("%{b:02X}"));
        }
    }
    s
}

impl Clip {
    pub fn new() -> Result<Self> {
        let (tx, rx) = channel();
        let tx = Mutex::new(tx);
        let t = X11Transport::spawn(Arc::new(move |e| {
            let _ = tx.lock().map(|tx| tx.send(e));
        }))
        .map_err(|e| anyhow::anyhow!("clipboard: {e}"))?;
        Ok(Self { t, rx, token: 0 })
    }

    /// Copy `text`, like Ctrl+C in a text editor.
    pub fn copy_text(&self, text: &str) {
        let b = text.as_bytes().to_vec();
        let targets = ["UTF8_STRING", "text/plain;charset=utf-8", "STRING", "TEXT"];
        let data = targets.iter().map(|t| (t.to_string(), b.clone())).collect();
        self.t.own(
            targets.iter().map(|t| t.to_string()).collect(),
            Arc::new(Fixed(data)),
        );
    }

    /// Copy a PNG image, like Ctrl+C in an image editor.
    pub fn copy_image(&self, png: Vec<u8>) {
        self.t
            .own(vec!["image/png".into()], Arc::new(Fixed(vec![("image/png".into(), png)])));
    }

    /// Wait until the clipboard holds a PNG of `w` x `h`; returns its RGB pixels.
    pub fn expect_image(&mut self, w: u32, h: u32, ms: u64) -> Result<image::RgbImage> {
        let t = Instant::now();
        let mut last = String::from("no image");
        loop {
            self.token += 1;
            let token = self.token;
            self.t.read(token, "image/png");
            let until = Instant::now() + Duration::from_secs(5);
            while let Some(left) = until.checked_duration_since(Instant::now()) {
                match self.rx.recv_timeout(left) {
                    Ok(TransportEvent::ReadDone { token: tk, result }) if tk == token => {
                        if let Ok(bytes) = result {
                            match image::load_from_memory_with_format(&bytes, image::ImageFormat::Png) {
                                Ok(img) if img.width() == w && img.height() == h => {
                                    println!(
                                        "  clipboard has a {w}x{h} image after {} ms",
                                        t.elapsed().as_millis()
                                    );
                                    return Ok(img.to_rgb8());
                                }
                                Ok(img) => last = format!("a {}x{} image", img.width(), img.height()),
                                Err(e) => last = format!("unreadable PNG ({e})"),
                            }
                        }
                        break;
                    }
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
            if t.elapsed() > Duration::from_millis(ms) {
                bail!("the clipboard did not get a {w}x{h} image within {ms} ms (it has {last})");
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    /// Copy files, like Ctrl+C in a file manager.
    pub fn copy_files(&self, paths: &[&Path]) -> Result<()> {
        for p in paths {
            if !p.is_absolute() || !p.exists() {
                bail!("{} is not an existing absolute path", p.display());
            }
        }
        let uris: Vec<String> = paths.iter().map(|p| uri(p)).collect();
        let list = uris.iter().map(|u| format!("{u}\r\n")).collect::<String>();
        let gnome = format!("copy\n{}", uris.join("\n"));
        self.t.own(
            vec!["x-special/gnome-copied-files".into(), "text/uri-list".into()],
            Arc::new(Fixed(vec![
                ("x-special/gnome-copied-files".into(), gnome.into_bytes()),
                ("text/uri-list".into(), list.into_bytes()),
            ])),
        );
        Ok(())
    }

    /// The clipboard's text now (the owner is asked; `None` when it has none).
    fn read_text(&mut self) -> Option<String> {
        self.token += 1;
        let token = self.token;
        self.t.read(token, "UTF8_STRING");
        let until = Instant::now() + Duration::from_secs(5);
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            match self.rx.recv_timeout(left) {
                Ok(TransportEvent::ReadDone { token: t, result }) if t == token => {
                    return result
                        .ok()
                        .map(|b| String::from_utf8_lossy(&b).into_owned());
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
        None
    }

    /// Wait until the clipboard holds a text containing `want`.
    pub fn expect_text(&mut self, want: &str, ms: u64) -> Result<()> {
        let t = Instant::now();
        let mut last = None;
        loop {
            if let Some(s) = self.read_text() {
                if s.contains(want) {
                    println!("  clipboard has \"{want}\" after {} ms", t.elapsed().as_millis());
                    return Ok(());
                }
                last = Some(s);
            }
            if t.elapsed() > Duration::from_millis(ms) {
                return Err(anyhow::anyhow!(
                    "the clipboard did not get \"{want}\" within {ms} ms (it has {})",
                    last.map_or("no text".into(), |s| format!("{s:?}"))
                ))
                .context("expect-clipboard");
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}
