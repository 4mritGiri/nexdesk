//! Clipboard sync (text and images) on Windows and macOS: the system clipboard is polled twice a second.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::{Image, Last};
use crate::wire::{Msg, MAX_CLIP};

enum Set {
    Text(String),
    Image(Image),
}

pub struct ClipSync {
    last: Arc<Mutex<Option<Last>>>,
    set: Sender<Set>,
    stop: Arc<AtomicBool>,
}

impl ClipSync {
    /// Watch the local clipboard; every new text is sent as `Msg::Clip`, every new picture as
    /// `Msg::ClipImage`, through `out`.
    pub fn start(out: Sender<Msg>) -> Result<Self, String> {
        let last: Arc<Mutex<Option<Last>>> = Arc::new(Mutex::new(None));
        let stop = Arc::new(AtomicBool::new(false));
        let (set, set_rx) = channel::<Set>();
        let (ready_tx, ready_rx) = channel::<Result<(), String>>();
        {
            let (last, stop) = (last.clone(), stop.clone());
            std::thread::Builder::new()
                .name("clip-sync".into())
                .spawn(move || {
                    let mut cb = match arboard::Clipboard::new() {
                        Ok(c) => {
                            let _ = ready_tx.send(Ok(()));
                            c
                        }
                        Err(e) => {
                            let _ = ready_tx.send(Err(e.to_string()));
                            return;
                        }
                    };
                    while !stop.load(Ordering::Relaxed) {
                        while let Ok(s) = set_rx.try_recv() {
                            let _ = match s {
                                Set::Text(text) => cb.set_text(text),
                                Set::Image(img) => cb.set_image(arboard::ImageData {
                                    width: img.w as usize,
                                    height: img.h as usize,
                                    bytes: img.rgba.into(),
                                }),
                            };
                        }
                        // what is on the clipboard now, and the message for the other side (none when
                        // it cannot be sent, e.g. a picture too big)
                        let found = match cb.get_text() {
                            Ok(text) if !text.is_empty() => {
                                let msg = (text.len() <= MAX_CLIP).then(|| Msg::Clip(text.clone()));
                                Some((Last::Text(text), msg))
                            }
                            _ => cb.get_image().ok().and_then(|d| {
                                let img = Image {
                                    w: u32::try_from(d.width).ok()?,
                                    h: u32::try_from(d.height).ok()?,
                                    rgba: d.bytes.into_owned(),
                                };
                                let now = Last::Image(img.key());
                                // encode only a picture not seen yet
                                let l = last.lock().unwrap_or_else(|e| e.into_inner());
                                if l.as_ref() == Some(&now) {
                                    return None;
                                }
                                drop(l);
                                Some((now, img.to_png().map(Msg::ClipImage)))
                            }),
                        };
                        if let Some((now, msg)) = found {
                            let mut l = last.lock().unwrap_or_else(|e| e.into_inner());
                            if l.as_ref() != Some(&now) {
                                *l = Some(now);
                                drop(l);
                                if let Some(m) = msg {
                                    if out.send(m).is_err() {
                                        break;
                                    }
                                }
                            }
                        }
                        std::thread::sleep(Duration::from_millis(500));
                    }
                })
                .map_err(|e| e.to_string())?;
        }
        ready_rx.recv().map_err(|e| e.to_string())??;
        Ok(Self { last, set, stop })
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
        let _ = self.set.send(Set::Text(text));
    }

    /// The other side copied a picture: check it and make it the local clipboard.
    pub fn set_remote_image(&self, png: Vec<u8>) {
        let Some(img) = Image::from_png(&png) else {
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
        let _ = self.set.send(Set::Image(img));
    }
}

impl Drop for ClipSync {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
