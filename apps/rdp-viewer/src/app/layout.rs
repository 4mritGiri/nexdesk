//! Window geometry: where the remote picture and the overlays are, what is under the pointer,
//! and the window state (full screen, docked header, remembered size).

use std::time::Instant;

use nexdesk_core::scale::{Actual, Fit, View};
use winit::{
    dpi::{PhysicalPosition, PhysicalSize},
    monitor::MonitorHandle,
    window::{Fullscreen, ResizeDirection, Window},
};

use crate::{
    chrome::{self, PanelHit},
    monitors::{self, Screen, Span},
    ui::{BarHit, ModalHit},
};

use super::App;

/// Height of NexDesk's own header bar, in logical pixels.
pub(super) const HEADER_H: i32 = 40;

/// Width of the band along the window border that resizes the undecorated window.
const RESIZE_BAND: i32 = 6;

/// Width of the band along the window border that scrolls the 1:1 view.
const PAN_BAND: f64 = 18.0;

/// Distance the 1:1 view scrolls per step, in logical pixels.
const PAN_STEP: i64 = 24;

/// What part of our overlay cards is under the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct OverlayHit {
    /// On the security card.
    pub(super) card: bool,
    /// On the security card's close button.
    pub(super) card_close: bool,
    /// The part of the transfer panel.
    pub(super) panel: PanelHit,
}

impl OverlayHit {
    const NONE: Self = Self {
        card: false,
        card_close: false,
        panel: PanelHit::None,
    };

    /// The pointer is on one of the cards, so it is not for the remote computer.
    pub(super) fn takes_pointer(&self) -> bool {
        self.card || self.panel != PanelHit::None
    }
}

impl App {
    pub(super) fn is_fullscreen(&self) -> bool {
        self.span.is_some()
            || self
                .window
                .as_ref()
                .is_some_and(|w| w.fullscreen().is_some())
    }

    /// Capture Super / Alt+Tab etc. only while full screen and focused (mstsc's default).
    pub(super) fn sync_grab(&mut self) {
        let want = self.capture_keys && self.focused && self.is_fullscreen();
        if let Some(w) = self.window.clone() {
            self.grab.set(&w, want);
        }
    }

    pub(super) fn toggle_fullscreen(&mut self) {
        // Release keys first so Ctrl/Alt are not left "held" on the remote side.
        self.release_all_keys();
        if let Some(w) = self.window.clone() {
            if self.span.take().is_some() {
                self.leave_span(&w);
            } else if w.fullscreen().is_some() {
                w.set_fullscreen(None);
            } else if let Some(span) =
                self.multimon_span(w.available_monitors(), w.primary_monitor())
            {
                place_spanning(&w, &span);
                self.span = Some(span);
            } else {
                w.set_fullscreen(Some(Fullscreen::Borderless(None)));
            }
        }
        self.sync_grab();
    }

    /// The layout over all screens when this window spreads over them, else `None` (one
    /// screen, Wayland, or too big: plain full screen then).
    pub(super) fn multimon_span(
        &self,
        all: impl Iterator<Item = MonitorHandle>,
        primary: Option<MonitorHandle>,
    ) -> Option<Span> {
        if !self.multimon || self.wayland {
            return None;
        }
        let screens = monitors::test_override().unwrap_or_else(|| {
            all.map(|m| Screen {
                x: m.position().x,
                y: m.position().y,
                width: m.size().width,
                height: m.size().height,
                primary: primary.as_ref() == Some(&m),
            })
            .collect()
        });
        monitors::span(&screens)
    }

    /// Back from all screens to a normal window on the primary one.
    fn leave_span(&self, w: &Window) {
        w.set_decorations(self.native_frame);
        let screen = w.primary_monitor().or_else(|| w.current_monitor());
        if let Some(m) = screen {
            let (sw, sh) = (m.size().width, m.size().height);
            let (ww, wh) = (sw * 3 / 4, sh * 3 / 4);
            w.set_outer_position(PhysicalPosition::new(
                m.position().x + ((sw - ww) / 2) as i32,
                m.position().y + ((sh - wh) / 2) as i32,
            ));
            let _ = w.request_inner_size(PhysicalSize::new(ww, wh));
        }
    }

    /// Remember this window's size for the visible connection (not while full screen).
    pub(super) fn remember_geometry(&self) {
        let Some(w) = &self.window else { return };
        if self.is_fullscreen() || self.session.log_profile.is_empty() {
            return;
        }
        let size = w.inner_size().to_logical::<f64>(w.scale_factor());
        nexdesk_core::winsize::save(
            &self.session.log_profile,
            nexdesk_core::winsize::Geometry {
                width: size.width.round() as u32,
                height: size.height.round() as u32,
                maximized: w.is_maximized(),
            },
        );
    }

    /// UI scale for overlay widgets (1 on normal screens, 2 on HiDPI).
    pub(super) fn ui_scale(&self) -> i32 {
        self.window
            .as_ref()
            .map_or(1, |w| w.scale_factor().round() as i32)
            .clamp(1, 4)
    }

    pub(super) fn win_w(&self) -> i32 {
        self.window
            .as_ref()
            .map_or(0, |w| w.inner_size().width as i32)
    }

    /// Windowed mode with our own header bar (no system title bar).
    pub(super) fn docked(&self) -> bool {
        !self.native_frame && !self.is_fullscreen()
    }

    /// Height of the docked header in physical pixels (0 when not docked).
    pub(super) fn header_h(&self) -> i32 {
        if self.docked() {
            HEADER_H * self.ui_scale()
        } else {
            0
        }
    }

    /// Where the remote picture starts (below the docked header).
    pub(super) fn content_top(&self) -> i32 {
        self.header_h()
    }

    /// How the remote picture maps onto the window.
    pub(super) fn view(&self) -> Option<View> {
        let s = self.window.as_ref()?.inner_size();
        let (w, h) = (s.width, s.height.saturating_sub(self.header_h() as u32));
        let f = self.session.shown()?;
        if self.toolbar.actual {
            let (px, py) = self.session.pan;
            Actual::new(f.w, f.h, w, h, px, py).map(View::Actual)
        } else {
            Fit::new(f.w, f.h, w, h).map(View::Fit)
        }
    }

    /// Direction (-1/0/1 per axis) the 1:1 view should scroll because the pointer is at a
    /// window edge.
    pub(super) fn edge_dir(&self) -> (i64, i64) {
        let (Some(w), Some(View::Actual(a))) = (self.window.as_ref(), self.view()) else {
            return (0, 0);
        };
        if !self.cursor_in
            || self.toolbar.paused
            || self.session.modal.is_some()
            || self.bar_hit() != BarHit::None
        {
            return (0, 0);
        }
        let s = w.inner_size();
        let header = f64::from(self.header_h());
        let (aw, ah) = (f64::from(s.width), f64::from(s.height) - header);
        let (x, y) = (self.cursor.0, self.cursor.1 - header);
        if y < 0.0 || self.resize_edge().is_some() {
            return (0, 0);
        }
        let band = PAN_BAND * f64::from(self.ui_scale());
        let (mx, my) = a.max_pan();
        (
            edge_step(mx > 0, x, aw, band),
            edge_step(my > 0, y, ah, band),
        )
    }

    /// Scroll the 1:1 view one step; returns whether it moved.
    pub(super) fn pan_step(&mut self, dx: i64, dy: i64) -> bool {
        let Some(View::Actual(a)) = self.view() else {
            return false;
        };
        let (mx, my) = a.max_pan();
        let step = PAN_STEP * i64::from(self.ui_scale());
        let (px, py) = self.session.pan;
        let nx = (i64::from(px) + dx * step).clamp(0, i64::from(mx)) as u32;
        let ny = (i64::from(py) + dy * step).clamp(0, i64::from(my)) as u32;
        let moved = (nx, ny) != self.session.pan;
        self.session.pan = (nx, ny);
        moved
    }

    pub(super) fn bar_visible(&self) -> bool {
        self.docked()
            || (self.is_fullscreen() && self.session.modal.is_none() && self.toolbar.visible())
    }

    /// Window edge under the pointer, for resizing the undecorated window.
    pub(super) fn resize_edge(&self) -> Option<ResizeDirection> {
        let w = self.window.as_ref()?;
        if !self.docked() || w.is_maximized() || self.session.modal.is_some() {
            return None;
        }
        let s = w.inner_size();
        let band = f64::from(RESIZE_BAND * self.ui_scale());
        let (x, y) = self.cursor;
        let (l, r) = (x < band, x >= f64::from(s.width) - band);
        let (t, b) = (y < band, y >= f64::from(s.height) - band);
        Some(match (l, r, t, b) {
            (true, _, true, _) => ResizeDirection::NorthWest,
            (_, true, true, _) => ResizeDirection::NorthEast,
            (true, _, _, true) => ResizeDirection::SouthWest,
            (_, true, _, true) => ResizeDirection::SouthEast,
            (true, ..) => ResizeDirection::West,
            (_, true, ..) => ResizeDirection::East,
            (_, _, true, _) => ResizeDirection::North,
            (_, _, _, true) => ResizeDirection::South,
            _ => return None,
        })
    }

    pub(super) fn bar_hit(&self) -> BarHit {
        if !self.bar_visible() || self.session.modal.is_some() {
            return BarHit::None;
        }
        self.toolbar
            .hit(self.win_w(), self.ui_scale(), self.cursor.0, self.cursor.1)
    }

    pub(super) fn modal_hit(&self) -> ModalHit {
        match (&self.session.modal, &self.window) {
            (Some(m), Some(w)) => {
                let s = w.inner_size();
                m.hit(
                    s.width as i32,
                    s.height as i32,
                    self.ui_scale(),
                    self.cursor.0,
                    self.cursor.1,
                )
            }
            _ => ModalHit::None,
        }
    }

    pub(super) fn card_visible(&self) -> bool {
        self.session.modal.is_none()
            && self
                .session
                .live
                .card_until
                .is_some_and(|t| t > Instant::now())
    }

    /// Geometry of the transfer panel with `n` rows.
    pub(super) fn panel_geom(&self, n: usize) -> Option<chrome::PanelGeom> {
        let w = self.window.as_ref()?.inner_size();
        Some(chrome::panel_geom(
            w.width as i32,
            w.height as i32,
            self.content_top(),
            n,
            self.saved_dir().is_some(),
            self.ui_scale(),
        ))
    }

    /// The security card of the visible session.
    pub(super) fn security_card(&self) -> chrome::SecurityCard<'_> {
        let live = &self.session.live;
        chrome::SecurityCard {
            title: &self.toolbar.title,
            host: &live.host,
            line: &live.security_line,
            secure: live.secure,
        }
    }

    /// Overlay card under the pointer.
    pub(super) fn overlay_hit(&self) -> OverlayHit {
        if self.session.modal.is_some() {
            return OverlayHit::NONE;
        }
        let (x, y) = self.cursor;
        let mut hit = OverlayHit::NONE;
        if self.card_visible() {
            let lay = chrome::security_layout(
                &self.security_card(),
                self.win_w(),
                self.content_top(),
                self.ui_scale(),
            );
            hit.card = lay.card.contains(x, y);
            hit.card_close = lay.close.contains(x, y);
        }
        if self.files_open {
            hit.panel = self
                .panel_geom(self.transfers().len())
                .map_or(PanelHit::None, |g| chrome::panel_hit(&g, x, y));
        }
        hit
    }
}

/// -1, 0 or 1: scroll towards the edge band the pointer at `pos` is in (along an axis of
/// length `len`), when the view can scroll along it at all.
fn edge_step(can_scroll: bool, pos: f64, len: f64, band: f64) -> i64 {
    if !can_scroll {
        0
    } else if pos < band {
        -1
    } else if pos >= len - band {
        1
    } else {
        0
    }
}

/// Cover every screen with the borderless window.
pub(super) fn place_spanning(w: &Window, span: &Span) {
    w.set_decorations(false);
    w.set_outer_position(PhysicalPosition::new(span.origin.0, span.origin.1));
    let _ = w.request_inner_size(PhysicalSize::new(
        u32::from(span.width),
        u32::from(span.height),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edge_step_scrolls_only_inside_the_bands() {
        assert_eq!(edge_step(true, 5.0, 100.0, 18.0), -1);
        assert_eq!(edge_step(true, 50.0, 100.0, 18.0), 0);
        assert_eq!(edge_step(true, 90.0, 100.0, 18.0), 1);
        assert_eq!(edge_step(false, 5.0, 100.0, 18.0), 0);
    }

    #[test]
    fn the_overlay_takes_the_pointer_on_a_card_or_the_panel() {
        assert!(!OverlayHit::NONE.takes_pointer());
        assert!(OverlayHit {
            card: true,
            ..OverlayHit::NONE
        }
        .takes_pointer());
        assert!(OverlayHit {
            panel: PanelHit::Body,
            ..OverlayHit::NONE
        }
        .takes_pointer());
    }
}
