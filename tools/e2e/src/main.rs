//! `nexdesk-e2e SCENARIO OUT_DIR`: drive the NexDesk window on `$DISPLAY` (normally a private
//! Xvfb started by `scripts/e2e.sh`) with the commands in SCENARIO, one per line:
//!
//! ```text
//! wait-window              wait (up to 30 s) for the app window and for it to stop changing
//! wait MS                  sleep
//! settle                   wait until the picture stops changing (max 5 s)
//! key COMBO                e.g. ctrl+k, Return, Escape, shift+Tab, Down
//! type TEXT                type the rest of the line
//! click X Y                left click at window coordinates
//! move X Y                 move the pointer (hover)
//! scroll X Y N             mouse wheel at X Y: N notches down (negative: up)
//! expect-change MS         the window must repaint within MS after the last key/click/move
//! expect-same MS           ... must NOT change for MS (e.g. a refused click)
//! shot NAME                save OUT_DIR/NAME.png (the window only)
//! wait-new-window [S]      wait (default 30 s) for another top-level window (e.g. the
//!                          session window the manager starts) and drive that one from now on
//! main-window              drive the first window (the manager) again, e.g. after the
//!                          session window closed
//! expect-log TEXT [MS]     $E2E_SERVER_LOG (the test RDP server's output) must get a line
//!                          containing TEXT after the last input, within MS (default 5000)
//! expect-no-log TEXT MS     ... must NOT get such a line within MS
//! server-log PATH          watch this server log instead of $E2E_SERVER_LOG from here on
//! mark                     count server log lines (and repaints) from here, without input
//! expect-file PATH [TEXT] [MS]
//!                          wait (default 20 s) until PATH exists (and contains TEXT)
//! expect-color X Y RRGGBB [MS]
//!                          wait (default 10 s) until the pixel at X Y has this colour (each
//!                          channel within 12), e.g. until the remote picture has arrived
//! copy TEXT                put TEXT on the local clipboard (as another application would)
//! copy-files PATH...       copy files, as a file manager would (absolute paths; a path
//!                          with spaces goes in "quotes")
//! copy-image PATH          put a PNG file on the local clipboard (as an image editor would)
//! expect-clipboard-image W H [TOP BOTTOM] [MS]
//!                          wait (default 10 s) for a W x H image on the local clipboard; the
//!                          optional RRGGBB colours must be at the middle of its top and
//!                          bottom quarter (each channel within 40)
//! expect-clipboard TEXT [MS]
//!                          wait (default 10 s) until the local clipboard's text contains TEXT
//! expect-same-file A B     the two files have the same bytes (paths with spaces in "quotes")
//! # comment
//! ```
//!
//! `${NAME}` in a line is replaced by the environment variable NAME.
//!
//! Every input command remembers the picture before it, so `expect-change` measures the time
//! from the input to the first repaint. Timings are printed; a failed expectation exits 1.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt as _, ImageFormat, Window};
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;

mod clip;

const KEY_PRESS: u8 = 2;
const KEY_RELEASE: u8 = 3;
const BUTTON_PRESS: u8 = 4;
const BUTTON_RELEASE: u8 = 5;
const MOTION: u8 = 6;

/// Window id, position and size.
type Win = (Window, i16, i16, u16, u16);

struct Driver {
    conn: RustConnection,
    root: Window,
    win: Option<Win>,
    /// keysym -> (keycode, needs shift)
    keymap: Vec<(u32, u8, bool)>,
    before: u64,
    input_at: Instant,
    /// Windows that existed when the current one was picked.
    known: Vec<Window>,
    /// Length of the server log at the last input.
    log_mark: u64,
    out: PathBuf,
    /// Opened on the first clipboard command; kept so that what was copied stays available.
    clip: Option<clip::Clip>,
}

impl Driver {
    fn clip(&mut self) -> Result<&mut clip::Clip> {
        if self.clip.is_none() {
            self.clip = Some(clip::Clip::new()?);
        }
        Ok(self.clip.as_mut().expect("just set"))
    }
}

/// Split `a "b c" d` into `a`, `b c`, `d`.
fn words(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = s.trim();
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix('"') {
            let (w, after) = r.split_once('"').unwrap_or((r, ""));
            out.push(w.to_string());
            rest = after.trim_start();
        } else {
            let (w, after) = rest.split_once(' ').unwrap_or((rest, ""));
            out.push(w.to_string());
            rest = after.trim_start();
        }
    }
    out
}

fn named_keysym(name: &str) -> Option<u32> {
    Some(match name.to_ascii_lowercase().as_str() {
        "return" | "enter" => 0xff0d,
        "escape" | "esc" => 0xff1b,
        "tab" => 0xff09,
        "backspace" => 0xff08,
        "delete" => 0xffff,
        "pause" | "break" => 0xff13,
        "space" => 0x20,
        "up" => 0xff52,
        "down" => 0xff54,
        "left" => 0xff51,
        "right" => 0xff53,
        "home" => 0xff50,
        "end" => 0xff57,
        "ctrl" | "control" => 0xffe3,
        "shift" => 0xffe1,
        "alt" => 0xffe9,
        "super" => 0xffeb,
        s if s.len() == 1 => u32::from(s.as_bytes()[0]),
        s if s.starts_with('f') && s[1..].parse::<u32>().is_ok() => {
            0xffbe + s[1..].parse::<u32>().ok()? - 1
        }
        _ => return None,
    })
}

impl Driver {
    fn new(out: PathBuf) -> Result<Self> {
        let (conn, screen) = x11rb::connect(None).context("cannot open $DISPLAY")?;
        let root = conn.setup().roots[screen].root;
        let (min, max) = (conn.setup().min_keycode, conn.setup().max_keycode);
        let map = conn.get_keyboard_mapping(min, max - min + 1)?.reply()?;
        let per = map.keysyms_per_keycode as usize;
        let mut keymap = Vec::new();
        for (i, syms) in map.keysyms.chunks(per).enumerate() {
            let code = min + i as u8;
            if let Some(&s) = syms.first().filter(|s| **s != 0) {
                keymap.push((s, code, false));
            }
            if let Some(&s) = syms.get(1).filter(|s| **s != 0) {
                keymap.push((s, code, true));
            }
        }
        Ok(Self {
            conn,
            root,
            win: None,
            keymap,
            before: 0,
            input_at: Instant::now(),
            known: Vec::new(),
            log_mark: 0,
            out,
            clip: None,
        })
    }

    /// The biggest mapped top-level window (Xvfb has no window manager, so it is the app).
    fn find_window(&self) -> Result<Option<Win>> {
        let tree = self.conn.query_tree(self.root)?.reply()?;
        let mut best = None;
        for w in tree.children {
            if self.known.contains(&w) {
                continue;
            }
            let attr = self.conn.get_window_attributes(w)?.reply()?;
            if attr.map_state != x11rb::protocol::xproto::MapState::VIEWABLE {
                continue;
            }
            let g = self.conn.get_geometry(w)?.reply()?;
            let area = u32::from(g.width) * u32::from(g.height);
            if g.width >= 300
                && g.height >= 200
                && best.is_none_or(|(_, _, _, bw, bh): Win| area > u32::from(bw) * u32::from(bh))
            {
                best = Some((w, g.x, g.y, g.width, g.height));
            }
        }
        Ok(best)
    }

    /// Give the window keyboard focus, as a window manager would (Xvfb has none).
    fn focus(&self) -> Result<()> {
        let (w, ..) = self.window()?;
        self.conn.set_input_focus(
            x11rb::protocol::xproto::InputFocus::PARENT,
            w,
            x11rb::CURRENT_TIME,
        )?;
        self.conn.flush()?;
        Ok(())
    }

    fn window(&self) -> Result<Win> {
        self.win
            .context("no window yet: start the scenario with wait-window")
    }

    fn pixels(&self) -> Result<(u16, u16, Vec<u8>)> {
        let (w, ..) = self.window()?;
        // the current size: a window can change it (full screen, all monitors and back)
        let g = self.conn.get_geometry(w)?.reply()?;
        let (ww, wh) = (g.width, g.height);
        let img = self
            .conn
            .get_image(ImageFormat::Z_PIXMAP, w, 0, 0, ww, wh, !0)?
            .reply()?;
        Ok((ww, wh, img.data))
    }

    fn hash(&self) -> Result<u64> {
        let (_, _, data) = self.pixels()?;
        let mut h = DefaultHasher::new();
        data.hash(&mut h);
        Ok(h.finish())
    }

    fn shot(&self, name: &str) -> Result<()> {
        let (w, h, data) = self.pixels()?;
        // 32 bits per pixel, BGRX
        let mut rgb = Vec::with_capacity(usize::from(w) * usize::from(h) * 3);
        for px in data.as_chunks::<4>().0 {
            rgb.extend_from_slice(&[px[2], px[1], px[0]]);
        }
        let path = self.out.join(format!("{name}.png"));
        image::save_buffer(
            &path,
            &rgb,
            w.into(),
            h.into(),
            image::ExtendedColorType::Rgb8,
        )
        .with_context(|| format!("cannot write {}", path.display()))?;
        println!("  shot {}", path.display());
        Ok(())
    }

    fn mark(&mut self) -> Result<()> {
        self.log_mark = server_log()
            .and_then(|p| std::fs::metadata(p).ok())
            .map_or(0, |m| m.len());
        self.before = self.hash()?;
        self.input_at = Instant::now();
        Ok(())
    }

    fn fake(&self, kind: u8, detail: u8, x: i16, y: i16) -> Result<()> {
        self.conn
            .xtest_fake_input(kind, detail, 0, self.root, x, y, 0)?;
        self.conn.flush()?;
        Ok(())
    }

    fn code_of(&self, sym: u32) -> Result<(u8, bool)> {
        self.keymap
            .iter()
            .find(|(s, _, _)| *s == sym)
            .map(|(_, c, sh)| (*c, *sh))
            .with_context(|| format!("no key for keysym {sym:#x}"))
    }

    fn key(&mut self, combo: &str) -> Result<()> {
        self.mark()?;
        let mut codes = Vec::new();
        for part in combo.split('+') {
            let sym = named_keysym(part).with_context(|| format!("unknown key {part:?}"))?;
            let (code, shift) = self.code_of(sym)?;
            if shift {
                codes.push(self.code_of(0xffe1)?.0);
            }
            codes.push(code);
        }
        for &c in &codes {
            self.fake(KEY_PRESS, c, 0, 0)?;
        }
        for &c in codes.iter().rev() {
            self.fake(KEY_RELEASE, c, 0, 0)?;
        }
        std::thread::sleep(Duration::from_millis(15));
        Ok(())
    }

    fn type_text(&mut self, text: &str) -> Result<()> {
        self.mark()?;
        let shift = self.code_of(0xffe1)?.0;
        for ch in text.chars() {
            let sym = if ch == ' ' { 0x20 } else { u32::from(ch) };
            let (code, sh) = self.code_of(sym)?;
            if sh {
                self.fake(KEY_PRESS, shift, 0, 0)?;
            }
            self.fake(KEY_PRESS, code, 0, 0)?;
            self.fake(KEY_RELEASE, code, 0, 0)?;
            if sh {
                self.fake(KEY_RELEASE, shift, 0, 0)?;
            }
            std::thread::sleep(Duration::from_millis(12));
        }
        Ok(())
    }

    fn pointer(&mut self, x: i16, y: i16, click: bool) -> Result<()> {
        let (_, wx, wy, _, _) = self.window()?;
        self.mark()?;
        self.fake(MOTION, 0, wx + x, wy + y)?;
        std::thread::sleep(Duration::from_millis(30));
        if click {
            self.fake(BUTTON_PRESS, 1, 0, 0)?;
            std::thread::sleep(Duration::from_millis(20));
            self.fake(BUTTON_RELEASE, 1, 0, 0)?;
        }
        Ok(())
    }

    /// Wait until two pictures `quiet` apart are equal (or `max` passes).
    fn settle(&self, quiet: Duration, max: Duration) -> Result<bool> {
        let t = Instant::now();
        let mut last = self.hash()?;
        while t.elapsed() < max {
            std::thread::sleep(quiet);
            let now = self.hash()?;
            if now == last {
                return Ok(true);
            }
            last = now;
        }
        Ok(false)
    }
}

fn server_log() -> Option<PathBuf> {
    std::env::var_os("E2E_SERVER_LOG").map(PathBuf::from)
}

/// Point `server_log` at another file (the driver is single-threaded; set before any reader).
fn set_server_log(path: &str) {
    // SAFETY: the driver has no other threads reading the environment at this point except
    // the clipboard thread, which never reads it.
    unsafe { std::env::set_var("E2E_SERVER_LOG", path) }
}

/// Replace `${NAME}` with the environment variable NAME.
fn expand(line: &str) -> Result<String> {
    let mut out = String::new();
    let mut rest = line;
    while let Some(i) = rest.find("${") {
        out.push_str(&rest[..i]);
        let end = rest[i..].find('}').context("unclosed ${")? + i;
        let name = &rest[i + 2..end];
        out.push_str(&std::env::var(name).with_context(|| format!("${{{name}}} is not set"))?);
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

fn num<T: std::str::FromStr>(s: Option<&str>, what: &str) -> Result<T> {
    s.and_then(|v| v.parse().ok())
        .with_context(|| format!("{what}: expected a number"))
}

fn run(script: &Path, out: PathBuf) -> Result<()> {
    std::fs::create_dir_all(&out)?;
    let text = std::fs::read_to_string(script)
        .with_context(|| format!("cannot read {}", script.display()))?;
    let mut d = Driver::new(out)?;
    for (n, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let expanded = expand(line)?;
        let line = expanded.as_str();
        let (cmd, rest) = line.split_once(' ').unwrap_or((line, ""));
        let mut args = rest.split_whitespace();
        let res: Result<()> =
            (|| {
                match cmd {
                    "wait-window" => {
                        let t = Instant::now();
                        while t.elapsed() < Duration::from_secs(30) {
                            if let Some(w) = d.find_window()? {
                                d.win = Some(w);
                                break;
                            }
                            std::thread::sleep(Duration::from_millis(200));
                        }
                        d.focus()?;
                        let (_, x, y, w, h) = d.window()?;
                        d.settle(Duration::from_millis(400), Duration::from_secs(20))?;
                        println!(
                            "  window {w}x{h} at {x},{y} ready after {} ms",
                            t.elapsed().as_millis()
                        );
                    }
                    "wait-new-window" => {
                        let secs: u64 = args.next().map_or(Ok(30), |v| v.parse())?;
                        let t = Instant::now();
                        if let Some((w, ..)) = d.win {
                            d.known.push(w);
                        }
                        let found = loop {
                            if let Some(w) = d.find_window()? {
                                break w;
                            }
                            if t.elapsed() > Duration::from_secs(secs) {
                                bail!("no new window within {secs} s");
                            }
                            std::thread::sleep(Duration::from_millis(200));
                        };
                        d.win = Some(found);
                        d.focus()?;
                        let (_, x, y, w, h) = found;
                        println!(
                            "  new window {w}x{h} at {x},{y} after {} ms",
                            t.elapsed().as_millis()
                        );
                    }
                    "mark" => d.mark()?,
                    "main-window" => {
                        let w = *d.known.first().context("no earlier window")?;
                        let g = d.conn.get_geometry(w)?.reply()?;
                        d.known.clear();
                        d.win = Some((w, g.x, g.y, g.width, g.height));
                        d.focus()?;
                        d.mark()?;
                    }
                    "server-log" => {
                        set_server_log(rest.trim());
                        d.log_mark = std::fs::metadata(rest.trim()).map_or(0, |m| m.len());
                    }
                    "expect-no-log" => {
                        let path = server_log().context("E2E_SERVER_LOG is not set")?;
                        let (text, ms) = rest
                            .rsplit_once(' ')
                            .and_then(|(t, m)| Some((t.trim(), m.parse::<u64>().ok()?)))
                            .context("expect-no-log TEXT MS")?;
                        std::thread::sleep(Duration::from_millis(ms));
                        let log = std::fs::read(&path).unwrap_or_default();
                        let new = log.get(d.log_mark as usize..).unwrap_or_default();
                        if let Some(l) = String::from_utf8_lossy(new)
                            .lines()
                            .find(|l| l.contains(text))
                        {
                            bail!("the server got \"{l}\"");
                        }
                    }
                    "expect-log" => {
                        let path = server_log().context("E2E_SERVER_LOG is not set")?;
                        let (text, ms) = match rest.rsplit_once(' ') {
                            Some((t, m)) if m.parse::<u64>().is_ok() => (t.trim(), m.parse()?),
                            _ => (rest.trim(), 5000),
                        };
                        let t = Instant::now();
                        loop {
                            let log = std::fs::read(&path).unwrap_or_default();
                            let new = log.get(d.log_mark as usize..).unwrap_or_default();
                            if String::from_utf8_lossy(new)
                                .lines()
                                .any(|l| l.contains(text))
                            {
                                println!(
                                    "  server saw \"{text}\" after {} ms",
                                    d.input_at.elapsed().as_millis()
                                );
                                break;
                            }
                            if t.elapsed() > Duration::from_millis(ms) {
                                bail!("the server did not log \"{text}\" within {ms} ms");
                            }
                            std::thread::sleep(Duration::from_millis(20));
                        }
                    }
                    "expect-file" => {
                        // PATH may contain spaces: it ends at " [TEXT]" given in quotes or at the end
                        let (path, tail) = match rest.split_once(" \"") {
                            Some((p, t)) => (p.trim(), Some(t)),
                            None => (rest.trim(), None),
                        };
                        let (text, ms) = match tail {
                            Some(t) => {
                                let (txt, after) = t.split_once('"').context("unclosed \"")?;
                                (Some(txt), after.trim().parse().unwrap_or(20_000))
                            }
                            None => match path.rsplit_once(' ') {
                                Some((_, m)) if m.parse::<u64>().is_ok() => (None, m.parse()?),
                                _ => (None, 20_000),
                            },
                        };
                        let path = match path.rsplit_once(' ') {
                            Some((p, m)) if tail.is_none() && m.parse::<u64>().is_ok() => p,
                            _ => path,
                        };
                        let t = Instant::now();
                        loop {
                            if let Ok(body) = std::fs::read(path) {
                                if text.is_none_or(|x| String::from_utf8_lossy(&body).contains(x)) {
                                    println!("  file {path} after {} ms", t.elapsed().as_millis());
                                    break;
                                }
                            }
                            if t.elapsed() > Duration::from_millis(ms) {
                                bail!(
                                    "{path} did not appear{} within {ms} ms",
                                    text.map(|x| format!(" with \"{x}\"")).unwrap_or_default()
                                );
                            }
                            std::thread::sleep(Duration::from_millis(100));
                        }
                    }
                    "expect-color" => {
                        let x: usize = num(args.next(), "x")?;
                        let y: usize = num(args.next(), "y")?;
                        let hex = args.next().context("colour RRGGBB")?;
                        let want = u32::from_str_radix(hex.trim_start_matches('#'), 16)
                            .context("colour RRGGBB")?;
                        let ms: u64 = args.next().map_or(Ok(10_000), |v| v.parse())?;
                        let (r, g, b) = ((want >> 16) as u8, (want >> 8) as u8, want as u8);
                        let t = Instant::now();
                        let mut last = (0u8, 0u8, 0u8);
                        loop {
                            let (w, h, data) = d.pixels()?;
                            if x < usize::from(w) && y < usize::from(h) {
                                let i = (y * usize::from(w) + x) * 4;
                                last = (data[i + 2], data[i + 1], data[i]);
                                let close = |a: u8, b: u8| a.abs_diff(b) <= 12;
                                if close(last.0, r) && close(last.1, g) && close(last.2, b) {
                                    println!(
                                        "  colour #{hex} at {x},{y} after {} ms",
                                        t.elapsed().as_millis()
                                    );
                                    break;
                                }
                            }
                            if t.elapsed() > Duration::from_millis(ms) {
                                bail!(
                                "pixel {x},{y} is #{:02x}{:02x}{:02x}, not #{hex}, after {ms} ms",
                                last.0, last.1, last.2
                            );
                            }
                            std::thread::sleep(Duration::from_millis(50));
                        }
                    }
                    "wait" => std::thread::sleep(Duration::from_millis(num(args.next(), "wait")?)),
                    "settle" => {
                        if !d.settle(Duration::from_millis(250), Duration::from_secs(5))? {
                            println!("  (still changing after 5 s)");
                        }
                    }
                    "key" => d.key(rest.trim())?,
                    "type" => d.type_text(rest)?,
                    "click" | "move" => {
                        let x = num(args.next(), "x")?;
                        let y = num(args.next(), "y")?;
                        d.pointer(x, y, cmd == "click")?;
                    }
                    "scroll" => {
                        let x = num(args.next(), "x")?;
                        let y = num(args.next(), "y")?;
                        let n: i32 = num(args.next(), "notches")?;
                        d.pointer(x, y, false)?;
                        let button = if n < 0 { 4 } else { 5 };
                        for _ in 0..n.unsigned_abs() {
                            d.fake(BUTTON_PRESS, button, 0, 0)?;
                            d.fake(BUTTON_RELEASE, button, 0, 0)?;
                            std::thread::sleep(Duration::from_millis(15));
                        }
                    }
                    "expect-change" => {
                        let max = Duration::from_millis(num(args.next(), "expect-change")?);
                        loop {
                            if d.hash()? != d.before {
                                println!("  repaint after {} ms", d.input_at.elapsed().as_millis());
                                break;
                            }
                            if d.input_at.elapsed() > max {
                                bail!("no repaint within {} ms", max.as_millis());
                            }
                            std::thread::sleep(Duration::from_millis(5));
                        }
                    }
                    "expect-same" => {
                        let ms: u64 = num(args.next(), "expect-same")?;
                        std::thread::sleep(Duration::from_millis(ms));
                        if d.hash()? != d.before {
                            bail!("the window changed");
                        }
                    }
                    "shot" => d.shot(rest.trim())?,
                    "copy" => {
                        d.mark()?;
                        d.clip()?.copy_text(rest);
                    }
                    "copy-files" => {
                        let paths = words(rest);
                        let paths: Vec<&Path> = paths.iter().map(Path::new).collect();
                        d.mark()?;
                        d.clip()?.copy_files(&paths)?;
                    }
                    "copy-image" => {
                        let path = rest.trim();
                        let png = std::fs::read(path).with_context(|| format!("cannot read {path}"))?;
                        d.mark()?;
                        d.clip()?.copy_image(png);
                    }
                    "expect-clipboard-image" => {
                        let w: u32 = num(args.next(), "width")?;
                        let h: u32 = num(args.next(), "height")?;
                        let rest: Vec<&str> = args.collect();
                        let (colours, ms) = match rest.as_slice() {
                            [top, bottom, ms] => (Some((*top, *bottom)), ms.parse()?),
                            [top, bottom] => (Some((*top, *bottom)), 10_000),
                            [ms] => (None, ms.parse()?),
                            _ => (None, 10_000),
                        };
                        let img = d.clip()?.expect_image(w, h, ms)?;
                        if let Some((top, bottom)) = colours {
                            for (name, want, y) in [("top", top, h / 4), ("bottom", bottom, h * 3 / 4)] {
                                let want = u32::from_str_radix(want, 16).context("colour RRGGBB")?;
                                let p = img.get_pixel(w / 2, y);
                                let ok = [16u32, 8, 0].iter().zip(p.0).all(|(s, c)| {
                                    ((want >> s) & 0xff).abs_diff(u32::from(c)) <= 40
                                });
                                if !ok {
                                    bail!("{name} of the image is {:02x}{:02x}{:02x}, not {want:06x}", p[0], p[1], p[2]);
                                }
                            }
                        }
                    }
                    "expect-same-file" => {
                        let w = words(rest);
                        let [a, b] = w.as_slice() else {
                            bail!("expect-same-file A B");
                        };
                        let (x, y) = (std::fs::read(a)?, std::fs::read(b)?);
                        if x != y {
                            bail!("{a} ({} bytes) and {b} ({} bytes) differ", x.len(), y.len());
                        }
                        println!("  {b} matches ({} bytes)", x.len());
                    }
                    "expect-clipboard" => {
                        let (text, ms) = match rest.rsplit_once(' ') {
                            Some((t, m)) if m.parse::<u64>().is_ok() => (t.trim(), m.parse()?),
                            _ => (rest.trim(), 10_000),
                        };
                        d.clip()?.expect_text(text, ms)?;
                    }
                    other => bail!("unknown command {other:?}"),
                }
                Ok(())
            })();
        if let Err(e) = res {
            let _ = d.shot("FAILED");
            bail!("{}:{}: `{line}`: {e:#}", script.display(), n + 1);
        }
    }
    Ok(())
}

fn main() {
    let mut a = std::env::args().skip(1);
    let (Some(script), Some(out)) = (a.next(), a.next()) else {
        eprintln!("usage: nexdesk-e2e SCENARIO OUT_DIR   (see the source for the commands)");
        std::process::exit(2);
    };
    if let Err(e) = run(Path::new(&script), PathBuf::from(out)) {
        eprintln!("FAIL {e:#}");
        std::process::exit(1);
    }
}
