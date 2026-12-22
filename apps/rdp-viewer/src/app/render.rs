//! Painting a frame: the remote picture, then the overlays on top (connection status, 1:1
//! scroll bars, security card, transfer panel and progress strip, toolbar, toast, dialog).

use std::{
    num::NonZeroU32,
    time::{Duration, Instant},
};

use nexdesk_core::scale::{Actual, View};

use crate::{
    chrome,
    ui::{self, Canvas},
};

use super::{files, App};

/// Shown under the connection status while signed in but still without a picture.
const NO_PICTURE_HINT: &str =
    "Signed in. The computer has not sent a picture yet (is its screen locked or asleep?)";

/// Colour of the empty part of the progress strip.
const STRIP_TRACK: u32 = 0x0033_4155;

impl App {
    pub(super) fn redraw(&self) {
        if self.bg {
            return;
        }
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    /// A new remote picture arrived: draw it now, or once the frame-rate limit allows.
    pub(super) fn present_frame(&mut self) {
        if self.session.max_fps == 0 || self.bg {
            self.redraw();
            return;
        }
        let gap = Duration::from_secs_f64(1.0 / f64::from(self.session.max_fps));
        let now = Instant::now();
        if now >= self.last_present + gap {
            self.last_present = now;
            self.present_due = None;
            self.session.live.frames += 1;
            self.redraw();
        } else if self.present_due.is_none() {
            self.present_due = Some(self.last_present + gap);
        }
    }

    /// Frame-rate limit: the newest picture held back is drawn now.
    pub(super) fn present_due_frame(&mut self, now: Instant) {
        if self.present_due.is_some_and(|d| now >= d) {
            self.present_due = None;
            self.last_present = now;
            self.session.live.frames += 1;
            self.redraw();
        }
    }

    pub(super) fn draw(&mut self) {
        self.sync_toolbar();
        let u = self.ui_scale();
        // Everything that needs `&self` methods is worked out before the surface is borrowed.
        let transfers = if self.files_open {
            self.transfers()
        } else {
            Vec::new()
        };
        let panel = self
            .files_open
            .then(|| self.panel_geom(transfers.len()))
            .flatten();
        let saved_label = panel
            .as_ref()
            .and_then(|_| self.saved_dir())
            .map(|d| files::home_short(&d));
        let card = self.card_visible();
        let content_top = self.content_top();
        // Hidden-state progress: a 2 px strip along the top while files move and neither the
        // panel nor the bar shows the progress.
        let strip = (!self.files_open && !self.bar_visible())
            .then(|| files::running_progress(&self.transfers()))
            .flatten();
        // Messages sit in the top-right corner, under the security card when it is shown.
        let toast_top = content_top
            + if card {
                chrome::security_layout(&self.security_card(), 1, 0, u)
                    .card
                    .h
                    + 22 * u
            } else {
                0
            };
        let hover = self.bar_hit();
        let modal_hover = self.modal_hit();
        let show_bar = self.bar_visible();
        let view = self.view();
        let header = self.header_h();

        let drag_hint = self.tab_drag_hint();

        let t_start = Instant::now();
        let (Some(window), Some(surface)) = (self.window.as_ref(), self.surface.as_mut()) else {
            return;
        };
        let size = window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return;
        };
        if surface.resize(w, h).is_err() {
            return;
        }
        let Ok(mut buffer) = surface.buffer_mut() else {
            return;
        };
        let t_buffer = Instant::now();
        let header = (header as u32).min(size.height);
        match (self.session.shown(), view) {
            (Some(frame), Some(v)) => {
                let skip = ((header as usize) * (size.width as usize)).min(buffer.len());
                let (top, rest) = buffer.split_at_mut(skip);
                top.fill(ui::BG);
                v.blit(&frame.buf, rest);
            }
            _ => buffer.fill(ui::BG),
        }
        let t_blit = Instant::now();
        {
            let mut c = Canvas {
                buf: &mut buffer,
                w: size.width as usize,
                h: size.height as usize,
            };
            if self.session.frame.is_none() && self.session.modal.is_none() {
                draw_status(&mut c, &self.session.stage, u);
            }
            if let Some(View::Actual(a)) = &view {
                draw_scroll_bars(&mut c, a, self.session.pan, header as i32, u);
            }
            if card {
                let live = &self.session.live;
                chrome::draw_security(
                    &mut c,
                    &chrome::SecurityCard {
                        title: &self.toolbar.title,
                        host: &live.host,
                        line: &live.security_line,
                        secure: live.secure,
                    },
                    size.width as i32,
                    content_top,
                    u,
                    self.card_close_hot,
                );
            }
            if let Some(g) = &panel {
                chrome::draw_panel(
                    &mut c,
                    g,
                    &transfers,
                    saved_label.as_deref(),
                    self.files_scroll,
                    self.files_hover,
                    self.drop_hover,
                    u,
                );
            }
            if self.drop_hover && self.session.clipboard.is_some() {
                chrome::draw_drop_overlay(&mut c, content_top, &self.toolbar.title, u);
            }
            if let Some(progress) = strip {
                draw_progress_strip(&mut c, progress, content_top, u);
            }
            if show_bar {
                self.toolbar.draw(&mut c, u, hover);
            }
            if let Some(hint) = drag_hint {
                draw_drag_hint(&mut c, hint, self.cursor, u);
            }
            if let Some(t) = &self.toast {
                t.draw(&mut c, u, toast_top);
            }
            if let Some(m) = &self.session.modal {
                m.draw(&mut c, u, modal_hover);
            }
        }
        let t_over = Instant::now();
        let _ = buffer.present();
        if let Some(p) = &mut self.perf {
            p.add([t_buffer - t_start, t_blit - t_buffer, t_over - t_blit, t_over.elapsed()]);
        }
    }
}

/// `NEXDESK_PERF=1`: average time of each drawing step, printed every 2 s on stderr.
#[derive(Default)]
pub(super) struct DrawPerf {
    sum: [Duration; 4],
    n: u32,
    since: Option<Instant>,
}

impl DrawPerf {
    pub(super) fn from_env() -> Option<Self> {
        std::env::var_os("NEXDESK_PERF").map(|_| Self::default())
    }

    fn add(&mut self, t: [Duration; 4]) {
        for (s, d) in self.sum.iter_mut().zip(t) {
            *s += d;
        }
        self.n += 1;
        let since = *self.since.get_or_insert_with(Instant::now);
        if since.elapsed() >= Duration::from_secs(2) {
            let ms = |d: Duration| d.as_secs_f64() * 1000.0 / f64::from(self.n);
            tracing::info!(
                "perf draw x{}: buffer {:.2} ms, picture {:.2} ms, overlays {:.2} ms, present {:.2} ms",
                self.n,
                ms(self.sum[0]),
                ms(self.sum[1]),
                ms(self.sum[2]),
                ms(self.sum[3])
            );
            *self = Self {
                since: Some(Instant::now()),
                ..Self::default()
            };
        }
    }
}

/// "Connecting..." (or what the connection is doing) in the middle of the window.
fn draw_status(c: &mut Canvas, stage: &str, u: i32) {
    let msg = if stage.is_empty() {
        "Connecting...".to_string()
    } else {
        format!("{stage}...")
    };
    let (w, h) = (c.w as i32, c.h as i32);
    let k = 3 * u;
    c.text(
        (w - ui::text_width(&msg, k)) / 2,
        h / 2 - 4 * k,
        &msg,
        k,
        ui::DIM,
    );
    if stage.starts_with("Waiting for the first") {
        let hk = (k / 2).max(1);
        c.text(
            (w - ui::text_width(NO_PICTURE_HINT, hk)) / 2,
            // below the title, which is 8 * k tall from h/2 - 4k
            h / 2 + 6 * k,
            NO_PICTURE_HINT,
            hk,
            ui::DIM,
        );
    }
}

/// Label at the pointer while a tab is dragged out of the bar. Kept inside the window: the
/// pointer may be far outside it.
fn draw_drag_hint(c: &mut Canvas, hint: &str, cursor: (f64, f64), u: i32) {
    let px = 12.5 * u as f32;
    let (w, h) = (ui::width_px(hint, px, false) + 24 * u, 30 * u);
    let x = (cursor.0 as i32 + 14 * u).clamp(4 * u, (c.w as i32 - w - 4 * u).max(4 * u));
    let y = (cursor.1 as i32 + 14 * u).clamp(4 * u, (c.h as i32 - h - 4 * u).max(4 * u));
    c.rrect(x - u, y - u, w + 2 * u, h + 2 * u, 9 * u, ui::ACCENT);
    c.rrect(x, y, w, h, 8 * u, ui::BG);
    c.text_px(x + 12 * u, y + h / 2, hint, px, ui::FG, false);
}

/// Slim scroll indicators for the 1:1 view.
fn draw_scroll_bars(c: &mut Canvas, a: &Actual, pan: (u32, u32), top: i32, u: i32) {
    let (mx, my) = a.max_pan();
    let (aw, ah) = (a.dst_w as i32, a.dst_h as i32);
    if mx > 0 {
        let (x, len) = scroll_thumb(aw, a.dst_w, a.src_w, pan.0, mx);
        c.rrect(x, top + ah - 6 * u, len, 4 * u, 2 * u, ui::DIM);
    }
    if my > 0 {
        let (y, len) = scroll_thumb(ah, a.dst_h, a.src_h, pan.1, my);
        c.rrect(aw - 6 * u, top + y, 4 * u, len, 2 * u, ui::DIM);
    }
}

/// Offset and length of a scroll thumb on a `track` pixels long bar, for a view showing
/// `shown` of `total` pixels scrolled to `pan` of at most `max_pan`.
fn scroll_thumb(track: i32, shown: u32, total: u32, pan: u32, max_pan: u32) -> (i32, i32) {
    let len = (i64::from(track) * i64::from(shown) / i64::from(total)).max(24) as i32;
    let offset =
        (i64::from(pan.min(max_pan)) * i64::from((track - len).max(0)) / i64::from(max_pan)) as i32;
    (offset, len)
}

/// A 2 px progress bar along the top of the remote picture.
fn draw_progress_strip(c: &mut Canvas, progress: f64, top: i32, u: i32) {
    let w = c.w as i32;
    c.rect(0, top, w, 2 * u, STRIP_TRACK);
    c.rect(
        0,
        top,
        ((f64::from(w) * progress) as i32).max(6 * u),
        2 * u,
        ui::ACCENT_HI,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scroll_thumbs_are_proportional_and_reach_the_end() {
        // Half of 2000 px shown on a 1000 px track: a 500 px thumb.
        assert_eq!(scroll_thumb(1000, 1000, 2000, 0, 1000), (0, 500));
        assert_eq!(scroll_thumb(1000, 1000, 2000, 1000, 1000), (500, 500));
        // Never thinner than 24 px.
        assert_eq!(scroll_thumb(100, 100, 100_000, 0, 99_900).1, 24);
    }
}
