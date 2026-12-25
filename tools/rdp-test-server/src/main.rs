//! `nexdesk-test-rdp --port N --cert C.pem --key K.pem [--user U --password P] [--nla]
//!  [--files DIR] [--slow-ms N] [--uploads DIR]`
//!
//! Keys pressed in the client control it: **F6** plays a one second beep, **F7** copies an image and **F8** a text on the
//! "remote computer",
//! **F9** puts the files of DIR on the remote clipboard
//! (as if copied in Explorer), **F12** drops the connection without a goodbye (a network
//! failure, for the reconnect test). `--slow-ms` delays every file chunk.
//!
//! A test server for the GUI end-to-end harness (`scripts/e2e.sh`): it listens on
//! 127.0.0.1 only, accepts one fixed account, shows a test pattern with a square that moves
//! ten times a second, and prints every input event on stdout (`key 0x1e down`,
//! `mouse left down`, ...) so a scenario can check what reached the "remote computer".

use std::num::{NonZeroU16, NonZeroUsize};
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use bytes::Bytes;
use ironrdp_server::{
    BitmapUpdate, Credentials, DesktopSize, DisplayUpdate, KeyboardEvent, MouseEvent, PixelFormat,
    RdpServer, RdpServerDisplay, RdpServerDisplayUpdates, RdpServerInputHandler, TlsIdentityCtx,
};
use tokio::sync::mpsc;

mod clip;
mod sound;

const F6: u8 = 0x40;
const F7: u8 = 0x41;
const F8: u8 = 0x42;
const F9: u8 = 0x43;
const F12: u8 = 0x58;

struct Input {
    sound: sound::Ready,
    events: clip::Events,
    files: clip::Files,
}

impl RdpServerInputHandler for Input {
    fn keyboard(&mut self, event: KeyboardEvent) {
        match event {
            KeyboardEvent::Pressed { code, extended } => {
                println!("key {code:#04x}{} down", if extended { " ext" } else { "" });
                match code {
                    F6 => sound::beep(&self.events, &self.sound),
                    F7 => clip::offer_image(&self.events),
                    F8 => clip::offer_text(&self.events),
                    F9 => clip::offer(&self.events, &self.files),
                    F12 => {
                        println!("dropping the connection");
                        clip::send(
                            &self.events,
                            ironrdp_server::ServerEvent::Quit("test drop".into()),
                        );
                    }
                    _ => {}
                }
            }
            KeyboardEvent::Released { code, extended } => {
                println!("key {code:#04x}{} up", if extended { " ext" } else { "" })
            }
            KeyboardEvent::UnicodePressed(c) => println!("unicode {c:#06x} down"),
            KeyboardEvent::UnicodeReleased(c) => println!("unicode {c:#06x} up"),
            KeyboardEvent::Synchronize(_) => println!("sync"),
        }
    }

    fn mouse(&mut self, event: MouseEvent) {
        match event {
            // moves are too many to print one by one
            MouseEvent::Move { .. } => {}
            MouseEvent::LeftPressed => println!("mouse left down"),
            MouseEvent::LeftReleased => println!("mouse left up"),
            MouseEvent::RightPressed => println!("mouse right down"),
            MouseEvent::RightReleased => println!("mouse right up"),
            other => println!("mouse {other:?}"),
        }
    }
}

struct Display {
    size: DesktopSize,
    fps: u32,
    scroll: bool,
}

struct Updates {
    rx: mpsc::Receiver<DisplayUpdate>,
}

#[async_trait::async_trait]
impl RdpServerDisplayUpdates for Updates {
    async fn next_update(&mut self) -> Result<Option<DisplayUpdate>> {
        Ok(self.rx.recv().await)
    }
}

/// BGRX pixels of `w`x`h` filled by `f(x, y) -> 0xRRGGBB`.
fn paint(w: u16, h: u16, f: impl Fn(u16, u16) -> u32) -> Bytes {
    let mut v = Vec::with_capacity(usize::from(w) * usize::from(h) * 4);
    for y in 0..h {
        for x in 0..w {
            let c = f(x, y);
            v.extend_from_slice(&[c as u8, (c >> 8) as u8, (c >> 16) as u8, 0xff]);
        }
    }
    Bytes::from(v)
}

fn bitmap(x: u16, y: u16, w: u16, h: u16, data: Bytes) -> DisplayUpdate {
    DisplayUpdate::Bitmap(BitmapUpdate {
        x,
        y,
        width: NonZeroU16::new(w).expect("width"),
        height: NonZeroU16::new(h).expect("height"),
        format: PixelFormat::BgrX32,
        data,
        stride: NonZeroUsize::new(usize::from(w) * 4).expect("stride"),
    })
}

/// Eight colour bars on a dark background: easy to recognise in a screenshot.
fn pattern(x: u16, y: u16, w: u16, h: u16) -> u32 {
    const BARS: [u32; 8] = [
        0xf2f2f2, 0xf5d000, 0x00c8d2, 0x22c55e, 0xd946ef, 0xef4444, 0x3b82f6, 0x111111,
    ];
    if y < h / 2 {
        BARS[usize::from(x) * BARS.len() / usize::from(w)]
    } else {
        0x0f1720 + u32::from(x % 64 < 2 || y % 64 < 2) * 0x202830
    }
}

#[async_trait::async_trait]
impl RdpServerDisplay for Display {
    async fn size(&mut self) -> DesktopSize {
        self.size
    }

    async fn request_initial_size(&mut self, client: DesktopSize) -> DesktopSize {
        self.size = DesktopSize {
            width: client.width.clamp(320, 3840),
            height: client.height.clamp(240, 2160),
        };
        println!("size {}x{}", self.size.width, self.size.height);
        self.size
    }

    async fn updates(&mut self) -> Result<Box<dyn RdpServerDisplayUpdates>> {
        let (tx, rx) = mpsc::channel(4);
        let (w, h) = (self.size.width, self.size.height);
        let tick = Duration::from_micros(1_000_000 / u64::from(self.fps));
        let scroll = self.scroll;
        tokio::spawn(async move {
            if tx
                .send(bitmap(0, 0, w, h, paint(w, h, |x, y| pattern(x, y, w, h))))
                .await
                .is_err()
            {
                return;
            }
            println!("connected");
            // a 48 px square sliding along the lower half
            let (sq, top) = (48u16, h / 2 + h / 4 - 24);
            let mut pos = 0u16;
            let mut shift = 0u16;
            loop {
                tokio::time::sleep(tick).await;
                if scroll {
                    // the grid of the lower half moves up by 8 px, sent as 64x64 tiles
                    shift = (shift + 8) % 64;
                    let mut y = h / 2;
                    while y < h {
                        let th = 64.min(h - y);
                        let mut x = 0;
                        while x < w {
                            let tw = 64.min(w - x);
                            let tile = paint(tw, th, |dx, dy| pattern(x + dx, y + dy + shift, w, h));
                            if tx.send(bitmap(x, y, tw, th, tile)).await.is_err() {
                                return;
                            }
                            x += tw;
                        }
                        y += th;
                    }
                }
                let old = pos;
                pos = (pos + 16) % (w - sq);
                let clear = paint(sq, sq, |x, y| pattern(old + x, top + y, w, h));
                let square = paint(sq, sq, |_, _| 0xf59e0b);
                if tx.send(bitmap(old, top, sq, sq, clear)).await.is_err()
                    || tx.send(bitmap(pos, top, sq, sq, square)).await.is_err()
                {
                    return;
                }
            }
        });
        Ok(Box::new(Updates { rx }))
    }
}

struct Args {
    port: u16,
    cert: PathBuf,
    key: PathBuf,
    user: String,
    password: String,
    nla: bool,
    files: Option<PathBuf>,
    slow_ms: u64,
    uploads: Option<PathBuf>,
    /// Moves of the square per second (a busy screen for performance checks).
    fps: u32,
    /// Also repaint the lower half every tick in 64x64 tiles, like Windows sends a scrolling
    /// page (hundreds of small updates per picture).
    scroll: bool,
}

fn args() -> Result<Args> {
    let mut a = Args {
        port: 0,
        cert: PathBuf::new(),
        key: PathBuf::new(),
        user: "test".into(),
        password: "test".into(),
        nla: false,
        files: None,
        slow_ms: 0,
        uploads: None,
        fps: 10,
        scroll: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(k) = it.next() {
        let mut v = || it.next().with_context(|| format!("{k} needs a value"));
        match k.as_str() {
            "--port" => a.port = v()?.parse().context("--port")?,
            "--cert" => a.cert = v()?.into(),
            "--key" => a.key = v()?.into(),
            "--user" => a.user = v()?,
            "--password" => a.password = v()?,
            "--nla" => a.nla = true,
            "--files" => a.files = Some(v()?.into()),
            "--slow-ms" => a.slow_ms = v()?.parse().context("--slow-ms")?,
            "--uploads" => a.uploads = Some(v()?.into()),
            "--scroll" => a.scroll = true,
            "--fps" => a.fps = v()?.parse::<u32>().context("--fps")?.clamp(1, 240),
            other => bail!("unknown option {other}"),
        }
    }
    if a.port == 0 || a.cert.as_os_str().is_empty() || a.key.as_os_str().is_empty() {
        bail!(
            "usage: nexdesk-test-rdp --port N --cert C.pem --key K.pem [--user U --password P] \
             [--nla] [--files DIR] [--slow-ms N] [--uploads DIR] [--fps N] [--scroll]"
        );
    }
    Ok(a)
}

#[tokio::main]
async fn main() -> Result<()> {
    let a = args()?;
    let id = TlsIdentityCtx::init_from_paths(&a.cert, &a.key)?;
    let acceptor = id.make_acceptor()?;
    let builder = RdpServer::builder().with_addr(([127, 0, 0, 1], a.port));
    let builder = if a.nla {
        builder.with_hybrid(acceptor, id.pub_key.clone())
    } else {
        builder.with_tls(acceptor)
    };
    let files = match &a.files {
        Some(d) => clip::load(d).with_context(|| format!("--files {}", d.display()))?,
        None => std::sync::Arc::new(Vec::new()),
    };
    let events: clip::Events = Default::default();
    let sound_ready: sound::Ready = Default::default();
    let mut server = builder
        .with_input_handler(Input {
            sound: sound_ready.clone(),
            events: events.clone(),
            files: files.clone(),
        })
        .with_display_handler(Display {
            size: DesktopSize {
                width: 1280,
                height: 720,
            },
            fps: a.fps,
            scroll: a.scroll,
        })
        .with_cliprdr_factory(Some(Box::new(clip::Factory {
            events: events.clone(),
            files,
            slow: Duration::from_millis(a.slow_ms),
            uploads: a.uploads,
        })))
        .with_sound_factory(Some(Box::new(sound::Factory {
            ready: sound_ready.clone(),
        })))
        // like Windows, start at the size the client asked for (Display adopts it), so a
        // desktop spread over several monitors arrives at its full size
        .with_honor_client_desktop_size(true)
        .build();
    *events.lock().unwrap_or_else(|p| p.into_inner()) = Some(server.event_sender().clone());
    server.set_credentials(Some(Credentials {
        username: a.user,
        password: a.password,
        domain: None,
    }));
    println!("listening on 127.0.0.1:{}", a.port);
    server.run().await
}
