//! Tiny software-rendered overlay widgets drawn on top of the remote framebuffer:
//! the full-screen connection bar (minimise / restore / close, like mstsc), modal dialogs
//! (certificate trust, errors) and toasts. No GUI toolkit: it is a handful of rectangles
//! plus an 8x8 bitmap font, which keeps the viewer dependency-light.
use std::time::{Duration, Instant};

use crate::icons::{self, Icon};

// Slate palette shared with the NexDesk manager (dark blue-grey surfaces, blue accent).
pub const BG: u32 = 0x00_12_16_1e;
pub const BAR: u32 = 0x00_17_1c_26;
pub const BAR_HOVER: u32 = 0x00_26_2e_3c;
pub const FG: u32 = 0x00_e2_e8_f0;
pub const DIM: u32 = 0x00_8b_95_a7;
pub const ACCENT: u32 = 0x00_25_63_eb;
pub const ACCENT_HI: u32 = 0x00_60_a5_fa;
pub const WARN: u32 = 0x00_f5_c4_51;
pub const DANGER: u32 = 0x00_f8_71_71;
pub const EDGE: u32 = 0x00_2a_33_42;
/// Success green (secure badge, completed transfers, download rate).
pub const OK: u32 = 0x00_34_d3_99;
/// Raised surface inside panels (cards, chips).
pub const RAISED: u32 = 0x00_1c_23_30;
const RED: u32 = 0x00_ff_5f_57;
const YELLOW: u32 = 0x00_fe_bc_2e;
const GREEN: u32 = 0x00_28_c8_40;

pub(crate) fn mix(a: u32, b: u32, t: f32) -> u32 {
    let ch = |s: u32| {
        let (x, y) = (((a >> s) & 0xff) as f32, ((b >> s) & 0xff) as f32);
        ((x + (y - x) * t).round() as u32) & 0xff
    };
    ch(16) << 16 | ch(8) << 8 | ch(0)
}

// ------------------------------------------------------------------ text
//
// Anti-aliased TrueType text (fontdue) when a system font is found, else the 8x8 bitmap font.
// Callers keep passing the old "scale" `k`: the line box is 8*k pixels high and the text is
// centred in it, so layouts written for the bitmap font still line up.
mod font {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::sync::OnceLock;

    pub struct Fonts {
        pub sans: Option<fontdue::Font>,
        pub mono: Option<fontdue::Font>,
    }

    /// Inter, bundled with the Remote Control viewer, so both session windows look the same.
    static INTER: &[u8] =
        include_bytes!("../../../crates/nexdesk-peer/assets/fonts/Inter-Medium.otf");

    fn load(paths: &[&str]) -> Option<fontdue::Font> {
        for p in paths {
            if let Ok(bytes) = std::fs::read(p) {
                if let Ok(f) = fontdue::Font::from_bytes(bytes, fontdue::FontSettings::default()) {
                    return Some(f);
                }
            }
        }
        None
    }

    pub fn fonts() -> &'static Fonts {
        static F: OnceLock<Fonts> = OnceLock::new();
        F.get_or_init(|| Fonts {
            sans: fontdue::Font::from_bytes(INTER, fontdue::FontSettings::default())
                .ok()
                .or_else(|| {
                    load(&[
                        "/usr/share/fonts/truetype/ubuntu/Ubuntu-R.ttf",
                        "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
                        "/usr/share/fonts/noto/NotoSans-Regular.ttf",
                        "/usr/share/fonts/opentype/noto/NotoSans-Regular.ttf",
                        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
                        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
                        "/usr/share/fonts/TTF/DejaVuSans.ttf",
                        "/usr/share/fonts/dejavu/DejaVuSans.ttf",
                    ])
                }),
            mono: load(&[
                "/usr/share/fonts/truetype/jetbrains-mono/JetBrainsMono-Regular.ttf",
                "/usr/share/fonts/opentype/jetbrains-mono/JetBrainsMono-Regular.otf",
                "/usr/share/fonts/truetype/ubuntu/UbuntuMono-R.ttf",
                "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
                "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
                "/usr/share/fonts/truetype/noto/NotoSansMono-Regular.ttf",
                "/usr/share/fonts/TTF/DejaVuSansMono.ttf",
                "/usr/share/fonts/dejavu/DejaVuSansMono.ttf",
            ]),
        })
    }

    /// Pixel size for the old scale factor: k=1 -> 13px (body), k=2 -> 19px (heading).
    pub fn px(k: i32) -> f32 {
        6.0 * k.max(1) as f32 + 7.0
    }

    pub type Glyph = (fontdue::Metrics, Vec<u8>);

    thread_local! {
        static CACHE: RefCell<HashMap<(bool, char, u32), std::rc::Rc<Glyph>>> = RefCell::new(HashMap::new());
    }

    pub fn glyph(mono: bool, f: &fontdue::Font, ch: char, px: f32) -> std::rc::Rc<Glyph> {
        CACHE.with(|c| {
            c.borrow_mut()
                .entry((mono, ch, px.to_bits()))
                .or_insert_with(|| std::rc::Rc::new(f.rasterize(ch, px)))
                .clone()
        })
    }

    pub fn advance(mono: bool, f: &fontdue::Font, ch: char, px: f32) -> f32 {
        glyph(mono, f, ch, px).0.advance_width
    }

    /// Face to draw `ch` with: the requested one, or the other face when it lacks the glyph
    /// (e.g. arrows missing from a monospace font). Returns the face and whether it is mono.
    pub fn face_for(mono: bool, ch: char) -> Option<(&'static fontdue::Font, bool)> {
        let f = fonts();
        let (first, second) = if mono {
            (
                f.mono.as_ref().map(|x| (x, true)),
                f.sans.as_ref().map(|x| (x, false)),
            )
        } else {
            (
                f.sans.as_ref().map(|x| (x, false)),
                f.mono.as_ref().map(|x| (x, true)),
            )
        };
        match first {
            Some((face, m)) if face.lookup_glyph_index(ch) != 0 || ch == ' ' => Some((face, m)),
            _ => second
                .filter(|(face, _)| face.lookup_glyph_index(ch) != 0)
                .or(first),
        }
    }
}

pub struct Canvas<'a> {
    pub buf: &'a mut [u32],
    pub w: usize,
    pub h: usize,
}

impl Canvas<'_> {
    pub fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, color: u32) {
        let x0 = (x.max(0) as usize).min(self.w);
        let y0 = (y.max(0) as usize).min(self.h);
        let x1 = ((x + w).max(0) as usize).min(self.w);
        let y1 = ((y + h).max(0) as usize).min(self.h);
        for yy in y0..y1 {
            self.buf[yy * self.w + x0..yy * self.w + x1.max(x0)].fill(color);
        }
    }

    /// Rounded rectangle with anti-aliased corners. `corners` = which corners are round
    /// (top-left, top-right, bottom-right, bottom-left).
    pub fn rrect_corners(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        r: i32,
        color: u32,
        corners: [bool; 4],
    ) {
        let r = r.min(w / 2).min(h / 2).max(0);
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + w).min(self.w as i32);
        let y1 = (y + h).min(self.h as i32);
        for yy in y0..y1 {
            for xx in x0..x1 {
                let (lx, ly) = (xx - x, yy - y);
                // Which corner circle (if any) is this pixel in?
                let cx = if lx < r {
                    Some((r, 0usize, 3usize))
                } else if lx >= w - r {
                    Some((w - r, 1, 2))
                } else {
                    None
                };
                let cy = if ly < r {
                    Some(r)
                } else if ly >= h - r {
                    Some(h - r)
                } else {
                    None
                };
                let mut cov = 1.0f32;
                if let (Some((ccx, top_idx, bot_idx)), Some(ccy)) = (cx, cy) {
                    let corner = if ly < r { top_idx } else { bot_idx };
                    if corners[corner] {
                        let dx = xx as f32 + 0.5 - (x + ccx) as f32;
                        let dy = yy as f32 + 0.5 - (y + ccy) as f32;
                        let d = (dx * dx + dy * dy).sqrt();
                        cov = (r as f32 - d + 0.5).clamp(0.0, 1.0);
                    }
                }
                if cov >= 0.999 {
                    self.buf[yy as usize * self.w + xx as usize] = color;
                } else if cov > 0.0 {
                    let i = yy as usize * self.w + xx as usize;
                    self.buf[i] = mix(self.buf[i], color, cov);
                }
            }
        }
    }

    pub fn rrect(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, color: u32) {
        self.rrect_corners(x, y, w, h, r, color, [true; 4]);
    }

    pub fn circle(&mut self, cx: i32, cy: i32, r: i32, color: u32) {
        self.rrect(cx - r, cy - r, 2 * r, 2 * r, r, color);
    }

    /// Rounded rectangle outline.
    #[allow(dead_code)]
    pub fn rframe(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        r: i32,
        t: i32,
        border: u32,
        fill: u32,
    ) {
        self.rrect(x, y, w, h, r, border);
        self.rrect(x + t, y + t, w - 2 * t, h - 2 * t, (r - t).max(0), fill);
    }

    /// Anti-aliased line of width `w` (round caps), in pixel coordinates.
    pub fn stroke(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, w: f32, color: u32) {
        let r = w / 2.0;
        let (minx, maxx) = (x0.min(x1) - r - 1.0, x0.max(x1) + r + 1.0);
        let (miny, maxy) = (y0.min(y1) - r - 1.0, y0.max(y1) + r + 1.0);
        let (dx, dy) = (x1 - x0, y1 - y0);
        let len2 = (dx * dx + dy * dy).max(1e-6);
        let (h, w_) = (self.h as i32, self.w as i32);
        for py in (miny.floor() as i32).max(0)..=(maxy.ceil() as i32).min(h - 1) {
            for px in (minx.floor() as i32).max(0)..=(maxx.ceil() as i32).min(w_ - 1) {
                let (fx, fy) = (px as f32 + 0.5, py as f32 + 0.5);
                let t = (((fx - x0) * dx + (fy - y0) * dy) / len2).clamp(0.0, 1.0);
                let (cx, cy) = (x0 + t * dx, y0 + t * dy);
                let d = ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt();
                let a = (r + 0.5 - d).clamp(0.0, 1.0);
                if a > 0.0 {
                    let i = py as usize * self.w + px as usize;
                    self.buf[i] = mix(self.buf[i], color, a);
                }
            }
        }
    }

    /// Connected anti-aliased strokes through `pts`.
    pub fn polyline(&mut self, pts: &[(f32, f32)], w: f32, color: u32) {
        for p in pts.windows(2) {
            self.stroke(p[0].0, p[0].1, p[1].0, p[1].1, w, color);
        }
    }

    /// Anti-aliased circle outline (`w` wide), or a filled disc when `w` is 0.
    pub fn ring(&mut self, cx: f32, cy: f32, r: f32, w: f32, color: u32) {
        let ext = r + w / 2.0 + 1.0;
        let (h, w_) = (self.h as i32, self.w as i32);
        for py in ((cy - ext).floor() as i32).max(0)..=((cy + ext).ceil() as i32).min(h - 1) {
            for px in ((cx - ext).floor() as i32).max(0)..=((cx + ext).ceil() as i32).min(w_ - 1) {
                let d = ((px as f32 + 0.5 - cx).powi(2) + (py as f32 + 0.5 - cy).powi(2)).sqrt();
                let a = if w <= 0.0 {
                    (r + 0.5 - d).clamp(0.0, 1.0)
                } else {
                    (w / 2.0 + 0.5 - (d - r).abs()).clamp(0.0, 1.0)
                };
                if a > 0.0 {
                    let i = py as usize * self.w + px as usize;
                    self.buf[i] = mix(self.buf[i], color, a);
                }
            }
        }
    }

    /// Text at pixel size `px`, vertically centred on `cy`; returns the drawn width.
    pub fn text_px(&mut self, x: i32, cy: i32, s: &str, px: f32, color: u32, mono: bool) -> i32 {
        if font::face_for(mono, 'a').is_none() {
            return self.text_bitmap(x, cy - 4, s, 1, color);
        }
        let baseline = (cy as f32 + px * 0.36).round() as i32;
        let mut pen = x as f32;
        for ch in s.chars() {
            let Some((f, is_mono)) = font::face_for(mono, ch) else {
                continue;
            };
            let g = font::glyph(is_mono, f, ch, px);
            let (m, bitmap) = (&g.0, &g.1);
            let gx = pen.round() as i32 + m.xmin;
            let gy = baseline - m.height as i32 - m.ymin;
            for row in 0..m.height {
                let yy = gy + row as i32;
                if yy < 0 || yy >= self.h as i32 {
                    continue;
                }
                for col in 0..m.width {
                    let xx = gx + col as i32;
                    if xx < 0 || xx >= self.w as i32 {
                        continue;
                    }
                    let a = bitmap[row * m.width + col];
                    if a == 0 {
                        continue;
                    }
                    let i = yy as usize * self.w + xx as usize;
                    self.buf[i] = mix(self.buf[i], color, a as f32 / 255.0);
                }
            }
            pen += m.advance_width;
        }
        (pen - x as f32).round() as i32
    }

    /// Draw text. `y` is the top of an 8*k pixel line box; returns the drawn width.
    pub fn text(&mut self, x: i32, y: i32, s: &str, k: i32, color: u32) -> i32 {
        self.text_in(x, y, s, k, color, false)
    }

    /// Same, in the monospace face (fingerprints).
    pub fn text_mono(&mut self, x: i32, y: i32, s: &str, k: i32, color: u32) -> i32 {
        self.text_in(x, y, s, k, color, true)
    }

    fn text_in(&mut self, x: i32, y: i32, s: &str, k: i32, color: u32, mono: bool) -> i32 {
        let fonts = font::fonts();
        let face = if mono {
            fonts.mono.as_ref().or(fonts.sans.as_ref())
        } else {
            fonts.sans.as_ref()
        };
        let Some(f) = face else {
            return self.text_bitmap(x, y, s, k, color);
        };
        let px = font::px(k);
        let centre = y as f32 + 4.0 * k as f32;
        let baseline = (centre + px * 0.36).round() as i32;
        let mut pen = x as f32;
        for ch in s.chars() {
            let g = font::glyph(mono, f, ch, px);
            let (m, bitmap) = (&g.0, &g.1);
            let gx = pen.round() as i32 + m.xmin;
            let gy = baseline - m.height as i32 - m.ymin;
            for row in 0..m.height {
                let yy = gy + row as i32;
                if yy < 0 || yy >= self.h as i32 {
                    continue;
                }
                for col in 0..m.width {
                    let xx = gx + col as i32;
                    if xx < 0 || xx >= self.w as i32 {
                        continue;
                    }
                    let a = bitmap[row * m.width + col];
                    if a == 0 {
                        continue;
                    }
                    let i = yy as usize * self.w + xx as usize;
                    self.buf[i] = if a == 255 {
                        color
                    } else {
                        mix(self.buf[i], color, a as f32 / 255.0)
                    };
                }
            }
            pen += m.advance_width;
        }
        (pen - x as f32).round() as i32
    }

    fn text_bitmap(&mut self, x: i32, y: i32, s: &str, k: i32, color: u32) -> i32 {
        let mut cx = x;
        for ch in s.chars() {
            let idx = if (ch as u32) < 128 {
                ch as usize
            } else {
                b'?' as usize
            };
            let glyph = font8x8::legacy::BASIC_LEGACY[idx];
            for (row, bits) in glyph.iter().enumerate() {
                for col in 0..8 {
                    if bits >> col & 1 == 1 {
                        self.rect(cx + col * k, y + row as i32 * k, k, k, color);
                    }
                }
            }
            cx += 8 * k;
        }
        cx - x
    }
}

/// Width of `s` at pixel size `px`.
pub fn width_px(s: &str, px: f32, mono: bool) -> i32 {
    if font::face_for(mono, 'a').is_none() {
        return s.chars().count() as i32 * 8;
    }
    s.chars()
        .map(|c| match font::face_for(mono, c) {
            Some((f, m)) => font::advance(m, f, c, px),
            None => 0.0,
        })
        .sum::<f32>()
        .ceil() as i32
}

/// Shorten `s` with "…" to fit `max_w` pixels at size `px`.
pub fn fit_px(s: &str, max_w: i32, px: f32, mono: bool) -> String {
    if width_px(s, px, mono) <= max_w {
        return s.to_owned();
    }
    let mut t: Vec<char> = s.chars().collect();
    while !t.is_empty() {
        t.pop();
        let cand: String = t.iter().collect::<String>() + "…";
        if width_px(&cand, px, mono) <= max_w {
            return cand;
        }
    }
    String::new()
}

pub fn text_width(s: &str, k: i32) -> i32 {
    width_in(s, k, false)
}

pub fn text_width_mono(s: &str, k: i32) -> i32 {
    width_in(s, k, true)
}

fn width_in(s: &str, k: i32, mono: bool) -> i32 {
    let fonts = font::fonts();
    let face = if mono {
        fonts.mono.as_ref().or(fonts.sans.as_ref())
    } else {
        fonts.sans.as_ref()
    };
    match face {
        Some(f) => {
            let px = font::px(k);
            s.chars()
                .map(|c| font::advance(mono, f, c, px))
                .sum::<f32>()
                .ceil() as i32
        }
        None => s.chars().count() as i32 * 8 * k,
    }
}

// ------------------------------------------------------------------ connection bar

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BarHit {
    None,
    Bar,
    Pin,
    Minimize,
    Restore,
    Close,
    /// Send Ctrl+Alt+Del to the remote machine.
    Cad,
    /// Save a PNG of the remote screen.
    Shot,
    /// Toggle fit-to-window / 1:1.
    Scale,
    /// Menu: lock the remote computer (Win+L).
    LockRemote,
    /// Freeze the view and block input.
    Pause,
    /// Full-screen toggle in the tools (the green light does the same).
    Fullscreen,
    /// Open / close the file transfer panel.
    Files,
    /// The "⋯" menu button.
    Menu,
    /// End the session (docked header).
    End,
    /// Menu: send local files to the remote computer.
    Send,
    /// Menu: save the remote clipboard's files locally.
    Pull,
    /// Menu: turn clipboard forwarding on or off.
    Clipboard,
    /// Menu: show the connection security card.
    Security,
    /// Menu: open / close the image quality choices.
    Quality,
    /// Menu: image quality choice `i` ([`QUALITY_CHOICES`]).
    QualityPick(u8),
    /// Menu: move the visible tab to a new window.
    PopOut,
    /// Menu: move the visible tab to other window `i` ([`Toolbar::windows`]).
    MoveTo(usize),
    /// Inside the open menu, but not on a clickable row.
    MenuBody,
    /// Menu: put clipboard-history entry `i` on the remote clipboard.
    History(usize),
    /// Menu: forget the clipboard history.
    ClearHistory,
    /// Quick-connect list ("+"): saved connection `i`.
    Host(usize),
    /// Quick-connect list: "All connections…" (opens the manager).
    MoreHosts,
    /// Session tab `i`, its close button, and the "+" button.
    Tab(usize),
    TabClose(usize),
    NewTab,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TabState {
    Connecting,
    Live,
    Paused,
    Failed,
}

#[derive(Clone, Debug)]
pub struct TabInfo {
    pub title: String,
    pub active: bool,
    pub state: TabState,
    /// TLS with a verified (or pinned) certificate.
    pub secure: bool,
}

/// Live numbers for the stats chip.
#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    pub down_bps: f64,
    pub up_bps: f64,
    pub fps: u32,
    pub rtt_ms: Option<u32>,
}

/// Floating pill at the top centre of the full-screen session, styled like the GNOME Files
/// header: traffic-light window buttons on the left, host name, session tools on the right.
/// Window edge the floating (full-screen) bar hangs from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarEdge {
    Top,
    Bottom,
}

/// Horizontal position of the floating bar along its edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarAlign {
    Left,
    Center,
    Right,
}

/// A drag of the floating bar in progress.
#[derive(Clone, Copy, Debug)]
struct BarDrag {
    start: (f64, f64),
    /// Pointer position inside the bar when the drag began.
    grab: (i32, i32),
    /// Bar origin while it follows the pointer; `None` until it has moved a few pixels,
    /// so a plain click on the bar is not a drag.
    pos: Option<(i32, i32)>,
}

/// Gap between a corner-placed bar and the side of the screen.
const CORNER_GAP: i32 = 12;

pub struct Toolbar {
    pub title: String,
    pub pinned: bool,
    /// Docked = permanent full-width header (windowed mode) instead of the floating full-screen pill.
    pub docked: bool,
    /// View is frozen and input is not forwarded.
    pub paused: bool,
    /// 1:1 (pannable) view instead of fit-to-window.
    pub actual: bool,
    /// One entry per open session, in tab order.
    pub tabs: Vec<TabInfo>,
    /// Titles of the other open windows, to move a tab to.
    pub windows: Vec<String>,
    shown_until: Option<Instant>,
    /// Where the floating bar sits; the user drags it to any corner or edge centre.
    pub edge: BarEdge,
    pub align: BarAlign,
    /// Window height in physical pixels (the app updates it), needed for the bottom edge.
    pub win_h: i32,
    drag: Option<BarDrag>,
    /// The "⋯" menu is open.
    pub menu_open: bool,
    /// The file transfer panel is open (highlights its button).
    pub files_open: bool,
    /// Clipboard forwarding is on (shown in the menu).
    pub clip_on: bool,
    /// Clipboard history for the menu: (one-line preview, copied on the remote).
    pub history: Vec<(String, bool)>,
    /// Image quality of the visible session, e.g. "Balanced".
    pub quality: String,
    /// The image quality choices are unfolded in the menu.
    pub quality_open: bool,
    /// Checked choices: connection speed (0..3) and picture (3..6) in [`QUALITY_CHOICES`].
    pub quality_picked: (u8, u8),
    /// Short security summary of the visible session, e.g. "TLS · NLA".
    pub security: String,
    pub stats: Option<Stats>,
    /// The "+" quick-connect list is open, with these saved connections (name, address).
    pub hosts_open: bool,
    pub hosts: Vec<(String, String)>,
}

const HIDE_AFTER: Duration = Duration::from_millis(1800);
/// The image quality choices of the menu: three connection speeds, then three picture modes.
pub const QUALITY_CHOICES: [&str; 6] = [
    "Best quality (fast network)",
    "Balanced",
    "Low bandwidth",
    "Automatic",
    "Sharp text",
    "Smooth motion",
];

/// Height of the bar at UI scale 1.
pub const BAR_H: i32 = 40;
/// Gap between the floating bar and the screen edge it rests on.
const FLOAT_GAP: i32 = 8;

impl Toolbar {
    pub fn new(title: String) -> Self {
        let tabs = vec![TabInfo {
            title: title.clone(),
            active: true,
            state: TabState::Live,
            secure: true,
        }];
        Self {
            title,
            pinned: false,
            docked: false,
            paused: false,
            actual: false,
            tabs,
            windows: Vec::new(),
            shown_until: None,
            edge: BarEdge::Top,
            align: BarAlign::Center,
            win_h: 0,
            drag: None,
            menu_open: false,
            files_open: false,
            clip_on: true,
            history: Vec::new(),
            quality: String::new(),
            quality_open: false,
            quality_picked: (1, 3),
            security: String::new(),
            stats: None,
            hosts_open: false,
            hosts: Vec::new(),
        }
    }

    // ---- Dragging the floating bar -------------------------------------------------

    /// Pointer pressed on an empty part of the floating bar.
    pub fn begin_drag(&mut self, win_w: i32, u: i32, px: f64, py: f64) {
        let (x, y, _, _) = self.rect(win_w, u);
        self.drag = Some(BarDrag {
            start: (px, py),
            grab: (px as i32 - x, py as i32 - y),
            pos: None,
        });
    }

    /// Pointer moved while pressed. Returns true once the bar is actually being dragged.
    pub fn drag_to(&mut self, win_w: i32, u: i32, px: f64, py: f64) -> bool {
        let (_, _, w, h) = self.rect(win_w, u);
        let win_h = self.win_h;
        let Some(d) = self.drag.as_mut() else {
            return false;
        };
        let threshold = f64::from(5 * u);
        if d.pos.is_none() && (px - d.start.0).hypot(py - d.start.1) < threshold {
            return false;
        }
        let x = (px as i32 - d.grab.0).clamp(0, (win_w - w).max(0));
        let y = (py as i32 - d.grab.1).clamp(0, (win_h - h).max(0));
        d.pos = Some((x, y));
        true
    }

    pub fn is_dragging(&self) -> bool {
        self.drag.is_some_and(|d| d.pos.is_some())
    }

    /// Pointer released. Snaps the bar to the nearest corner or edge centre and returns
    /// true if it moved (the release is then not a click).
    pub fn end_drag(&mut self, win_w: i32, u: i32) -> bool {
        let Some(d) = self.drag.take() else {
            return false;
        };
        let Some((x, y)) = d.pos else {
            return false;
        };
        let (_, _, w, h) = self.rect(win_w, u); // size does not depend on the position
        let (cx, cy) = (x + w / 2, y + h / 2);
        self.edge = if cy < self.win_h / 2 {
            BarEdge::Top
        } else {
            BarEdge::Bottom
        };
        self.align = if cx < win_w / 3 {
            BarAlign::Left
        } else if cx > win_w * 2 / 3 {
            BarAlign::Right
        } else {
            BarAlign::Center
        };
        true
    }

    /// Short name of the resting place, for the toast and the saved preference.
    pub fn place_name(&self) -> &'static str {
        match (self.edge, self.align) {
            (BarEdge::Top, BarAlign::Left) => "top-left",
            (BarEdge::Top, BarAlign::Center) => "top",
            (BarEdge::Top, BarAlign::Right) => "top-right",
            (BarEdge::Bottom, BarAlign::Left) => "bottom-left",
            (BarEdge::Bottom, BarAlign::Center) => "bottom",
            (BarEdge::Bottom, BarAlign::Right) => "bottom-right",
        }
    }

    fn set_place_name(&mut self, name: &str) -> bool {
        let (edge, align) = match name.trim() {
            "top-left" => (BarEdge::Top, BarAlign::Left),
            "top" => (BarEdge::Top, BarAlign::Center),
            "top-right" => (BarEdge::Top, BarAlign::Right),
            "bottom-left" => (BarEdge::Bottom, BarAlign::Left),
            "bottom" => (BarEdge::Bottom, BarAlign::Center),
            "bottom-right" => (BarEdge::Bottom, BarAlign::Right),
            _ => return false,
        };
        self.edge = edge;
        self.align = align;
        true
    }

    /// Restore the place saved by [`Toolbar::save_place`] (top centre if none).
    pub fn load_place(&mut self) {
        if let Some(text) = place_file().and_then(|p| std::fs::read_to_string(p).ok()) {
            self.set_place_name(&text);
        }
    }

    pub fn save_place(&self) {
        if let Some(p) = place_file() {
            if let Some(dir) = p.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(p, self.place_name());
        }
    }

    /// True when the pointer at `py` touches the edge the hidden bar comes out of.
    pub fn at_reveal_edge(&self, py: f64, u: i32) -> bool {
        match self.edge {
            BarEdge::Top => py <= f64::from(u),
            BarEdge::Bottom => py >= f64::from(self.win_h - u),
        }
    }

    /// Keep (or make) the bar visible for a little while.
    pub fn touch(&mut self) {
        self.shown_until = Some(Instant::now() + HIDE_AFTER);
    }

    pub fn visible(&self) -> bool {
        self.pinned
            || self.drag.is_some() // never hide the bar from under the pointer mid-drag
            || self
                .shown_until
                .map(|t| Instant::now() < t)
                .unwrap_or(false)
    }

    pub fn hide_deadline(&self) -> Option<Instant> {
        if self.pinned {
            None
        } else {
            self.shown_until.filter(|t| *t > Instant::now())
        }
    }

    pub fn hide_now(&mut self) {
        self.shown_until = None;
    }

    /// (x, y, w, h) in physical pixels. `u` is the UI scale (1 = 96 dpi).
    pub fn rect(&self, win_w: i32, u: i32) -> (i32, i32, i32, i32) {
        let h = BAR_H * u;
        if self.docked {
            return (0, 0, win_w, h);
        }
        let extra = self.tabs.len().saturating_sub(1) as i32 * 170 * u;
        let w = (700 * u + extra).min(win_w);
        if let Some((x, y)) = self.drag.and_then(|d| d.pos) {
            return (x, y, w, h);
        }
        let gap = CORNER_GAP * u;
        let x = match self.align {
            BarAlign::Left => gap.min((win_w - w).max(0)),
            BarAlign::Center => (win_w - w) / 2,
            BarAlign::Right => (win_w - w - gap).max(0),
        };
        let y = match self.edge {
            BarEdge::Top => FLOAT_GAP * u,
            BarEdge::Bottom => (self.win_h - h - FLOAT_GAP * u).max(0),
        };
        (x, y, w, h)
    }

    /// Session tools from the right edge inwards, with their half widths (unscaled).
    fn tools(&self) -> Vec<(BarHit, i32)> {
        let mut v = Vec::new();
        if self.docked {
            v.push((BarHit::End, 23));
        }
        v.extend([
            (BarHit::Menu, 15),
            (BarHit::Pause, 15),
            (BarHit::Fullscreen, 15),
            (BarHit::Files, 15),
            (BarHit::Shot, 15),
            (BarHit::Cad, 20),
        ]);
        v
    }

    /// Hit areas as (kind, centre-x, half-width).
    fn buttons(&self, win_w: i32, u: i32) -> Vec<(BarHit, i32, i32)> {
        let (x, _, w, _) = self.rect(win_w, u);
        let c0 = x + 20 * u;
        let mut v = vec![
            (BarHit::Close, c0, 9 * u),
            (BarHit::Minimize, c0 + 19 * u, 9 * u),
            (BarHit::Restore, c0 + 38 * u, 9 * u),
        ];
        let mut right = x + w - 8 * u;
        for (hit, half) in self.tools() {
            let cx = right - half * u;
            v.push((hit, cx, half * u));
            right = cx - half * u - 3 * u;
        }
        v
    }

    /// Left edge of the session tools.
    fn tools_left(&self, win_w: i32, u: i32) -> i32 {
        self.buttons(win_w, u)
            .iter()
            .skip(3)
            .map(|b| b.1 - b.2)
            .min()
            .unwrap_or(0)
    }

    fn tabs_left(&self, win_w: i32, u: i32) -> i32 {
        self.rect(win_w, u).0 + 20 * u + 38 * u + 9 * u + 14 * u
    }

    /// Stats chip contents: (arrow icon before the text, text, colour).
    fn stats_segments(&self) -> Option<Vec<(Option<Icon>, String, u32)>> {
        let s = self.stats.as_ref()?;
        let sep = if self.docked { " · " } else { " / " };
        let mut v = vec![
            (Some(Icon::ArrowDown), rate(s.down_bps), OK),
            (None, sep.to_string(), DIM),
            (Some(Icon::ArrowUp), rate(s.up_bps), ACCENT_HI),
        ];
        if self.docked {
            v.push((None, format!(" · {} FPS", s.fps), DIM));
            if let Some(ms) = s.rtt_ms {
                v.push((None, format!(" · {ms} ms"), DIM));
            }
        }
        Some(v)
    }

    fn stats_width(&self, u: i32) -> Option<i32> {
        let segs = self.stats_segments()?;
        Some(
            segs.iter()
                .map(|(icon, t, _)| {
                    width_px(t, 11.0 * u as f32, true) + if icon.is_some() { 14 * u } else { 0 }
                })
                .sum::<i32>(),
        )
    }

    /// Stats chip as (x, width), when there is room for it next to the tabs.
    fn stats_rect(&self, win_w: i32, u: i32) -> Option<(i32, i32)> {
        let w = self.stats_width(u)? + 22 * u;
        let x = self.tools_left(win_w, u) - 8 * u - w;
        (x >= self.tabs_left(win_w, u) + 190 * u).then_some((x, w))
    }

    /// Natural width of tab `i` (badge, title, close button).
    fn tab_natural(&self, info: &TabInfo, u: i32) -> i32 {
        let badge = badge_of(info).map_or(0, |(l, _, shield)| {
            badge_width(l, shield, !self.docked, u) + 8 * u
        });
        10 * u + badge + width_px(&info.title, 13.0 * u as f32, false) + 34 * u
    }

    /// Tab rectangles as (x, width), and the x of the "+" button.
    fn tab_layout(&self, win_w: i32, u: i32) -> (Vec<(i32, i32)>, i32) {
        let tab_left = self.tabs_left(win_w, u);
        let limit = self
            .stats_rect(win_w, u)
            .map_or(self.tools_left(win_w, u), |(x, _)| x);
        let room = (limit - 10 * u - tab_left - 32 * u).max(0);
        let n = self.tabs.len().max(1) as i32;
        let share = (room / n - 6 * u).max(48 * u);
        let mut x = tab_left;
        let mut v = Vec::new();
        for info in &self.tabs {
            let w = self.tab_natural(info, u).clamp(110 * u, 260 * u).min(share);
            v.push((x, w));
            x += w + 6 * u;
        }
        (v, x)
    }

    /// The "⋯" menu: rows and where each sits.
    fn menu_rows(&self) -> Vec<MenuRow> {
        let mut v = vec![
            MenuRow::Section("FILE TRANSFER"),
            MenuRow::Item {
                hit: BarHit::Send,
                icon: Icon::Upload,
                tint: ACCENT_HI,
                label: "Send files: Local → Host".into(),
                right: String::new(),
            },
            MenuRow::Item {
                hit: BarHit::Pull,
                icon: Icon::Download,
                tint: OK,
                label: "Download: Host → Local".into(),
                right: String::new(),
            },
            MenuRow::Divider,
            MenuRow::Section("SECURITY & STREAM"),
            MenuRow::Item {
                hit: BarHit::Security,
                icon: Icon::ShieldCheck,
                tint: if self.secure() { OK } else { WARN },
                label: "Connection security".into(),
                right: self.security.clone(),
            },
            MenuRow::Item {
                hit: BarHit::Quality,
                icon: Icon::Sparkle,
                tint: 0x00_c0_84_fc,
                label: "Image quality".into(),
                right: self.quality.clone(),
            },
            MenuRow::Item {
                hit: BarHit::Clipboard,
                icon: Icon::Clipboard,
                tint: ACCENT_HI,
                label: "Sync clipboard".into(),
                right: if self.clip_on {
                    "On".into()
                } else {
                    "Off".into()
                },
            },
            MenuRow::Item {
                hit: BarHit::Scale,
                icon: Icon::Fit,
                tint: DIM,
                label: if self.actual {
                    "Fit to window".into()
                } else {
                    "Actual size (1:1)".into()
                },
                right: String::new(),
            },
            MenuRow::Item {
                hit: BarHit::LockRemote,
                icon: Icon::Lock,
                tint: DIM,
                label: "Lock remote computer".into(),
                right: "Win+L".into(),
            },
        ];
        if self.quality_open {
            let at = v
                .iter()
                .position(|r| {
                    matches!(
                        r,
                        MenuRow::Item {
                            hit: BarHit::Quality,
                            ..
                        }
                    )
                })
                .map_or(v.len(), |i| i + 1);
            let mut sub = vec![MenuRow::Sub("CONNECTION SPEED")];
            for i in 0..6u8 {
                if i == 3 {
                    sub.push(MenuRow::Sub("PICTURE"));
                }
                sub.push(MenuRow::Choice {
                    hit: BarHit::QualityPick(i),
                    label: QUALITY_CHOICES[usize::from(i)],
                    checked: i == self.quality_picked.0 || i == self.quality_picked.1,
                });
            }
            v.splice(at..at, sub);
        }
        if !self.docked {
            v.push(MenuRow::Item {
                hit: BarHit::Pin,
                icon: Icon::Pin,
                tint: DIM,
                label: if self.pinned {
                    "Unpin toolbar".into()
                } else {
                    "Pin toolbar".into()
                },
                right: String::new(),
            });
        }
        if self.tabs.len() > 1 {
            v.push(MenuRow::Item {
                hit: BarHit::PopOut,
                icon: Icon::Expand,
                tint: DIM,
                label: "Move tab to new window".into(),
                right: String::new(),
            });
        }
        for (i, title) in self.windows.iter().enumerate() {
            v.push(MenuRow::Item {
                hit: BarHit::MoveTo(i),
                icon: Icon::Shrink,
                tint: DIM,
                label: "Move tab to window".into(),
                right: title.clone(),
            });
        }
        if !self.history.is_empty() {
            v.push(MenuRow::Divider);
            v.push(MenuRow::Section("CLIPBOARD HISTORY"));
            for (i, (preview, from_remote)) in self.history.iter().enumerate() {
                v.push(MenuRow::Item {
                    hit: BarHit::History(i),
                    icon: if *from_remote {
                        Icon::ArrowDown
                    } else {
                        Icon::ArrowUp
                    },
                    tint: if *from_remote { OK } else { ACCENT_HI },
                    label: preview.clone(),
                    right: if *from_remote {
                        "remote".into()
                    } else {
                        "local".into()
                    },
                });
            }
            v.push(MenuRow::Item {
                hit: BarHit::ClearHistory,
                icon: Icon::Close,
                tint: DIM,
                label: "Clear clipboard history".into(),
                right: String::new(),
            });
        }
        v.push(MenuRow::Divider);
        v.push(MenuRow::Item {
            hit: BarHit::Close,
            icon: Icon::PlugOff,
            tint: DANGER,
            label: "Disconnect active session".into(),
            right: String::new(),
        });
        v
    }

    fn secure(&self) -> bool {
        self.tabs
            .iter()
            .find(|t| t.active)
            .is_some_and(|t| t.secure)
    }

    /// Menu box (x, y, w, h) and each row's top and height.
    fn menu_layout(&self, win_w: i32, u: i32) -> (Bounds, Vec<(MenuRow, i32, i32)>) {
        let (_, by, _, bh) = self.rect(win_w, u);
        let anchor = self
            .buttons(win_w, u)
            .iter()
            .find(|b| b.0 == BarHit::Menu)
            .map_or(win_w, |b| b.1 + b.2);
        let w = 310 * u;
        let pad = 6 * u;
        let rows = self.menu_rows();
        let total: i32 = rows.iter().map(|r| r.height(u)).sum::<i32>() + 2 * pad;
        let x = (anchor - w).clamp(4 * u, (win_w - w - 4 * u).max(4 * u));
        let y = if !self.docked && self.edge == BarEdge::Bottom {
            by - 6 * u - total
        } else {
            by + bh + 6 * u
        };
        let mut placed = Vec::new();
        let mut ry = y + pad;
        for r in rows {
            let h = r.height(u);
            placed.push((r, ry, h));
            ry += h;
        }
        ((x, y, w, total), placed)
    }

    /// Quick-connect list box (x, y, w, h), its row height and first row top.
    fn hosts_layout(&self, win_w: i32, u: i32) -> (Bounds, i32, i32) {
        let (_, by, _, bh) = self.rect(win_w, u);
        let (_, plus_x) = self.tab_layout(win_w, u);
        let rows = self.hosts.len().min(12) as i32 + 1; // + "All connections…"
        let (row_h, head) = (32 * u, 30 * u);
        let w = 260 * u;
        let h = head + rows * row_h + 8 * u;
        let x = (plus_x - 20 * u).clamp(4 * u, (win_w - w - 4 * u).max(4 * u));
        let y = if !self.docked && self.edge == BarEdge::Bottom {
            by - 6 * u - h
        } else {
            by + bh + 6 * u
        };
        ((x, y, w, h), row_h, y + head)
    }

    pub fn hit(&self, win_w: i32, u: i32, px: f64, py: f64) -> BarHit {
        let (pxi, pyi) = (px as i32, py as i32);
        if self.hosts_open {
            let ((hx, hy, hw, hh), row_h, first) = self.hosts_layout(win_w, u);
            if pxi >= hx && pxi < hx + hw && pyi >= hy && pyi < hy + hh {
                if pyi >= first {
                    let i = ((pyi - first) / row_h) as usize;
                    let shown = self.hosts.len().min(12);
                    return if i < shown {
                        BarHit::Host(i)
                    } else if i == shown {
                        BarHit::MoreHosts
                    } else {
                        BarHit::MenuBody
                    };
                }
                return BarHit::MenuBody;
            }
        }
        if self.menu_open {
            let ((mx, my, mw, mh), rows) = self.menu_layout(win_w, u);
            if pxi >= mx && pxi < mx + mw && pyi >= my && pyi < my + mh {
                for (row, ry, rh) in rows {
                    if let MenuRow::Item { hit, .. } | MenuRow::Choice { hit, .. } = row {
                        if pyi >= ry && pyi < ry + rh {
                            return hit;
                        }
                    }
                }
                return BarHit::MenuBody;
            }
        }
        let (x, y, w, h) = self.rect(win_w, u);
        if pxi < x || pxi >= x + w || pyi < y || pyi >= y + h {
            return BarHit::None;
        }
        for (hit, cx, half) in self.buttons(win_w, u) {
            if (pxi - cx).abs() <= half {
                return hit;
            }
        }
        let (tabs, plus_x) = self.tab_layout(win_w, u);
        let cy = y + h / 2;
        if (pyi - cy).abs() <= 14 * u {
            for (i, (tx, tw)) in tabs.iter().enumerate() {
                if pxi >= *tx && pxi < tx + tw {
                    return if pxi >= tx + tw - 26 * u {
                        BarHit::TabClose(i)
                    } else {
                        BarHit::Tab(i)
                    };
                }
            }
            if pxi >= plus_x && pxi < plus_x + 28 * u {
                return BarHit::NewTab;
            }
        }
        BarHit::Bar
    }

    /// Short hover text for a button.
    pub fn tip(&self, hit: BarHit) -> Option<&'static str> {
        Some(match hit {
            BarHit::Close => "Disconnect",
            BarHit::Minimize => "Minimize",
            BarHit::Restore | BarHit::Fullscreen => "Toggle full screen",
            BarHit::Cad => "Send Ctrl+Alt+Del",
            BarHit::Shot => "Copy screen to clipboard",
            BarHit::Files => "File transfers",
            BarHit::Menu => "More",
            BarHit::End => "End session",
            BarHit::Pause => {
                if self.paused {
                    "Resume"
                } else {
                    "Pause"
                }
            }
            BarHit::TabClose(_) => "Close tab",
            BarHit::NewTab => "Open another connection",
            _ => return None,
        })
    }

    pub fn draw(&self, c: &mut Canvas, u: i32, hover: BarHit) {
        let (x, y, w, h) = self.rect(c.w as i32, u);
        let uf = u as f32;
        if self.docked {
            c.rect(x, y, w, h, BAR);
            c.rect(x, y + h - u, w, u, EDGE);
        } else if self.is_dragging() {
            c.rrect(x - 2 * u, y - 2 * u, w + 4 * u, h + 4 * u, 15 * u, ACCENT);
            c.rrect(x, y, w, h, 13 * u, BAR);
        } else {
            c.rrect(x - u, y - u, w + 2 * u, h + 2 * u, 14 * u, EDGE);
            c.rrect(x, y, w, h, 13 * u, BAR);
        }
        let cy = y + h / 2;
        let buttons = self.buttons(c.w as i32, u);
        for &(hit, cx, half) in &buttons {
            let hot = hover == hit;
            match hit {
                BarHit::Close | BarHit::Minimize | BarHit::Restore => {
                    let (col, glyph_col) = match hit {
                        BarHit::Close => (RED, 0x005c_100c),
                        BarHit::Minimize => (YELLOW, 0x006b_4b00),
                        _ => (GREEN, 0x000b_5516),
                    };
                    c.ring(cx as f32, cy as f32, 6.0 * uf, 0.0, col);
                    if hot {
                        let g = 2.6 * uf;
                        let (fx, fy) = (cx as f32, cy as f32);
                        match hit {
                            BarHit::Close => {
                                c.stroke(fx - g, fy - g, fx + g, fy + g, 1.3 * uf, glyph_col);
                                c.stroke(fx - g, fy + g, fx + g, fy - g, 1.3 * uf, glyph_col);
                            }
                            BarHit::Minimize => {
                                c.stroke(fx - g, fy, fx + g, fy, 1.3 * uf, glyph_col)
                            }
                            _ => {
                                c.stroke(fx - g, fy, fx + g, fy, 1.3 * uf, glyph_col);
                                c.stroke(fx, fy - g, fx, fy + g, 1.3 * uf, glyph_col);
                            }
                        }
                    }
                }
                BarHit::End => {
                    let (bw, bh) = (2 * half - 2 * u, 26 * u);
                    let bx = cx - bw / 2;
                    let fill = if hot {
                        mix(BAR, DANGER, 0.32)
                    } else {
                        mix(BAR, DANGER, 0.16)
                    };
                    c.rrect(bx, cy - bh / 2, bw, bh, 7 * u, mix(BAR, DANGER, 0.5));
                    c.rrect(bx + u, cy - bh / 2 + u, bw - 2 * u, bh - 2 * u, 6 * u, fill);
                    let tw = width_px("End", 12.0 * uf, false);
                    c.text_px(cx - tw / 2, cy, "End", 12.0 * uf, DANGER, false);
                }
                BarHit::Cad => {
                    let (bw, bh) = (2 * half - 4 * u, 24 * u);
                    let bx = cx - bw / 2;
                    c.rrect(
                        bx,
                        cy - bh / 2,
                        bw,
                        bh,
                        6 * u,
                        if hot { ACCENT_HI } else { EDGE },
                    );
                    c.rrect(
                        bx + u,
                        cy - bh / 2 + u,
                        bw - 2 * u,
                        bh - 2 * u,
                        5 * u,
                        if hot { BAR_HOVER } else { RAISED },
                    );
                    let tw = width_px("DEL", 10.5 * uf, true);
                    c.text_px(cx - tw / 2, cy, "DEL", 10.5 * uf, FG, true);
                }
                _ => {
                    let on = match hit {
                        BarHit::Pause => self.paused,
                        BarHit::Files => self.files_open,
                        BarHit::Menu => self.menu_open,
                        _ => false,
                    };
                    let s = 28 * u;
                    if on {
                        c.rrect(cx - s / 2, cy - s / 2, s, s, 7 * u, ACCENT_HI);
                        c.rrect(
                            cx - s / 2 + u,
                            cy - s / 2 + u,
                            s - 2 * u,
                            s - 2 * u,
                            6 * u,
                            mix(BAR, ACCENT, 0.35),
                        );
                    } else if hot {
                        c.rrect(cx - s / 2, cy - s / 2, s, s, 7 * u, BAR_HOVER);
                    }
                    let col = if on || hot { FG } else { DIM };
                    let icon = match hit {
                        BarHit::Shot => Icon::Camera,
                        BarHit::Files => Icon::Files,
                        BarHit::Fullscreen => {
                            if self.docked {
                                Icon::Expand
                            } else {
                                Icon::Shrink
                            }
                        }
                        BarHit::Pause => {
                            if self.paused {
                                Icon::Play
                            } else {
                                Icon::Pause
                            }
                        }
                        _ => Icon::Dots,
                    };
                    icons::draw(c, icon, cx, cy, 16.0 * uf, col);
                }
            }
        }

        // Stats chip: live throughput, frame rate and round trip.
        if let (Some((sx, sw)), Some(segs)) =
            (self.stats_rect(c.w as i32, u), self.stats_segments())
        {
            let sh = 24 * u;
            c.rrect(sx, cy - sh / 2, sw, sh, 7 * u, EDGE);
            c.rrect(
                sx + u,
                cy - sh / 2 + u,
                sw - 2 * u,
                sh - 2 * u,
                6 * u,
                RAISED,
            );
            let mut pen = sx + 11 * u;
            for (icon, t, col) in segs {
                if let Some(i) = icon {
                    icons::draw(c, i, pen + 5 * u, cy, 11.0 * uf, col);
                    pen += 14 * u;
                }
                pen += c.text_px(pen, cy, &t, 11.0 * uf, col, true);
            }
        }

        // Session tabs.
        let (tab_rects, plus_x) = self.tab_layout(c.w as i32, u);
        for (i, ((tx, tw), info)) in tab_rects.iter().zip(self.tabs.iter()).enumerate() {
            let (tab_h, tab_y) = (30 * u, cy - 15 * u);
            let hot = matches!(hover, BarHit::Tab(j) | BarHit::TabClose(j) if j == i);
            if info.active {
                c.rrect(*tx, tab_y, *tw, tab_h, 9 * u, 0x00_33_41_55);
                c.rrect(tx + u, tab_y + u, tw - 2 * u, tab_h - 2 * u, 8 * u, RAISED);
            } else if hot {
                c.rrect(*tx, tab_y, *tw, tab_h, 9 * u, BAR_HOVER);
            }
            let mut pen = tx + 8 * u;
            if let Some((label, col, shield)) = badge_of(info) {
                pen += draw_badge(c, pen, cy, label, col, shield, !self.docked, u) + 8 * u;
            }
            let close_w = 26 * u;
            let room = (tx + tw - close_w - pen).max(0);
            let title = fit_px(&info.title, room, 13.0 * uf, false);
            c.text_px(
                pen,
                cy,
                &title,
                13.0 * uf,
                if info.active { FG } else { DIM },
                false,
            );
            let xc = tx + tw - 14 * u;
            let close_hot = matches!(hover, BarHit::TabClose(j) if j == i);
            if close_hot {
                c.circle(xc, cy, 9 * u, BAR_HOVER);
            }
            if info.active || hot {
                icons::draw(
                    c,
                    Icon::Close,
                    xc,
                    cy,
                    13.0 * uf,
                    if close_hot { FG } else { DIM },
                );
            }
        }
        {
            let pc = plus_x + 14 * u;
            if hover == BarHit::NewTab {
                c.circle(pc, cy, 12 * u, BAR_HOVER);
            }
            icons::draw(
                c,
                Icon::Plus,
                pc,
                cy,
                15.0 * uf,
                if hover == BarHit::NewTab { FG } else { DIM },
            );
        }

        // Tooltip on the open side of the bar (below it at the top, above it at the bottom).
        if let Some(tip) = self
            .tip(hover)
            .filter(|_| !self.is_dragging() && !self.menu_open && !self.hosts_open)
        {
            let anchor =
                buttons
                    .iter()
                    .find(|b| b.0 == hover)
                    .map(|b| b.1)
                    .or_else(|| match hover {
                        BarHit::TabClose(i) => tab_rects.get(i).map(|(tx, tw)| tx + tw - 14 * u),
                        BarHit::NewTab => Some(plus_x + 14 * u),
                        _ => None,
                    });
            if let Some(ax) = anchor {
                let px = 12.0 * uf;
                let tw = width_px(tip, px, false);
                let (bw, bh) = (tw + 18 * u, 26 * u);
                let bx = (ax - bw / 2).clamp(2 * u, (c.w as i32 - bw - 2 * u).max(2 * u));
                let by = if !self.docked && self.edge == BarEdge::Bottom {
                    y - bh - 8 * u
                } else {
                    y + h + 8 * u
                };
                c.rrect(bx - u, by - u, bw + 2 * u, bh + 2 * u, 7 * u, EDGE);
                c.rrect(bx, by, bw, bh, 6 * u, 0x00_2b_34_43);
                c.text_px(bx + 9 * u, by + bh / 2, tip, px, FG, false);
            }
        }

        if self.menu_open {
            self.draw_menu(c, u, hover);
        }
        if self.hosts_open {
            self.draw_hosts(c, u, hover);
        }
    }

    fn draw_hosts(&self, c: &mut Canvas, u: i32, hover: BarHit) {
        let uf = u as f32;
        let ((x, y, w, h), row_h, first) = self.hosts_layout(c.w as i32, u);
        c.rrect(x - u, y - u, w + 2 * u, h + 2 * u, 13 * u, EDGE);
        c.rrect(x, y, w, h, 12 * u, 0x00_16_1c_27);
        c.text_px(
            x + 16 * u,
            y + 18 * u,
            "OPEN HOST IN NEW TAB",
            10.5 * uf,
            DIM,
            false,
        );
        let shown = self.hosts.len().min(12);
        for (i, (name, host)) in self.hosts.iter().take(shown).enumerate() {
            let ry = first + i as i32 * row_h;
            if hover == BarHit::Host(i) {
                c.rrect(
                    x + 6 * u,
                    ry + 2 * u,
                    w - 12 * u,
                    row_h - 4 * u,
                    7 * u,
                    BAR_HOVER,
                );
            }
            let hw = width_px(host, 11.0 * uf, true);
            let name = fit_px(name, w - 44 * u - hw, 13.0 * uf, false);
            c.text_px(x + 16 * u, ry + row_h / 2, &name, 13.0 * uf, FG, false);
            c.text_px(
                x + w - 16 * u - hw,
                ry + row_h / 2,
                host,
                11.0 * uf,
                DIM,
                true,
            );
        }
        let ry = first + shown as i32 * row_h;
        if hover == BarHit::MoreHosts {
            c.rrect(
                x + 6 * u,
                ry + 2 * u,
                w - 12 * u,
                row_h - 4 * u,
                7 * u,
                BAR_HOVER,
            );
        }
        if shown == 0 {
            c.text_px(
                x + 16 * u,
                ry + row_h / 2,
                "No saved connections yet",
                13.0 * uf,
                DIM,
                false,
            );
        } else {
            icons::draw(
                c,
                Icon::Plus,
                x + 22 * u,
                ry + row_h / 2,
                13.0 * uf,
                ACCENT_HI,
            );
            c.text_px(
                x + 34 * u,
                ry + row_h / 2,
                "All connections…",
                13.0 * uf,
                ACCENT_HI,
                false,
            );
        }
    }

    fn draw_menu(&self, c: &mut Canvas, u: i32, hover: BarHit) {
        let uf = u as f32;
        let ((mx, my, mw, mh), rows) = self.menu_layout(c.w as i32, u);
        c.rrect(mx - u, my - u, mw + 2 * u, mh + 2 * u, 13 * u, EDGE);
        c.rrect(mx, my, mw, mh, 12 * u, 0x00_16_1c_27);
        for (row, ry, rh) in rows {
            match row {
                MenuRow::Section(label) => {
                    c.text_px(
                        mx + 18 * u,
                        ry + rh / 2 + 2 * u,
                        label,
                        10.5 * uf,
                        DIM,
                        false,
                    );
                }
                MenuRow::Sub(label) => {
                    c.text_px(
                        mx + 42 * u,
                        ry + rh / 2 + 2 * u,
                        label,
                        9.5 * uf,
                        DIM,
                        false,
                    );
                }
                MenuRow::Choice {
                    hit,
                    label,
                    checked,
                } => {
                    if hover == hit {
                        c.rrect(
                            mx + 30 * u,
                            ry + 2 * u,
                            mw - 36 * u,
                            rh - 4 * u,
                            6 * u,
                            BAR_HOVER,
                        );
                    }
                    let cyr = ry + rh / 2;
                    if checked {
                        icons::draw(c, Icon::Check, mx + 50 * u, cyr, 13.0 * uf, ACCENT_HI);
                    }
                    c.text_px(
                        mx + 64 * u,
                        cyr,
                        label,
                        12.5 * uf,
                        if checked { FG } else { DIM },
                        false,
                    );
                }
                MenuRow::Divider => {
                    c.rect(mx + 12 * u, ry + rh / 2, mw - 24 * u, u.max(1), EDGE);
                }
                MenuRow::Item {
                    hit,
                    icon,
                    tint,
                    label,
                    right,
                } => {
                    let interactive = hit != BarHit::MenuBody;
                    if interactive && hover == hit {
                        c.rrect(
                            mx + 6 * u,
                            ry + 2 * u,
                            mw - 12 * u,
                            rh - 4 * u,
                            7 * u,
                            BAR_HOVER,
                        );
                    }
                    let cyr = ry + rh / 2;
                    icons::draw(c, icon, mx + 26 * u, cyr, 15.0 * uf, tint);
                    let label_col = if hit == BarHit::Close { DANGER } else { FG };
                    c.text_px(mx + 42 * u, cyr, &label, 13.0 * uf, label_col, false);
                    let arrow = match hit {
                        BarHit::Send => Some(Icon::ArrowUp),
                        BarHit::Pull => Some(Icon::ArrowDown),
                        BarHit::Quality if self.quality_open => Some(Icon::ChevronUp),
                        BarHit::Quality => Some(Icon::ChevronDown),
                        _ => None,
                    };
                    if let Some(a) = arrow {
                        icons::draw(c, a, mx + mw - 22 * u, cyr, 12.0 * uf, DIM);
                    }
                    // the chevron sits where the value would end
                    let right_end = if hit == BarHit::Quality { 34 } else { 16 };
                    if !right.is_empty() {
                        let rc = match right.as_str() {
                            "On" => OK,
                            _ if hit == BarHit::Security && self.secure() => OK,
                            _ => DIM,
                        };
                        // never over the label: shorten the value to the room left
                        let label_end =
                            mx + 42 * u + width_px(&label, 13.0 * uf, false) + 12 * u;
                        let right =
                            fit_px(&right, mx + mw - right_end * u - label_end, 11.0 * uf, true);
                        let rw = width_px(&right, 11.0 * uf, true);
                        c.text_px(
                            mx + mw - right_end * u - rw,
                            cyr,
                            &right,
                            11.0 * uf,
                            rc,
                            true,
                        );
                    }
                }
            }
        }
    }
}

/// Status badge of a tab: label, colour, and whether to draw the shield.
fn badge_of(info: &TabInfo) -> Option<(&'static str, u32, bool)> {
    match info.state {
        TabState::Live if info.secure => Some(("Secure", OK, true)),
        TabState::Live => Some(("Unverified", WARN, true)),
        TabState::Paused => Some(("Paused", WARN, false)),
        TabState::Failed => Some(("Failed", DANGER, false)),
        TabState::Connecting => Some(("Connecting", DIM, false)),
    }
}

/// Badge width; `compact` (floating bar) shows only the shield, or only the label.
fn badge_width(label: &str, shield: bool, compact: bool, u: i32) -> i32 {
    if compact && shield {
        return 22 * u;
    }
    width_px(label, 11.0 * u as f32, false) + 16 * u + if shield { 14 * u } else { 0 }
}

/// Outlined pill with an optional shield; returns its width.
#[allow(clippy::too_many_arguments)]
fn draw_badge(
    c: &mut Canvas,
    x: i32,
    cy: i32,
    label: &str,
    col: u32,
    shield: bool,
    compact: bool,
    u: i32,
) -> i32 {
    let w = badge_width(label, shield, compact, u);
    let h = if compact && shield { 22 * u } else { 20 * u };
    c.rrect(x, cy - h / 2, w, h, 6 * u, mix(BAR, col, 0.45));
    c.rrect(
        x + u,
        cy - h / 2 + u,
        w - 2 * u,
        h - 2 * u,
        5 * u,
        mix(RAISED, col, 0.14),
    );
    if compact && shield {
        icons::draw(c, Icon::Shield, x + w / 2, cy, 12.0 * u as f32, col);
        return w;
    }
    let mut tx = x + 8 * u;
    if shield {
        icons::draw(c, Icon::Shield, tx + 5 * u, cy, 11.0 * u as f32, col);
        tx += 14 * u;
    }
    c.text_px(tx, cy, label, 11.0 * u as f32, col, false);
    w
}

/// "512 KB/s", "4.5 MB/s".
pub fn rate(bps: f64) -> String {
    if bps >= 1024.0 * 1024.0 {
        format!("{:.1} MB/s", bps / (1024.0 * 1024.0))
    } else {
        format!("{:.0} KB/s", bps / 1024.0)
    }
}

/// (x, y, w, h) in pixels.
type Bounds = (i32, i32, i32, i32);

/// One row of the "⋯" menu.
#[derive(Clone, Debug)]
enum MenuRow {
    Section(&'static str),
    /// Small heading inside the unfolded image quality choices.
    Sub(&'static str),
    /// One image quality choice (a check mark when it is the current one).
    Choice {
        hit: BarHit,
        label: &'static str,
        checked: bool,
    },
    Divider,
    Item {
        hit: BarHit,
        icon: Icon,
        tint: u32,
        label: String,
        right: String,
    },
}

impl MenuRow {
    fn height(&self, u: i32) -> i32 {
        match self {
            MenuRow::Section(_) => 26 * u,
            MenuRow::Sub(_) => 22 * u,
            MenuRow::Choice { .. } => 28 * u,
            MenuRow::Divider => 9 * u,
            MenuRow::Item { .. } => 32 * u,
        }
    }
}

/// `<config>/nexdesk/viewer-bar`: where the floating session bar was last left.
fn place_file() -> Option<std::path::PathBuf> {
    nexdesk_core::settings::default_path().and_then(|p| p.parent().map(|d| d.join("viewer-bar")))
}

// ------------------------------------------------------------------ modal dialog

#[derive(Default)]
pub struct Modal {
    pub heading: String,
    pub lines: Vec<(String, u32)>,
    pub accent: u32,
    pub accept: Option<String>,
    pub reject: String,
    pub reply: Option<std::sync::mpsc::Sender<bool>>,
    /// Several answers instead of accept / reject (left to right). Picking one calls `pick`.
    pub choices: Vec<String>,
    /// Highlighted choice, also taken by Enter.
    pub primary: usize,
    /// Choice taken by Escape.
    pub escape: usize,
    pub pick: Option<Box<dyn FnOnce(usize)>>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ModalHit {
    None,
    Accept,
    Reject,
    Choice(usize),
}

impl Modal {
    const PAD: i32 = 28;
    const HEAD: i32 = 52;
    const CHOICE_W: i32 = 118;

    /// Rectangles of the `choices` buttons, right-aligned on the button row.
    fn choice_rects(&self, win_w: i32, win_h: i32, u: i32) -> Vec<(i32, i32, i32, i32)> {
        let (x, y, w, h) = self.geometry(win_w, win_h, u);
        let (bw, bh, gap) = (Self::CHOICE_W * u, 36 * u, 10 * u);
        let n = self.choices.len() as i32;
        let start = x + w - 20 * u - n * bw - (n - 1).max(0) * gap;
        (0..n)
            .map(|i| (start + i * (bw + gap), y + h - bh - 20 * u, bw, bh))
            .collect()
    }

    fn is_mono(line: &str) -> bool {
        line.starts_with("  ") && !line.trim().is_empty()
    }

    fn line_h(line: &str) -> i32 {
        if line.is_empty() {
            10
        } else {
            21
        }
    }

    fn line_w(line: &str, u: i32) -> i32 {
        if Self::is_mono(line) {
            text_width_mono(line, u.max(1))
        } else {
            text_width(line, u.max(1))
        }
    }

    fn geometry(&self, win_w: i32, win_h: i32, u: i32) -> (i32, i32, i32, i32) {
        let widest = self
            .lines
            .iter()
            .map(|(l, _)| Self::line_w(l, u))
            .chain(std::iter::once(text_width(&self.heading, 2 * u) + 60 * u))
            .max()
            .unwrap_or(0);
        let buttons = self.choices.len() as i32 * (Self::CHOICE_W + 10) * u + 30 * u;
        let w = (widest + 2 * Self::PAD * u)
            .max(480 * u)
            .max(buttons)
            .min((win_w - 20).max(1));
        let body: i32 = self.lines.iter().map(|(l, _)| Self::line_h(l)).sum();
        let h = (Self::PAD + Self::HEAD + body + 24 + 32 + 20) * u;
        ((win_w - w) / 2, ((win_h - h) / 2).max(0), w, h)
    }

    fn button_rects(
        &self,
        win_w: i32,
        win_h: i32,
        u: i32,
    ) -> (Option<(i32, i32, i32, i32)>, (i32, i32, i32, i32)) {
        let (x, y, w, h) = self.geometry(win_w, win_h, u);
        let (bw, bh) = (180 * u, 36 * u);
        let by = y + h - bh - 20 * u;
        let reject = (x + w - bw - 20 * u, by, bw, bh);
        let accept = self
            .accept
            .as_ref()
            .map(|_| (x + w - 2 * bw - 32 * u, by, bw, bh));
        (accept, reject)
    }

    pub fn hit(&self, win_w: i32, win_h: i32, u: i32, px: f64, py: f64) -> ModalHit {
        let inside = |r: (i32, i32, i32, i32)| {
            let (px, py) = (px as i32, py as i32);
            px >= r.0 && px < r.0 + r.2 && py >= r.1 && py < r.1 + r.3
        };
        if !self.choices.is_empty() {
            return self
                .choice_rects(win_w, win_h, u)
                .into_iter()
                .position(inside)
                .map_or(ModalHit::None, ModalHit::Choice);
        }
        let (a, r) = self.button_rects(win_w, win_h, u);
        if a.map(inside).unwrap_or(false) {
            ModalHit::Accept
        } else if inside(r) {
            ModalHit::Reject
        } else {
            ModalHit::None
        }
    }

    pub fn draw(&self, c: &mut Canvas, u: i32, hover: ModalHit) {
        // dim everything behind the dialog
        for p in c.buf.iter_mut() {
            *p = mix(*p, 0, 0.62);
        }
        let (x, y, w, h) = self.geometry(c.w as i32, c.h as i32, u);
        // soft shadow, border, card
        c.rrect(
            x - 3 * u,
            y + u,
            w + 6 * u,
            h + 5 * u,
            19 * u,
            0x00_10_10_10,
        );
        c.rrect(x - u, y - u, w + 2 * u, h + 2 * u, 15 * u, EDGE);
        c.rrect(x, y, w, h, 14 * u, BAR);
        // icon badge + heading
        let danger = self.accent == DANGER;
        let tone = if danger {
            DANGER
        } else if self.accent == WARN {
            WARN
        } else {
            ACCENT_HI
        };
        let (ix, iy) = (x + Self::PAD * u + 14 * u, y + Self::PAD * u + 14 * u);
        c.circle(ix, iy, 14 * u, mix(BAR, tone, 0.22));
        c.circle(ix, iy, 10 * u, tone);
        let glyph = if danger || self.accent == WARN {
            "!"
        } else {
            "i"
        };
        let gw = text_width(glyph, u.max(1) + 1);
        c.text(
            ix - gw / 2,
            iy - 4 * (u.max(1) + 1),
            glyph,
            u.max(1) + 1,
            0x00_20_20_20,
        );
        c.text(
            x + (Self::PAD + 36) * u,
            y + Self::PAD * u + 14 * u - 8 * 2 * u / 2,
            &self.heading,
            2 * u,
            if danger { DANGER } else { FG },
        );
        // divider
        c.rect(
            x + Self::PAD * u,
            y + (Self::PAD + Self::HEAD - 6) * u,
            w - 2 * Self::PAD * u,
            u,
            EDGE,
        );
        // body
        let mut ly = y + (Self::PAD + Self::HEAD + 6) * u;
        for (line, color) in self.lines.iter() {
            if Self::is_mono(line) {
                c.text_mono(x + Self::PAD * u, ly, line.trim_start(), u.max(1), *color);
            } else {
                c.text(x + Self::PAD * u, ly, line, u.max(1), *color);
            }
            ly += Self::line_h(line) * u;
        }
        let (a, r) = self.button_rects(c.w as i32, c.h as i32, u);
        let rects = self.choice_rects(c.w as i32, c.h as i32, u);
        let mut button = |rect: (i32, i32, i32, i32), label: &str, primary: bool, hot: bool| {
            let bg = match (primary, danger, hot) {
                (true, true, _) => {
                    if hot {
                        0x00_f6_61_51
                    } else {
                        0x00_c0_1c_28
                    }
                }
                (true, false, true) => ACCENT_HI,
                (true, false, false) => ACCENT,
                (false, _, true) => 0x00_4a_4a_4a,
                (false, _, false) => 0x00_3a_3a_3a,
            };
            c.rrect(rect.0, rect.1, rect.2, rect.3, 10 * u, bg);
            let tw = text_width(label, u.max(1));
            c.text(
                rect.0 + (rect.2 - tw) / 2,
                rect.1 + (rect.3 - 8 * u.max(1)) / 2,
                label,
                u.max(1),
                0x00_ff_ff_ff,
            );
        };
        if !self.choices.is_empty() {
            for (i, (rect, label)) in rects.into_iter().zip(&self.choices).enumerate() {
                button(rect, label, i == self.primary, hover == ModalHit::Choice(i));
            }
            return;
        }
        if let (Some(rect), Some(label)) = (a, self.accept.as_deref()) {
            button(rect, label, true, hover == ModalHit::Accept);
        }
        button(r, &self.reject, a.is_none(), hover == ModalHit::Reject);
    }
}

/// Answers of the "already exists" question, in button order (see [`collision_modal`]).
pub const COLLISION_CHOICES: [&str; 4] = ["Skip", "Keep newer", "Keep both", "Replace"];

/// "Some items already exist" dialog for a Pull into `dir` (already shortened for display).
/// The caller sets `pick`.
pub fn collision_modal(dir: &str, names: &[String], total: usize) -> Modal {
    const SHOWN: usize = 5;
    let n = names.len();
    let mut lines = vec![
        (
            match (n, total) {
                (1, 1) => "The item you are pulling already exists in".to_string(),
                (1, _) => format!("1 of the {total} items you are pulling already exists in"),
                _ => format!("{n} of the {total} items you are pulling already exist in"),
            },
            FG,
        ),
        (format!("  {dir}"), ACCENT_HI),
        (String::new(), FG),
    ];
    for name in names.iter().take(SHOWN) {
        lines.push((format!("  {name}"), FG));
    }
    if n > SHOWN {
        lines.push((format!("and {} more", n - SHOWN), DIM));
    }
    lines.push((String::new(), FG));
    lines.push((
        "Keep newer replaces only items changed more recently on the remote.".into(),
        DIM,
    ));
    Modal {
        heading: if n == 1 {
            "This item already exists".into()
        } else {
            "These items already exist".into()
        },
        lines,
        accent: ACCENT_HI,
        choices: COLLISION_CHOICES.iter().map(|c| c.to_string()).collect(),
        primary: 2,
        escape: 0,
        ..Default::default()
    }
}

/// Wrap `s` into chunks of at most `n` chars (used for long fingerprints).
pub fn wrap(s: &str, n: usize) -> Vec<String> {
    s.chars()
        .collect::<Vec<_>>()
        .chunks(n.max(1))
        .map(|c| c.iter().collect())
        .collect()
}

/// Word-wrap `s` to about `n` characters per line; keeps explicit line breaks.
pub fn wrap_words(s: &str, n: usize) -> Vec<String> {
    let mut out = Vec::new();
    for para in s.split('\n') {
        if para.trim().is_empty() {
            out.push(String::new());
            continue;
        }
        let mut line = String::new();
        for word in para.split_whitespace() {
            let word: Vec<char> = word.chars().collect();
            for piece in word.chunks(n.max(1)) {
                let piece: String = piece.iter().collect();
                if !line.is_empty() && line.chars().count() + 1 + piece.chars().count() > n {
                    out.push(std::mem::take(&mut line));
                }
                if !line.is_empty() {
                    line.push(' ');
                }
                line.push_str(&piece);
            }
        }
        if !line.is_empty() {
            out.push(line);
        }
    }
    out
}

// ------------------------------------------------------------------ toast

pub struct Toast {
    pub text: String,
    pub until: Instant,
}

impl Toast {
    /// Message card in the top-right corner (the same place as the security card), `top`
    /// pixels down from the window's top edge.
    pub fn draw(&self, c: &mut Canvas, u: i32, top: i32) {
        let uf = u as f32;
        let max_w = (c.w as i32 - 32 * u).min(420 * u);
        let text = fit_px(&self.text, max_w - 52 * u, 13.0 * uf, false);
        let tw = width_px(&text, 13.0 * uf, false);
        let (w, h) = (tw + 52 * u, 44 * u);
        let x = c.w as i32 - w - 16 * u;
        let y = top + 14 * u;
        c.rrect(x - u, y - u, w + 2 * u, h + 2 * u, 12 * u, EDGE);
        c.rrect(x, y, w, h, 11 * u, 0x00_16_1c_27);
        c.ring(
            (x + 20 * u) as f32,
            (y + h / 2) as f32,
            4.0 * uf,
            0.0,
            ACCENT_HI,
        );
        c.text_px(x + 34 * u, y + h / 2, &text, 13.0 * uf, FG, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb_png(buf: &[u32], w: usize, h: usize, path: &str) {
        let mut rgb = Vec::new();
        for p in buf {
            rgb.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
        }
        image::RgbImage::from_raw(w as u32, h as u32, rgb)
            .unwrap()
            .save(path)
            .unwrap();
    }

    fn sample_bar(docked: bool) -> Toolbar {
        let mut t = Toolbar::new("SBL Desktop".into());
        t.docked = docked;
        t.win_h = 820;
        t.quality = "Balanced".into();
        t.security = "TLS · NLA".into();
        t.stats = Some(Stats {
            down_bps: 4.5 * 1024.0 * 1024.0,
            up_bps: 1.2 * 1024.0 * 1024.0,
            fps: 60,
            rtt_ms: Some(17),
        });
        t
    }

    /// Writes preview PNGs when NEXDESK_PREVIEW_DIR is set (manual look at the overlay).
    #[test]
    fn preview_render() {
        let Ok(dir) = std::env::var("NEXDESK_PREVIEW_DIR") else {
            return;
        };
        let (w, h) = (1480usize, 820usize);
        let desktop = 0x00_10_14_1c;

        // 1. docked header, menu open, security card, transfer panel
        let mut buf = vec![desktop; w * h];
        let mut c = Canvas {
            buf: &mut buf,
            w,
            h,
        };
        let mut t = sample_bar(true);
        t.menu_open = true;
        t.history = vec![
            ("Get-Service -Name W3SV…".into(), false),
            ("10.20.4.17".into(), true),
        ];
        t.files_open = true;
        let transfers = nexdesk_clipboard::Transfers::default();
        let a = transfers.start("db_audit_nov2026.csv", false, 44_879_052);
        transfers.finish(a, Ok(()));
        let b = transfers.start("nginx_prod_cert.pem", false, 18_841_000);
        transfers.progress(b, 6_000_000);
        transfers.set_paused(b, true);
        let r = transfers.start("deploy_agent_arm64.msi", true, 117_440_512);
        transfers.progress(r, 70_000_000);
        let list = transfers.snapshot();
        let top = BAR_H;
        crate::chrome::draw_security(
            &mut c,
            &crate::chrome::SecurityCard {
                title: "SBL Desktop",
                host: "172.31.203.37",
                line: "Encrypted · TLS · NLA",
                secure: true,
            },
            w as i32,
            top,
            1,
            false,
        );
        let g = crate::chrome::panel_geom(w as i32, h as i32, top, list.len(), true, 1);
        crate::chrome::draw_panel(
            &mut c,
            &g,
            &list,
            Some("~/Downloads"),
            0,
            crate::chrome::PanelHit::OpenFolder,
            false,
            1,
        );
        t.draw(&mut c, 1, BarHit::Clipboard);
        rgb_png(&buf, w, h, &format!("{dir}/preview-docked.png"));

        // 2. floating full-screen pill, hovering the files button
        let mut buf = vec![desktop; w * h];
        let mut c = Canvas {
            buf: &mut buf,
            w,
            h,
        };
        let mut t = sample_bar(false);
        t.hosts_open = true;
        t.hosts = vec![
            ("MBL Desktop".into(), "10.1.30.7".into()),
            ("SBL Desktop".into(), "172.31.203.37".into()),
            ("Yaman Desktop".into(), "192.168.1.149".into()),
        ];
        t.draw(&mut c, 1, BarHit::Host(1));
        Toast {
            text: "Toolbar moved to the top".into(),
            until: Instant::now(),
        }
        .draw(&mut c, 1, BAR_H);
        rgb_png(&buf, w, h, &format!("{dir}/preview-floating.png"));

        // 3. docked header with the security card, hovering End
        let mut buf = vec![desktop; w * h];
        let mut c = Canvas {
            buf: &mut buf,
            w,
            h,
        };
        crate::chrome::draw_security(
            &mut c,
            &crate::chrome::SecurityCard {
                title: "SBL Desktop",
                host: "172.31.203.37",
                line: "Encrypted · TLS · NLA",
                secure: true,
            },
            w as i32,
            BAR_H,
            1,
            false,
        );
        sample_bar(true).draw(&mut c, 1, BarHit::End);
        rgb_png(&buf, w, h, &format!("{dir}/preview-card.png"));

        // 4. certificate dialog
        let mut buf = vec![desktop; w * h];
        let mut c = Canvas {
            buf: &mut buf,
            w,
            h,
        };
        let m = Modal {
            heading: "Trust this computer?".into(),
            lines: vec![
                ("NexDesk cannot verify who this computer is.".into(), WARN),
                ("Computer:  192.168.1.149:3389".into(), FG),
            ],
            accent: WARN,
            accept: Some("Trust and connect".into()),
            reject: "Cancel".into(),
            reply: None,
            ..Default::default()
        };
        m.draw(&mut c, 1, ModalHit::None);
        rgb_png(&buf, w, h, &format!("{dir}/preview-modal.png"));

        // 5. "already exists" question after a Pull
        let mut buf = vec![desktop; w * h];
        let mut c = Canvas {
            buf: &mut buf,
            w,
            h,
        };
        let m = collision_modal(
            "~/Downloads",
            &[
                "audit_export_nov2026.csv".into(),
                "mlms_patch_v2.4.1.zip".into(),
            ],
            3,
        );
        m.draw(&mut c, 1, ModalHit::Choice(1));
        rgb_png(&buf, w, h, &format!("{dir}/preview-collision.png"));

        // 6. image quality choices open, a long security line, the empty transfer panel
        let mut buf = vec![desktop; w * h];
        let mut c = Canvas {
            buf: &mut buf,
            w,
            h,
        };
        let mut t = sample_bar(true);
        t.menu_open = true;
        t.quality_open = true;
        t.quality = "Balanced · Sharp text".into();
        t.quality_picked = (1, 4);
        crate::chrome::draw_security(
            &mut c,
            &crate::chrome::SecurityCard {
                title: "SBL Desktop",
                host: "172.31.203.37",
                line: "Encrypted · TLS · certificate verified · NLA · zero trust",
                secure: true,
            },
            w as i32,
            BAR_H,
            1,
            false,
        );
        let g = crate::chrome::panel_geom(w as i32, h as i32, BAR_H, 0, false, 1);
        crate::chrome::draw_panel(
            &mut c,
            &g,
            &[],
            None,
            0,
            crate::chrome::PanelHit::Send,
            false,
            1,
        );
        t.draw(&mut c, 1, BarHit::QualityPick(0));
        rgb_png(&buf, w, h, &format!("{dir}/preview-quality.png"));

        // 6b. the security card with a long line: wide window, then a narrow one
        for (name, cw) in [("wide", w), ("narrow", 360usize)] {
            let mut buf = vec![desktop; cw * 200];
            let mut c = Canvas {
                buf: &mut buf,
                w: cw,
                h: 200,
            };
            crate::chrome::draw_security(
                &mut c,
                &crate::chrome::SecurityCard {
                    title: "SBL Desktop",
                    host: "172.31.203.37",
                    line: "Encrypted · TLS · certificate verified · NLA · zero trust",
                    secure: true,
                },
                cw as i32,
                0,
                1,
                false,
            );
            rgb_png(&buf, cw, 200, &format!("{dir}/preview-card-{name}.png"));
        }

        // 7. files dragged over the window
        let mut buf = vec![desktop; w * h];
        for (i, px) in buf.iter_mut().enumerate() {
            if (i % w) < w / 2 {
                *px = 0x00_2b_6c_b0;
            }
        }
        let mut c = Canvas {
            buf: &mut buf,
            w,
            h,
        };
        let t = sample_bar(true);
        let g = crate::chrome::panel_geom(w as i32, h as i32, BAR_H, 0, false, 1);
        crate::chrome::draw_panel(&mut c, &g, &[], None, 0, crate::chrome::PanelHit::None, true, 1);
        crate::chrome::draw_drop_overlay(&mut c, BAR_H, "SBL Desktop", 1);
        t.draw(&mut c, 1, BarHit::None);
        rgb_png(&buf, w, h, &format!("{dir}/preview-drop.png"));
    }

    #[test]
    fn tab_hits() {
        let mut t = sample_bar(true);
        t.tabs.push(TabInfo {
            title: "b".into(),
            active: false,
            state: TabState::Live,
            secure: false,
        });
        let (tabs, plus) = t.tab_layout(1920, 1);
        assert_eq!(tabs.len(), 2);
        assert_eq!(
            t.hit(1920, 1, (tabs[1].0 + 10) as f64, 20.0),
            BarHit::Tab(1)
        );
        assert_eq!(
            t.hit(1920, 1, (tabs[0].0 + tabs[0].1 - 8) as f64, 20.0),
            BarHit::TabClose(0)
        );
        assert_eq!(t.hit(1920, 1, (plus + 8) as f64, 20.0), BarHit::NewTab);
        assert_eq!(t.hit(1920, 1, (plus + 8) as f64, 2.0), BarHit::Bar);
    }

    #[test]
    fn the_menu_offers_only_possible_tab_moves() {
        let mut t = sample_bar(true);
        t.tabs.truncate(1);
        let has = |t: &Toolbar, want: BarHit| {
            t.menu_rows()
                .iter()
                .any(|r| matches!(r, MenuRow::Item { hit, .. } if *hit == want))
        };
        // the only tab of the only window has nowhere to go
        assert!(!has(&t, BarHit::PopOut) && !has(&t, BarHit::MoveTo(0)));
        t.windows = vec!["Office PC".into()];
        assert!(!has(&t, BarHit::PopOut) && has(&t, BarHit::MoveTo(0)));
        t.tabs.push(t.tabs[0].clone());
        assert!(has(&t, BarHit::PopOut) && !has(&t, BarHit::MoveTo(1)));
    }

    #[test]
    fn toolbar_hit_testing() {
        let mut t = sample_bar(true);
        let find = |t: &Toolbar, hit: BarHit| {
            t.buttons(1920, 1)
                .into_iter()
                .find(|b| b.0 == hit)
                .map(|b| b.1)
                .unwrap()
        };
        for hit in [
            BarHit::Close,
            BarHit::Minimize,
            BarHit::Restore,
            BarHit::Cad,
            BarHit::Shot,
            BarHit::Files,
            BarHit::Fullscreen,
            BarHit::Pause,
            BarHit::Menu,
            BarHit::End,
        ] {
            assert_eq!(t.hit(1920, 1, f64::from(find(&t, hit)), 20.0), hit);
        }
        // tools are right-aligned, End is the last one, nothing is off the window
        let end = find(&t, BarHit::End);
        assert!(end > find(&t, BarHit::Menu) && end < 1920);
        // the stats chip sits between the tabs and the tools, and is a drag handle
        let (sx, sw) = t.stats_rect(1920, 1).expect("room for stats");
        assert!(sx + sw < find(&t, BarHit::Cad));
        assert_eq!(t.hit(1920, 1, f64::from(sx + sw / 2), 20.0), BarHit::Bar);
        // the floating bar has no End button
        t.docked = false;
        assert!(t.buttons(1920, 1).iter().all(|b| b.0 != BarHit::End));
        // menu rows hit while open, and a click elsewhere is outside it
        t.docked = true;
        t.menu_open = true;
        let ((mx, _, mw, _), rows) = t.menu_layout(1920, 1);
        for (row, ry, rh) in rows {
            if let MenuRow::Item { hit, .. } = row {
                assert_eq!(
                    t.hit(1920, 1, f64::from(mx + mw / 2), f64::from(ry + rh / 2)),
                    hit
                );
            }
        }
        assert_eq!(t.hit(1920, 1, 5.0, 500.0), BarHit::None);
        // hover text follows state
        assert_eq!(t.tip(BarHit::Pause), Some("Pause"));
        t.paused = true;
        assert_eq!(t.tip(BarHit::Pause), Some("Resume"));
        assert_eq!(t.tip(BarHit::Bar), None);
        assert_eq!(rate(1.5 * 1024.0 * 1024.0), "1.5 MB/s");
        assert_eq!(rate(2048.0), "2 KB/s");
    }

    #[test]
    fn toolbar_drags_and_snaps_to_corners() {
        let mut t = Toolbar::new("h".into());
        t.win_h = 1080;
        let gap = FLOAT_GAP;
        let (x, y, w, h) = t.rect(1920, 1);
        assert_eq!((y, x), (gap, (1920 - w) / 2)); // default: top centre
                                                   // a tiny movement is still a click
        t.begin_drag(1920, 1, f64::from(x + w / 2), f64::from(y + 5));
        assert!(!t.drag_to(1920, 1, f64::from(x + w / 2 + 2), f64::from(y + 6)));
        assert!(!t.end_drag(1920, 1));
        // drag to the bottom-right
        t.begin_drag(1920, 1, f64::from(x + w / 2), f64::from(y + 5));
        assert!(t.drag_to(1920, 1, 1900.0, 1070.0));
        assert!(t.is_dragging());
        let (dx, dy, _, _) = t.rect(1920, 1);
        assert!(dx + w <= 1920 && dy + h <= 1080, "stays inside the window");
        assert!(t.end_drag(1920, 1));
        assert_eq!((t.edge, t.align), (BarEdge::Bottom, BarAlign::Right));
        let (sx, sy, _, _) = t.rect(1920, 1);
        assert_eq!((sx, sy), (1920 - w - CORNER_GAP, 1080 - h - gap));
        assert!(t.at_reveal_edge(1079.0, 1) && !t.at_reveal_edge(0.0, 1));
        // and to the top-left; buttons follow the bar
        t.begin_drag(1920, 1, f64::from(sx + w / 2), f64::from(sy + 5));
        assert!(t.drag_to(1920, 1, 10.0, 10.0));
        assert!(t.end_drag(1920, 1));
        assert_eq!(t.place_name(), "top-left");
        let (lx, ly, _, _) = t.rect(1920, 1);
        assert_eq!((lx, ly), (CORNER_GAP, gap));
        assert_eq!(
            t.hit(1920, 1, f64::from(lx + 20), f64::from(ly + 20)),
            BarHit::Close
        );
        let mut t2 = Toolbar::new("h".into());
        assert!(t2.set_place_name("bottom") && t2.place_name() == "bottom");
        assert!(!t2.set_place_name("middle"));
    }

    #[test]
    fn toolbar_autohide_and_pin() {
        let mut t = Toolbar::new("h".into());
        assert!(!t.visible());
        t.touch();
        assert!(t.visible());
        t.hide_now();
        assert!(!t.visible());
        t.pinned = true;
        assert!(t.visible());
    }

    #[test]
    fn drawing_stays_inside_the_buffer() {
        let mut buf = vec![0u32; 200 * 100];
        let mut c = Canvas {
            buf: &mut buf,
            w: 200,
            h: 100,
        };
        // far outside / partially outside must not panic
        c.rect(-50, -50, 400, 400, 1);
        c.text(180, 90, "overflow text", 3, 2);
        c.stroke(-10.0, -10.0, 300.0, 300.0, 3.0, 3);
        c.ring(190.0, 95.0, 30.0, 2.0, 4);
        c.text_px(150, 95, "clipped", 40.0, 5, true);
        let t = Toolbar::new(
            "a very long host name that cannot possibly fit in this tiny window".into(),
        );
        t.draw(&mut c, 2, BarHit::Close);
        let mut t2 = Toolbar::new("x".into());
        t2.paused = true;
        t2.actual = true;
        t2.stats = Some(Stats::default());
        for hit in [
            BarHit::Cad,
            BarHit::Shot,
            BarHit::Files,
            BarHit::Menu,
            BarHit::End,
            BarHit::Send,
        ] {
            t2.menu_open = !t2.menu_open;
            t2.draw(&mut c, 2, hit);
            t2.docked = !t2.docked;
        }
        let m = Modal {
            heading: "Heading".into(),
            lines: vec![("line".into(), FG)],
            accent: WARN,
            accept: Some("Yes".into()),
            reject: "No".into(),
            reply: None,
            ..Default::default()
        };
        m.draw(&mut c, 3, ModalHit::None);
    }

    #[test]
    fn collision_choices_hit() {
        let m = collision_modal("~/Downloads", &["a.txt".into()], 1);
        let rects = m.choice_rects(1000, 700, 1);
        assert_eq!(rects.len(), COLLISION_CHOICES.len());
        for (i, r) in rects.iter().enumerate() {
            assert_eq!(
                m.hit(1000, 700, 1, (r.0 + 5) as f64, (r.1 + 5) as f64),
                ModalHit::Choice(i)
            );
        }
        let (x, _, w, _) = m.geometry(1000, 700, 1);
        assert!(rects[0].0 >= x && rects[3].0 + rects[3].2 <= x + w);
    }

    #[test]
    fn modal_buttons_hit() {
        let m = Modal {
            heading: "x".into(),
            lines: vec![("a".into(), FG); 3],
            accent: WARN,
            accept: Some("Trust".into()),
            reject: "Cancel".into(),
            reply: None,
            ..Default::default()
        };
        let (a, r) = m.button_rects(1000, 700, 1);
        let a = a.unwrap();
        assert_eq!(
            m.hit(1000, 700, 1, (a.0 + 5) as f64, (a.1 + 5) as f64),
            ModalHit::Accept
        );
        assert_eq!(
            m.hit(1000, 700, 1, (r.0 + 5) as f64, (r.1 + 5) as f64),
            ModalHit::Reject
        );
        assert_eq!(m.hit(1000, 700, 1, 1.0, 1.0), ModalHit::None);
    }

    #[test]
    fn wrap_chunks() {
        assert_eq!(wrap("abcdefg", 3), vec!["abc", "def", "g"]);
    }
}

#[cfg(test)]
mod preview {
    use super::*;

    /// Writes /tmp-style PNGs for eyeballing the overlays: NEXDESK_PREVIEW_DIR=dir cargo test preview
    #[test]
    fn render_previews() {
        let Some(dir) = std::env::var_os("NEXDESK_PREVIEW_DIR") else {
            return;
        };
        let (w, h) = (1100usize, 620usize);
        let save = |name: &str, buf: &[u32]| {
            let mut raw = Vec::new();
            for p in buf {
                raw.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
            }
            let img = image_stub::save(
                &std::path::Path::new(&dir).join(name),
                w as u32,
                h as u32,
                &raw,
            );
            let _ = img;
        };
        // fake "remote desktop"
        let mut buf = vec![0x00_30_60_a0u32; w * h];
        {
            let mut c = Canvas {
                buf: &mut buf,
                w,
                h,
            };
            c.rect(40, 80, 500, 300, 0x00_ee_ee_ee);
            c.text(60, 100, "Remote Windows desktop", 3, 0x00_22_22_22);
            let mut t = Toolbar::new("win-server.corp.example:3389".into());
            t.pinned = true;
            t.draw(&mut c, 1, BarHit::Close);
            Toast {
                text: "2 file(s) ready: press Ctrl+V on the remote desktop".into(),
                until: Instant::now(),
            }
            .draw(&mut c, 1, BAR_H);
        }
        save("bar.ppm", &buf);
        let mut buf = vec![0x00_30_60_a0u32; w * h];
        {
            let mut c = Canvas {
                buf: &mut buf,
                w,
                h,
            };
            let mut t = Toolbar::new("nexdesk - 172.31.203.37".into());
            t.docked = true;
            t.draw(&mut c, 1, BarHit::Close);
        }
        save("docked.ppm", &buf);
        let mut buf = vec![BG; w * h];
        {
            let mut c = Canvas {
                buf: &mut buf,
                w,
                h,
            };
            let m = Modal {
                heading: "Unknown server certificate".into(),
                lines: vec![
                    (
                        "The identity of the remote computer could not be verified.".into(),
                        WARN,
                    ),
                    (
                        "Connect only if you recognise the fingerprint below.".into(),
                        DIM,
                    ),
                    (String::new(), FG),
                    ("Computer : win-server.corp.example:3389".into(), FG),
                    ("Subject  : CN=WIN-SERVER".into(), FG),
                    ("Fingerprint:".into(), FG),
                    (
                        "  sha256:0aff3b1c9d2e4f5a6b7c8d9e0f1a2b3c4d5e".into(),
                        ACCENT,
                    ),
                    ("  6f7a8b9c0d1e2f3a4b5c6d7e8f9a0b1c2d3e4f".into(), ACCENT),
                ],
                accent: WARN,
                accept: Some("Trust and connect".into()),
                reject: "Cancel".into(),
                reply: None,
                ..Default::default()
            };
            m.draw(&mut c, 1, ModalHit::Accept);
        }
        save("modal.ppm", &buf);
    }

    mod image_stub {
        pub fn save(path: &std::path::Path, w: u32, h: u32, rgb: &[u8]) {
            let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
            out.extend_from_slice(rgb);
            std::fs::write(path, out).unwrap();
        }
    }
}
