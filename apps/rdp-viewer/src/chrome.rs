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

/// Card and close-button rectangles. `top` is where the remote picture starts.
pub fn security_geom(win_w: i32, top: i32, u: i32) -> (Rect, Rect) {
    let (w, h) = (300 * u, 58 * u);
    let card = Rect {
        x: win_w - w - 16 * u,
        y: top + 14 * u,
        w,
        h,
    };
    let close = Rect {
        x: card.x + w - 32 * u,
        y: card.y + h / 2 - 12 * u,
        w: 24 * u,
        h: 24 * u,
    };
    (card, close)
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
    let (r, close) = security_geom(win_w, top, u);
    let tint = if card.secure { OK } else { crate::ui::WARN };
    c.rrect(r.x - u, r.y - u, r.w + 2 * u, r.h + 2 * u, 13 * u, EDGE);
    c.rrect(r.x, r.y, r.w, r.h, 12 * u, PANEL_BG);
    // icon tile
    let (tx, ty, ts) = (r.x + 12 * u, r.y + r.h / 2 - 17 * u, 34 * u);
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
    let room = close.x - 6 * u - text_x;
    let title = fit_px(
        &format!("{} · {}", card.title, card.host),
        room,
        13.0 * uf,
        false,
    );
    c.text_px(text_x, r.y + 21 * u, &title, 13.0 * uf, FG, false);
    let line = fit_px(card.line, room, 11.0 * uf, true);
    c.text_px(text_x, r.y + 39 * u, &line, 11.0 * uf, tint, true);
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

const HEAD_H: i32 = 46;
const ROW_H: i32 = 76;
const ROW_GAP: i32 = 8;

/// Height of the whole list content (for scrolling).
pub fn content_h(n: usize, u: i32) -> i32 {
    if n == 0 {
        70 * u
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
        let cw = width_px(label, 11.0 * u as f32, true) + 16 * u;
        Rect {
            x: right - cw,
            y: hy - 11 * u,
            w: cw,
            h: 22 * u,
        }
    };
    let pull = chip(close.x - 6 * u, "+ Pull");
    let send = chip(pull.x - 6 * u, "+ Send");
    let clear = chip(send.x - 6 * u, "Clear");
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
pub fn draw_panel(
    c: &mut Canvas,
    g: &PanelGeom,
    list: &[Transfer],
    saved: Option<&str>,
    scroll: i32,
    hover: PanelHit,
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
    for (r, label, h) in [
        (g.clear, "Clear", PanelHit::Clear),
        (g.send, "+ Send", PanelHit::Send),
        (g.pull, "+ Pull", PanelHit::Pull),
    ] {
        let hot = hover == h;
        c.rrect(
            r.x,
            r.y,
            r.w,
            r.h,
            6 * u,
            if hot { BAR_HOVER } else { RAISED },
        );
        c.text_px(
            r.x + 8 * u,
            r.y + r.h / 2,
            label,
            11.0 * uf,
            if hot { FG } else { DIM },
            true,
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
            let msg = "No transfers yet. Drop files on the window, or use + Send.";
            let m = fit_px(msg, l.w - 16 * u, 12.0 * uf, false);
            let mw = width_px(&m, 12.0 * uf, false);
            sc.text_px((l.w - mw) / 2, 30 * u, &m, 12.0 * uf, DIM, false);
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
        if t.state != TransferState::Running {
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
            Some((t.id, RowAction::Pause))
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
        TransferState::Running => ACCENT_HI,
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
        TransferState::Done => format!("{} · Completed", size(t.total)),
        TransferState::Failed(e) => format!("Failed: {e}"),
    };
    let ly = y + 60 * u;
    let pct_s = format!("{pct}%");
    let pw_s = width_px(&pct_s, 11.0 * uf, true);
    let running = t.state == TransferState::Running;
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
            let label = if t.paused { "Resume" } else { "Pause" };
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
        let (card, close) = security_geom(1280, 40, 1);
        assert!(card.x + card.w <= 1280 && card.y >= 40);
        assert!(card.contains(f64::from(close.x + 5), f64::from(close.y + 5)));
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
        assert_eq!(size(18_841), "18.4 KB");
        assert_eq!(size(117_440_512), "112.0 MB");
    }
}
