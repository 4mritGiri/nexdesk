//! Overlay cards of the session window: the connection security card (top right) and the
//! file transfer panel (bottom right). Geometry and hit testing are plain functions so they
//! are unit tested; `draw_*` paint them.
use nexdesk_clipboard::{Transfer, TransferState};

use crate::icons::{self, Icon};
use crate::ui::{
    fit_px, mix, width_px, Canvas, ACCENT_HI, BAR, BAR_HOVER, DANGER, DIM, EDGE, FG, OK, RAISED,
};

const PANEL_BG: u32 = 0x00_16_1c_27;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn contains(&self, px: f64, py: f64) -> bool {
        let (x, y) = (px as i32, py as i32);
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

// ------------------------------------------------------------------ security card

/// What the card says about the visible session.
pub struct SecurityCard<'a> {
    pub title: &'a str,
    pub host: &'a str,
    pub line: &'a str,
    pub secure: bool,
}

/// Where the security card and its parts go. The card is as wide as its text needs (up to a
/// limit) and wraps at the " · " separators instead of cutting the text off.
pub struct SecurityLayout {
    pub card: Rect,
    pub close: Rect,
    title: Vec<String>,
    line: Vec<String>,
}

const SEC_TITLE_PX: f32 = 13.0;
const SEC_LINE_PX: f32 = 11.0;
/// Icon tile and gaps left of the text, close button right of it.
const SEC_CHROME: i32 = 12 + 34 + 12 + 6 + 32;

/// Break `s` at " · " into lines no wider than `room` (an overlong piece is shortened).
fn wrap_dots(s: &str, room: i32, px: f32, mono: bool) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for part in s.split(" · ") {
        match lines.last_mut() {
            Some(l) if width_px(&format!("{l} · {part}"), px, mono) <= room => {
                l.push_str(" · ");
                l.push_str(part);
            }
            _ => lines.push(fit_px(part, room, px, mono)),
        }
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines.truncate(3);
    lines
}

/// Card layout. `top` is where the remote picture starts.
pub fn security_layout(card: &SecurityCard, win_w: i32, top: i32, u: i32) -> SecurityLayout {
    let uf = u as f32;
    let title = format!("{} · {}", card.title, card.host);
    let need =
        width_px(&title, SEC_TITLE_PX * uf, false).max(width_px(card.line, SEC_LINE_PX * uf, true))
            + SEC_CHROME * u;
    let max_w = (win_w - 32 * u).min(480 * u).max(220 * u);
    let w = need.clamp((300 * u).min(max_w), max_w);
    let room = w - SEC_CHROME * u;
    let title = wrap_dots(&title, room, SEC_TITLE_PX * uf, false);
    let line = wrap_dots(card.line, room, SEC_LINE_PX * uf, true);
    let h = (58 + 17 * (title.len() as i32 - 1) + 15 * (line.len() as i32 - 1)) * u;
    let card = Rect {
        x: win_w - w - 16 * u,
        y: top + 14 * u,
        w,
        h,
    };
    let close = Rect {
        x: card.x + w - 32 * u,
        y: card.y + 17 * u,
        w: 24 * u,
        h: 24 * u,
    };
    SecurityLayout {
        card,
        close,
        title,
        line,
    }
}

pub fn draw_security(
    c: &mut Canvas,
    card: &SecurityCard,
    win_w: i32,
    top: i32,
    u: i32,
    close_hot: bool,
) {
    let uf = u as f32;
    let lay = security_layout(card, win_w, top, u);
    let (r, close) = (lay.card, lay.close);
    let tint = if card.secure { OK } else { crate::ui::WARN };
    c.rrect(r.x - u, r.y - u, r.w + 2 * u, r.h + 2 * u, 13 * u, EDGE);
    c.rrect(r.x, r.y, r.w, r.h, 12 * u, PANEL_BG);
    // icon tile (top-aligned, so a wrapped card keeps it next to the title)
    let (tx, ty, ts) = (r.x + 12 * u, r.y + 12 * u, 34 * u);
    c.rrect(tx, ty, ts, ts, 9 * u, mix(PANEL_BG, tint, 0.35));
    c.rrect(
        tx + u,
        ty + u,
        ts - 2 * u,
        ts - 2 * u,
        8 * u,
        mix(PANEL_BG, tint, 0.14),
    );
    icons::draw(
        c,
        Icon::ShieldCheck,
        tx + ts / 2,
        ty + ts / 2,
        17.0 * uf,
        tint,
    );
    let text_x = tx + ts + 12 * u;
    let mut y = r.y + 21 * u;
    for (i, t) in lay.title.iter().enumerate() {
        if i > 0 {
            y += 17 * u;
        }
        c.text_px(text_x, y, t, SEC_TITLE_PX * uf, FG, false);
    }
    y += 18 * u;
    for (i, t) in lay.line.iter().enumerate() {
        if i > 0 {
            y += 15 * u;
        }
        c.text_px(text_x, y, t, SEC_LINE_PX * uf, tint, true);
    }
    if close_hot {
        c.circle(
            close.x + close.w / 2,
            close.y + close.h / 2,
            11 * u,
            BAR_HOVER,
        );
    }
    icons::draw(
        c,
        Icon::Close,
        close.x + close.w / 2,
        close.y + close.h / 2,
        13.0 * uf,
        if close_hot { FG } else { DIM },
    );
}

// ------------------------------------------------------------------ file transfer panel

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelHit {
    None,
    Body,
    Send,
    Pull,
    Clear,
    Close,
    /// "Open folder" in the footer: the folder the last Pull saved into.
    OpenFolder,
}

pub struct PanelGeom {
    pub panel: Rect,
    pub send: Rect,
    pub pull: Rect,
    pub clear: Rect,
    pub close: Rect,
    /// Scrollable list area.
    pub list: Rect,
    /// Footer strip and its "Open folder" button, after a Pull saved somewhere.
    pub foot: Option<(Rect, Rect)>,
}

const FOOT_H: i32 = 38;
const OPEN_LABEL: &str = "Open folder";

const HEAD_H: i32 = 50;
const CHIP_PX: f32 = 11.5;
const SEND_LABEL: &str = "Send";
const PULL_LABEL: &str = "Pull";
/// Height of the empty list (the drop area).
const EMPTY_H: i32 = 150;
const ROW_H: i32 = 76;
const ROW_GAP: i32 = 8;

/// Height of the whole list content (for scrolling).
pub fn content_h(n: usize, u: i32) -> i32 {
    if n == 0 {
        EMPTY_H * u
    } else {
        n as i32 * (ROW_H + ROW_GAP) * u + 4 * u
    }
}

/// `footer`: show the "Open folder" strip at the bottom.
pub fn panel_geom(win_w: i32, win_h: i32, top: i32, n: usize, footer: bool, u: i32) -> PanelGeom {
    let w = (360 * u).min(win_w - 32 * u);
    let foot_h = if footer { FOOT_H * u } else { 0 };
    let max_h = (win_h - top - 40 * u).clamp(140 * u, 420 * u);
    let h = (HEAD_H * u + content_h(n, u) + 12 * u + foot_h).min(max_h);
    let panel = Rect {
        x: win_w - w - 16 * u,
        y: win_h - h - 16 * u,
        w,
        h,
    };
    let hy = panel.y + HEAD_H * u / 2;
    let close = Rect {
        x: panel.x + w - 32 * u,
        y: hy - 12 * u,
        w: 24 * u,
        h: 24 * u,
    };
    let chip = |right: i32, label: &str| {
        let cw = width_px(label, CHIP_PX * u as f32, false) + 36 * u;
        Rect {
            x: right - cw,
            y: hy - 13 * u,
            w: cw,
            h: 26 * u,
        }
    };
    let pull = chip(close.x - 6 * u, PULL_LABEL);
    let send = chip(pull.x - 6 * u, SEND_LABEL);
    // nothing to clear in an empty list: no button
    let clear = if n == 0 {
        Rect {
            x: send.x,
            y: send.y,
            w: 0,
            h: 0,
        }
    } else {
        let cw = 26 * u;
        Rect {
            x: send.x - 6 * u - cw,
            y: hy - 13 * u,
            w: cw,
            h: 26 * u,
        }
    };
    let list = Rect {
        x: panel.x + 10 * u,
        y: panel.y + HEAD_H * u + 6 * u,
        w: w - 20 * u,
        h: h - HEAD_H * u - 12 * u - foot_h,
    };
    let foot = footer.then(|| {
        let strip = Rect {
            x: panel.x,
            y: panel.y + h - foot_h,
            w,
            h: foot_h,
        };
        let bw = width_px(OPEN_LABEL, 11.0 * u as f32, true) + 34 * u;
        let open = Rect {
            x: panel.x + w - bw - 12 * u,
            y: strip.y + foot_h / 2 - 12 * u,
            w: bw,
            h: 24 * u,
        };
        (strip, open)
    });
    PanelGeom {
        panel,
        send,
        pull,
        clear,
        close,
        list,
        foot,
    }
}

pub fn panel_hit(g: &PanelGeom, px: f64, py: f64) -> PanelHit {
    if !g.panel.contains(px, py) {
        return PanelHit::None;
    }
    if let Some((_, open)) = g.foot {
        if open.contains(px, py) {
            return PanelHit::OpenFolder;
        }
    }
    for (r, h) in [
        (g.close, PanelHit::Close),
        (g.pull, PanelHit::Pull),
        (g.send, PanelHit::Send),
        (g.clear, PanelHit::Clear),
    ] {
        if r.contains(px, py) {
            return h;
        }
    }
    PanelHit::Body
}

/// "112.0 MB", "18.4 KB".
pub fn size(bytes: u64) -> String {
    let b = bytes as f64;
    if b >= 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} GB", b / (1024.0 * 1024.0 * 1024.0))
    } else if b >= 1024.0 * 1024.0 {
        format!("{:.1} MB", b / (1024.0 * 1024.0))
    } else if b >= 1024.0 {
        format!("{:.1} KB", b / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

/// `saved`: the folder the last Pull saved into, shown in the footer.
#[allow(clippy::too_many_arguments)]
pub fn draw_panel(
    c: &mut Canvas,
    g: &PanelGeom,
    list: &[Transfer],
    saved: Option<&str>,
    scroll: i32,
    hover: PanelHit,
    drop_hover: bool,
    u: i32,
) {
    let uf = u as f32;
    let p = g.panel;
    c.rrect(p.x - u, p.y - u, p.w + 2 * u, p.h + 2 * u, 15 * u, EDGE);
    c.rrect(p.x, p.y, p.w, p.h, 14 * u, PANEL_BG);
    // header
    let hy = p.y + HEAD_H * u / 2;
    icons::draw(c, Icon::Files, p.x + 22 * u, hy, 15.0 * uf, ACCENT_HI);
    let tw = c.text_px(p.x + 36 * u, hy, "File Transfers", 13.0 * uf, FG, false);
    let count = list.len().to_string();
    let cw = width_px(&count, 11.0 * uf, false) + 12 * u;
    let cx = p.x + 36 * u + tw + 8 * u;
    c.rrect(
        cx,
        hy - 9 * u,
        cw,
        18 * u,
        5 * u,
        mix(PANEL_BG, ACCENT_HI, 0.25),
    );
    c.text_px(cx + 6 * u, hy, &count, 11.0 * uf, ACCENT_HI, false);
    for (r, label, icon, tint, h) in [
        (g.send, SEND_LABEL, Icon::Upload, ACCENT_HI, PanelHit::Send),
        (g.pull, PULL_LABEL, Icon::Download, OK, PanelHit::Pull),
    ] {
        let hot = hover == h;
        c.rrect(r.x, r.y, r.w, r.h, 7 * u, mix(PANEL_BG, tint, if hot { 0.45 } else { 0.28 }));
        c.rrect(
            r.x + u,
            r.y + u,
            r.w - 2 * u,
            r.h - 2 * u,
            6 * u,
            mix(PANEL_BG, tint, if hot { 0.22 } else { 0.1 }),
        );
        icons::draw(c, icon, r.x + 15 * u, r.y + r.h / 2, 13.0 * uf, tint);
        c.text_px(
            r.x + 27 * u,
            r.y + r.h / 2,
            label,
            CHIP_PX * uf,
            if hot { FG } else { mix(DIM, FG, 0.5) },
            false,
        );
    }
    if g.clear.w > 0 {
        let hot = hover == PanelHit::Clear;
        let r = g.clear;
        c.rrect(
            r.x,
            r.y,
            r.w,
            r.h,
            7 * u,
            if hot { BAR_HOVER } else { RAISED },
        );
        icons::draw(
            c,
            Icon::Trash,
            r.x + r.w / 2,
            r.y + r.h / 2,
            13.0 * uf,
            if hot { DANGER } else { DIM },
        );
    }
    let close_hot = hover == PanelHit::Close;
    if close_hot {
        c.circle(g.close.x + 12 * u, g.close.y + 12 * u, 11 * u, BAR_HOVER);
    }
    icons::draw(
        c,
        Icon::Close,
        g.close.x + 12 * u,
        g.close.y + 12 * u,
        13.0 * uf,
        if close_hot { FG } else { DIM },
    );
    c.rect(p.x + u, p.y + HEAD_H * u, p.w - 2 * u, u.max(1), EDGE);
    if let (Some((strip, open)), Some(dir)) = (g.foot, saved) {
        c.rect(p.x + u, strip.y, p.w - 2 * u, u.max(1), EDGE);
        let my = strip.y + strip.h / 2;
        icons::draw(c, Icon::Download, p.x + 22 * u, my, 13.0 * uf, OK);
        let room = open.x - 10 * u - (p.x + 36 * u);
        let label = fit_px(&format!("Saved to {dir}"), room, 11.0 * uf, false);
        c.text_px(p.x + 36 * u, my, &label, 11.0 * uf, DIM, false);
        let hot = hover == PanelHit::OpenFolder;
        c.rrect(
            open.x,
            open.y,
            open.w,
            open.h,
            6 * u,
            if hot { BAR_HOVER } else { RAISED },
        );
        icons::draw(c, Icon::Files, open.x + 14 * u, my, 12.0 * uf, ACCENT_HI);
        c.text_px(
            open.x + 26 * u,
            my,
            OPEN_LABEL,
            11.0 * uf,
            if hot { FG } else { DIM },
            true,
        );
    }

    // list (clipped to its area by drawing into a sub-canvas)
    let l = g.list;
    if l.w <= 0 || l.h <= 0 {
        return;
    }
    let mut sub = vec![PANEL_BG; (l.w * l.h) as usize];
    {
        let mut sc = Canvas {
            buf: &mut sub,
            w: l.w as usize,
            h: l.h as usize,
        };
        if list.is_empty() {
            draw_drop_zone(&mut sc, l.w, l.h.min(EMPTY_H * u), drop_hover, u);
        }
        for (i, t) in list.iter().enumerate() {
            let ry = i as i32 * (ROW_H + ROW_GAP) * u - scroll;
            if ry + ROW_H * u < 0 || ry > l.h {
                continue;
            }
            draw_row(&mut sc, t, 0, ry, l.w, u);
        }
    }
    for row in 0..l.h {
        let yy = l.y + row;
        if yy < 0 || yy >= c.h as i32 {
            continue;
        }
        for col in 0..l.w {
            let xx = l.x + col;
            if xx < 0 || xx >= c.w as i32 {
                continue;
            }
            c.buf[yy as usize * c.w + xx as usize] = sub[(row * l.w + col) as usize];
        }
    }
    // scrollbar
    let total = content_h(list.len(), u);
    if total > l.h {
        let th = (l.h * l.h / total).max(24 * u);
        let ty = l.y + (scroll * (l.h - th)) / (total - l.h).max(1);
        c.rrect(p.x + p.w - 6 * u, ty, 3 * u, th, 2 * u, EDGE);
    }
}

/// Dashed rounded outline (the drop area).
#[allow(clippy::too_many_arguments)]
fn dashed_rrect(c: &mut Canvas, x: i32, y: i32, w: i32, h: i32, r: i32, color: u32, u: i32) {
    let (dash, gap, t) = (7 * u, 5 * u, u.max(1));
    let mut i = x + r;
    while i < x + w - r {
        let len = dash.min(x + w - r - i);
        c.rect(i, y, len, t, color);
        c.rect(i, y + h - t, len, t, color);
        i += dash + gap;
    }
    let mut j = y + r;
    while j < y + h - r {
        let len = dash.min(y + h - r - j);
        c.rect(x, j, t, len, color);
        c.rect(x + w - t, j, t, len, color);
        j += dash + gap;
    }
    let (rf, tf) = (r as f32 - t as f32 / 2.0, t as f32);
    for (cx, cy, a0) in [
        (x + w - r, y + r, -90.0f32),
        (x + w - r, y + h - r, 0.0),
        (x + r, y + h - r, 90.0),
        (x + r, y + r, 180.0),
    ] {
        let pts: Vec<(f32, f32)> = (0..=6)
            .map(|k| {
                let a = (a0 + 15.0 * k as f32).to_radians();
                (cx as f32 + rf * a.cos(), cy as f32 + rf * a.sin())
            })
            .collect();
        c.polyline(&pts, tf, color);
    }
}

/// Empty transfer list: where to drop files, and what Send / Pull do.
fn draw_drop_zone(c: &mut Canvas, w: i32, h: i32, hot: bool, u: i32) {
    let uf = u as f32;
    let (x, y, zw, zh) = (2 * u, 4 * u, w - 4 * u, h - 8 * u);
    if hot {
        c.rrect(x, y, zw, zh, 12 * u, mix(PANEL_BG, ACCENT_HI, 0.12));
    }
    dashed_rrect(
        c,
        x,
        y,
        zw,
        zh,
        12 * u,
        if hot { ACCENT_HI } else { mix(PANEL_BG, DIM, 0.45) },
        u,
    );
    let cx = x + zw / 2;
    let iy = y + 38 * u;
    c.circle(cx, iy, 21 * u, mix(PANEL_BG, ACCENT_HI, if hot { 0.35 } else { 0.18 }));
    icons::draw(c, Icon::Upload, cx, iy, 20.0 * uf, ACCENT_HI);
    let title = if hot {
        "Release to send the files"
    } else {
        "Drop files here to send them"
    };
    let tw = width_px(title, 13.0 * uf, false);
    c.text_px(cx - tw / 2, iy + 38 * u, title, 13.0 * uf, FG, false);
    let hint = fit_px(
        "or use Send. Pull saves files copied on the remote.",
        zw - 24 * u,
        11.0 * uf,
        false,
    );
    let hw = width_px(&hint, 11.0 * uf, false);
    c.text_px(cx - hw / 2, iy + 58 * u, &hint, 11.0 * uf, DIM, false);
}

/// Files dragged over the session: a frame around the picture and where they will go.
pub fn draw_drop_overlay(c: &mut Canvas, top: i32, target: &str, u: i32) {
    let uf = u as f32;
    let (w, h) = (c.w as i32, c.h as i32);
    // darken the picture
    for row in top.max(0)..h {
        let base = row as usize * c.w;
        for px in &mut c.buf[base..base + c.w] {
            *px = mix(*px, 0x00_08_0b_12, 0.55);
        }
    }
    let m = 14 * u;
    dashed_rrect(c, m, top + m, w - 2 * m, h - top - 2 * m, 16 * u, ACCENT_HI, u * 2);
    let (cw, ch) = ((380 * u).min(w - 4 * m), 128 * u);
    let (cx, cy) = (w / 2 - cw / 2, top + (h - top) / 2 - ch / 2);
    c.rrect(cx - u, cy - u, cw + 2 * u, ch + 2 * u, 15 * u, EDGE);
    c.rrect(cx, cy, cw, ch, 14 * u, PANEL_BG);
    let mid = cx + cw / 2;
    c.circle(mid, cy + 36 * u, 22 * u, mix(PANEL_BG, ACCENT_HI, 0.3));
    icons::draw(c, Icon::Upload, mid, cy + 36 * u, 22.0 * uf, ACCENT_HI);
    let title = fit_px(&format!("Drop to send to {target}"), cw - 24 * u, 14.0 * uf, false);
    let tw = width_px(&title, 14.0 * uf, false);
    c.text_px(mid - tw / 2, cy + 78 * u, &title, 14.0 * uf, FG, false);
    let hint = "The files go to the remote clipboard; paste them there with Ctrl+V";
    let hint = fit_px(hint, cw - 24 * u, 11.0 * uf, false);
    let hw = width_px(&hint, 11.0 * uf, false);
    c.text_px(mid - hw / 2, cy + 100 * u, &hint, 11.0 * uf, DIM, false);
}

/// "Cancel" link of a running row: (x, y, w, h) relative to the row.
fn cancel_in_row(w: i32, u: i32) -> (i32, i32, i32, i32) {
    (w - 12 * u - 34 * u - 8 * u - 46 * u, 50 * u, 46 * u, 20 * u)
}

/// "Pause"/"Resume" link of a running download, left of "Cancel".
fn pause_in_row(w: i32, u: i32) -> (i32, i32, i32, i32) {
    let (cx, cy, _, ch) = cancel_in_row(w, u);
    (cx - 6 * u - 54 * u, cy, 54 * u, ch)
}

/// A button inside a transfer row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowAction {
    Cancel,
    /// Pause or resume (toggles).
    Pause,
    /// Download this queued file next.
    Next,
}

/// The row button at (px, py): (transfer id, action).
pub fn panel_row_action_at(
    g: &PanelGeom,
    list: &[Transfer],
    scroll: i32,
    px: f64,
    py: f64,
    u: i32,
) -> Option<(u64, RowAction)> {
    let l = g.list;
    if !l.contains(px, py) {
        return None;
    }
    list.iter().enumerate().find_map(|(i, t)| {
        let queued = t.state == TransferState::Queued;
        if t.state != TransferState::Running && !queued {
            return None;
        }
        let ry = l.y + i as i32 * (ROW_H + ROW_GAP) * u - scroll;
        let hit = |(x, y, w, h): (i32, i32, i32, i32)| {
            Rect {
                x: l.x + x,
                y: ry + y,
                w,
                h,
            }
            .contains(px, py)
        };
        if hit(cancel_in_row(l.w, u)) {
            Some((t.id, RowAction::Cancel))
        } else if !t.upload && hit(pause_in_row(l.w, u)) {
            Some((
                t.id,
                if queued {
                    RowAction::Next
                } else {
                    RowAction::Pause
                },
            ))
        } else {
            None
        }
    })
}

fn draw_row(c: &mut Canvas, t: &Transfer, x: i32, y: i32, w: i32, u: i32) {
    let uf = u as f32;
    let h = ROW_H * u;
    c.rrect(x, y, w, h, 10 * u, EDGE);
    c.rrect(x + u, y + u, w - 2 * u, h - 2 * u, 9 * u, RAISED);
    let (badge, bcol) = if t.upload {
        ("Local → Host", ACCENT_HI)
    } else {
        ("Host → Local", OK)
    };
    let bw = width_px(badge, 10.5 * uf, true) + 14 * u;
    let (bx, by) = (x + w - bw - 10 * u, y + 10 * u);
    c.rrect(bx, by, bw, 20 * u, 5 * u, mix(RAISED, bcol, 0.45));
    c.rrect(
        bx + u,
        by + u,
        bw - 2 * u,
        18 * u,
        4 * u,
        mix(RAISED, bcol, 0.12),
    );
    c.text_px(bx + 7 * u, by + 10 * u, badge, 10.5 * uf, bcol, true);
    let name = fit_px(&t.name, bx - x - 22 * u, 12.0 * uf, true);
    c.text_px(x + 12 * u, y + 20 * u, &name, 12.0 * uf, FG, true);
    // progress bar
    let (px0, pw, py) = (x + 12 * u, w - 24 * u, y + 40 * u);
    let pct = t.percent();
    let bar_col = match t.state {
        TransferState::Failed(_) => DANGER,
        TransferState::Done => OK,
        TransferState::Running | TransferState::Queued => ACCENT_HI,
    };
    c.rrect(px0, py, pw, 5 * u, 3 * u, mix(RAISED, BAR, 0.5));
    let fill = (pw as i64 * i64::from(pct) / 100) as i32;
    if fill > 0 {
        c.rrect(px0, py, fill.max(5 * u), 5 * u, 3 * u, bar_col);
    }
    let status = match &t.state {
        TransferState::Running if t.paused => {
            format!("Paused · {}", size(t.done))
        }
        TransferState::Running => format!("{} of {}", size(t.done), size(t.total)),
        TransferState::Queued if t.total == 0 => "Queued".to_string(),
        TransferState::Queued => format!("Queued · {}", size(t.total)),
        TransferState::Done => format!("{} · Completed", size(t.total)),
        TransferState::Failed(e) => format!("Failed: {e}"),
    };
    let ly = y + 60 * u;
    let pct_s = format!("{pct}%");
    let pw_s = width_px(&pct_s, 11.0 * uf, true);
    // Queued rows have the same two buttons as a running download: Next and Cancel.
    let running = matches!(t.state, TransferState::Running | TransferState::Queued);
    let room = match (running, t.upload) {
        (true, false) => 160 * u,
        (true, true) => 100 * u,
        _ => 0,
    };
    let status = fit_px(&status, w - 40 * u - pw_s - room, 11.0 * uf, true);
    c.text_px(x + 12 * u, ly, &status, 11.0 * uf, DIM, true);
    if running {
        let (cx, cy, cw, ch) = cancel_in_row(w, u);
        c.rrect(x + cx, y + cy, cw, ch, 5 * u, mix(RAISED, DANGER, 0.18));
        let lw = width_px("Cancel", 10.5 * uf, false);
        c.text_px(
            x + cx + (cw - lw) / 2,
            y + cy + ch / 2,
            "Cancel",
            10.5 * uf,
            DANGER,
            false,
        );
        if !t.upload {
            let (px_, py_, pw_, ph_) = pause_in_row(w, u);
            let label = match (&t.state, t.paused) {
                (TransferState::Queued, _) => "Next",
                (_, true) => "Resume",
                (_, false) => "Pause",
            };
            c.rrect(
                x + px_,
                y + py_,
                pw_,
                ph_,
                5 * u,
                mix(RAISED, ACCENT_HI, 0.18),
            );
            let lw = width_px(label, 10.5 * uf, false);
            c.text_px(
                x + px_ + (pw_ - lw) / 2,
                y + py_ + ph_ / 2,
                label,
                10.5 * uf,
                ACCENT_HI,
                false,
            );
        }
    }
    c.text_px(x + w - 12 * u - pw_s, ly, &pct_s, 11.0 * uf, bar_col, true);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_and_card_geometry() {
        let g = panel_geom(1280, 720, 40, 3, false, 1);
        assert!(g.foot.is_none());
        let f = panel_geom(1280, 720, 40, 3, true, 1);
        let (strip, open) = f.foot.unwrap();
        assert!(f.list.y + f.list.h <= strip.y && strip.y + strip.h <= f.panel.y + f.panel.h);
        assert_eq!(
            panel_hit(
                &f,
                f64::from(open.x + open.w / 2),
                f64::from(open.y + open.h / 2)
            ),
            PanelHit::OpenFolder
        );
        assert!(g.panel.x + g.panel.w <= 1280 && g.panel.y + g.panel.h <= 720);
        let mid = |r: Rect| (f64::from(r.x + r.w / 2), f64::from(r.y + r.h / 2));
        assert_eq!(
            panel_hit(&g, mid(g.close).0, mid(g.close).1),
            PanelHit::Close
        );
        assert_eq!(panel_hit(&g, mid(g.send).0, mid(g.send).1), PanelHit::Send);
        assert_eq!(panel_hit(&g, mid(g.pull).0, mid(g.pull).1), PanelHit::Pull);
        assert_eq!(panel_hit(&g, mid(g.list).0, mid(g.list).1), PanelHit::Body);
        assert_eq!(panel_hit(&g, 2.0, 2.0), PanelHit::None);
        // many rows: the panel stops growing and the list scrolls
        let big = panel_geom(1280, 720, 40, 40, false, 1);
        assert!(big.panel.h <= 420 && content_h(40, 1) > big.list.h);
        let sc = SecurityCard {
            title: "SBL Desktop",
            host: "172.31.203.37",
            line: "Encrypted · TLS · certificate verified · zero trust",
            secure: true,
        };
        let lay = security_layout(&sc, 1280, 40, 1);
        let (card, close) = (lay.card, lay.close);
        assert!(card.x + card.w <= 1280 && card.y >= 40);
        assert!(card.contains(f64::from(close.x + 5), f64::from(close.y + 5)));
        // nothing is cut off: wide enough, or wrapped onto more lines
        assert!(lay.line.iter().all(|l| !l.contains('…')), "{:?}", lay.line);
        let narrow = security_layout(&sc, 330, 40, 1);
        assert!(
            narrow.line.len() > 1 && narrow.card.h > 58,
            "{:?}",
            narrow.line
        );
        assert!(narrow.card.x >= 0);
        // the Cancel link of a running row is hit; a finished row has none
        let rows = vec![
            Transfer {
                id: 7,
                name: "a".into(),
                upload: true,
                total: 10,
                done: 5,
                state: TransferState::Running,
                paused: false,
            },
            Transfer {
                id: 9,
                name: "c".into(),
                upload: false,
                total: 10,
                done: 2,
                state: TransferState::Running,
                paused: true,
            },
            Transfer {
                id: 8,
                name: "b".into(),
                upload: true,
                total: 10,
                done: 10,
                state: TransferState::Done,
                paused: false,
            },
        ];
        let (cx, cy, cw, ch) = cancel_in_row(g.list.w, 1);
        let at = |row: i32| {
            (
                f64::from(g.list.x + cx + cw / 2),
                f64::from(g.list.y + row * (ROW_H + ROW_GAP) + cy + ch / 2),
            )
        };
        assert_eq!(
            panel_row_action_at(&g, &rows, 0, at(0).0, at(0).1, 1),
            Some((7, RowAction::Cancel))
        );
        // finished row: no buttons
        assert_eq!(panel_row_action_at(&g, &rows, 0, at(2).0, at(2).1, 1), None);
        // download row: Pause/Resume left of Cancel; uploads have none
        let (px_, py_, pw_, ph_) = pause_in_row(g.list.w, 1);
        let pause_at = |row: i32| {
            (
                f64::from(g.list.x + px_ + pw_ / 2),
                f64::from(g.list.y + row * (ROW_H + ROW_GAP) + py_ + ph_ / 2),
            )
        };
        assert_eq!(
            panel_row_action_at(&g, &rows, 0, pause_at(1).0, pause_at(1).1, 1),
            Some((9, RowAction::Pause))
        );
        assert_eq!(
            panel_row_action_at(&g, &rows, 0, pause_at(0).0, pause_at(0).1, 1),
            None
        );
        // a queued download: Next where Pause would be, and Cancel to skip it
        let mut queued = rows.clone();
        queued[1].state = TransferState::Queued;
        queued[1].paused = false;
        assert_eq!(
            panel_row_action_at(&g, &queued, 0, pause_at(1).0, pause_at(1).1, 1),
            Some((9, RowAction::Next))
        );
        assert_eq!(
            panel_row_action_at(&g, &queued, 0, at(1).0, at(1).1, 1),
            Some((9, RowAction::Cancel))
        );
        assert_eq!(size(18_841), "18.4 KB");
        assert_eq!(size(117_440_512), "112.0 MB");
    }
}
