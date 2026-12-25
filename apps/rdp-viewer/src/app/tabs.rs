//! Session tabs: opening, switching and closing them, and running code for a background tab.

use std::{
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::Sender,
    },
    time::Duration,
};

use ironrdp_client::rdp::RdpInputEvent;
use nexdesk_core::logs::Level;

use crate::{ipc::Spec, ui::TabInfo};

use super::{
    dialogs,
    session::{Parked, Session},
    App,
};

/// Tab ids are unique in the process, not per window: a tab keeps its id when it moves to
/// another window, and the engine's events find it by that id.
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// Pause before a moved tab's desktop follows its new window's size.
const MOVED_RESIZE_DELAY: Duration = Duration::from_millis(500);

impl App {
    /// Exchange the visible session with a parked one.
    fn swap_with(&mut self, parked: &mut Parked) {
        use std::mem::swap;
        swap(&mut self.session, &mut parked.session);
        swap(&mut self.toolbar.paused, &mut parked.paused);
        swap(&mut self.toolbar.actual, &mut parked.actual);
        swap(&mut self.toolbar.title, &mut parked.title);
        self.present_due = None;
        self.files_scroll = 0;
        // Only the visible tab forwards local clipboard changes to its server (if sync is on).
        if let Some(active) = &parked.session.clip_active {
            active.store(false, Ordering::Relaxed);
        }
        if let Some(active) = &self.session.clip_active {
            active.store(self.clip_sync, Ordering::Relaxed);
        }
        // offer what was copied while this tab was in the background
        if let (true, Some(c)) = (self.clip_sync, &self.session.clipboard) {
            c.resync();
        }
    }

    pub(super) fn has_session(&self, id: u64) -> bool {
        self.order.contains(&id)
    }

    /// Make session `id` the visible one without any window side effects.
    fn swap_in(&mut self, id: u64) {
        if id == self.session.id {
            return;
        }
        if let Some(i) = self.parked.iter().position(|p| p.session.id == id) {
            let mut parked = self.parked.swap_remove(i);
            self.swap_with(&mut parked);
            self.parked.push(parked);
        }
    }

    /// User-visible tab switch.
    pub(super) fn switch_to(&mut self, id: u64) {
        if id == self.session.id || !self.has_session(id) {
            return;
        }
        self.release_all_keys();
        self.swap_in(id);
        self.show_visible_tab();
    }

    /// Switch to the next (or previous) tab, wrapping around.
    pub(super) fn cycle_tab(&mut self, forward: bool) {
        let n = self.order.len();
        if n <= 1 {
            return;
        }
        let pos = self
            .order
            .iter()
            .position(|x| *x == self.session.id)
            .unwrap_or(0);
        let next = if forward {
            (pos + 1) % n
        } else {
            (pos + n - 1) % n
        };
        self.switch_to(self.order[next]);
    }

    /// Bring the window in line with a newly visible session.
    fn show_visible_tab(&mut self) {
        self.cursor_overridden = false;
        self.apply_server_cursor();
        self.update_window_title();
        self.sync_tabs();
        self.redraw();
    }

    fn update_window_title(&self) {
        if let Some(w) = &self.window {
            w.set_title(&format!("nexdesk - {}", self.toolbar.title));
        }
    }

    /// Rebuild the toolbar's tab strip.
    pub(super) fn sync_tabs(&mut self) {
        let mut tabs = Vec::with_capacity(self.order.len());
        for id in &self.order {
            if *id == self.session.id {
                tabs.push(TabInfo {
                    title: self.toolbar.title.clone(),
                    active: true,
                    state: self.session.tab_state(self.toolbar.paused),
                    secure: self.session.live.secure,
                });
            } else if let Some(p) = self.parked.iter().find(|p| p.session.id == *id) {
                tabs.push(TabInfo {
                    title: p.title.clone(),
                    active: false,
                    state: p.session.tab_state(p.paused),
                    secure: p.session.live.secure,
                });
            }
        }
        self.toolbar.tabs = tabs;
    }

    /// Open a new session as a tab and show it. Returns its id.
    pub(super) fn add_session(
        &mut self,
        spec: &Spec,
        end: Option<Sender<Result<(), String>>>,
    ) -> Result<u64, String> {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let spec = &crate::session::enforce_policy(&self.desktop_for_window(spec));
        let started =
            crate::session::start(id, spec, self.proxy.clone()).map_err(|e| format!("{e:#}"))?;
        let parked = Parked {
            session: Session::started(id, spec, started, end),
            paused: false,
            actual: false,
            title: spec.profile.clone(),
        };
        self.show_new_tab(parked);
        Ok(id)
    }

    /// Append `parked` as the last tab and show it.
    fn show_new_tab(&mut self, mut parked: Parked) {
        let id = parked.session.id;
        if self.order.is_empty() {
            self.swap_with(&mut parked); // `parked` now holds the placeholder; dropped
        } else {
            self.release_all_keys();
            self.parked.push(parked);
            self.order.push(id);
            self.swap_in(id);
            self.cursor_overridden = false;
            self.apply_server_cursor();
        }
        if !self.order.contains(&id) {
            self.order.push(id);
        }
        self.update_window_title();
        self.sync_tabs();
        self.redraw();
    }

    /// Whether tab `id` can leave this window now (not while "Close all sessions?" is open:
    /// that dialog belongs to the visible tab).
    pub(super) fn can_detach(&self, id: u64) -> bool {
        self.has_session(id) && self.close_all_rx.is_none()
    }

    /// Take tab `id` out of this window with its connection running. Taking the last tab
    /// closes the window.
    pub(super) fn detach(&mut self, id: u64) -> Option<Parked> {
        if !self.can_detach(id) {
            return None;
        }
        self.release_all_keys();
        if self.order.len() == 1 {
            let mut parked = Parked::placeholder();
            self.swap_with(&mut parked);
            self.order.clear();
            self.toolbar.tabs.clear();
            self.closed = true;
            return Some(parked);
        }
        let pos = self.order.iter().position(|x| *x == id)?;
        self.order.remove(pos);
        if id == self.session.id {
            let next = self.order.get(pos).or_else(|| self.order.last()).copied()?;
            self.swap_in(next);
        }
        let i = self.parked.iter().position(|p| p.session.id == id)?;
        let parked = self.parked.swap_remove(i);
        self.show_visible_tab();
        Some(parked)
    }

    /// Show a tab taken out of another window with [`App::detach`].
    pub(super) fn attach(&mut self, parked: Parked) {
        self.show_new_tab(parked);
        if self.session.dynamic_resize {
            if let Some(size) = self.window.as_ref().map(|w| w.inner_size()) {
                self.queue_desktop_resize(size, MOVED_RESIZE_DELAY);
            }
        }
    }

    /// What tab `id` was started with.
    pub(super) fn spec_of(&self, id: u64) -> Option<&Spec> {
        if self.session.id == id {
            return self.session.spec.as_deref();
        }
        self.parked
            .iter()
            .find(|p| p.session.id == id)
            .and_then(|p| p.session.spec.as_deref())
    }

    /// `spec` with a remote desktop exactly the size of the window's picture area (in screen
    /// pixels), so the picture is shown 1:1 instead of being scaled (scaling blurs text), and
    /// with the screen's scale factor for Windows.
    fn desktop_for_window(&self, spec: &Spec) -> Spec {
        let mut s = spec.clone();
        let Some(w) = &self.window else {
            return s;
        };
        s.scale_percent = scale_percent(w.scale_factor());
        s.monitors.clear();
        if let (true, Some(span)) = (spec.multimon, &self.span) {
            s.width = span.width;
            s.height = span.height;
            s.monitors = span.monitors.clone();
            return s;
        }
        let (cw, ch) = if w.fullscreen().is_some() || spec.fullscreen {
            match w.current_monitor() {
                Some(m) => (m.size().width, m.size().height),
                None => return s,
            }
        } else {
            let size = w.inner_size();
            (
                size.width,
                size.height.saturating_sub(self.header_h().max(0) as u32),
            )
        };
        if let Some((dw, dh)) = desktop_size(cw, ch) {
            s.width = dw;
            s.height = dh;
        }
        s
    }

    /// Close the visible session. Goes to `prefer` if given and still open, else a neighbour.
    /// When it was the last one the window closes.
    pub(super) fn close_current(&mut self, prefer: Option<u64>) {
        let id = self.session.id;
        self.remember_geometry();
        nexdesk_core::live::remove(&self.session.log_profile);
        self.decline_modal();
        let _ = self.session.input_tx.send(RdpInputEvent::Close);
        if let Some(end) = self.session.end.take() {
            let _ = end.send(if self.session.failed {
                Err("the session ended with an error".to_string())
            } else {
                Ok(())
            });
        }
        let pos = self.order.iter().position(|x| *x == id).unwrap_or(0);
        self.order.retain(|x| *x != id);
        let next = prefer
            .filter(|p| self.order.contains(p))
            .or_else(|| self.order.get(pos).or_else(|| self.order.last()).copied());
        let Some(next) = next else {
            self.session.id = 0;
            self.toolbar.tabs.clear();
            self.closed = true;
            return;
        };
        if let Some(i) = self.parked.iter().position(|p| p.session.id == next) {
            let mut parked = self.parked.swap_remove(i);
            self.swap_with(&mut parked); // `parked` now holds the closed session; dropped here
        }
        self.show_visible_tab();
    }

    /// Close any tab (visible or not) by id.
    pub(super) fn close_tab(&mut self, id: u64) {
        if !self.has_session(id) {
            return;
        }
        let back = (id != self.session.id).then_some(self.session.id);
        if back.is_some() {
            self.release_all_keys();
            self.swap_in(id);
        }
        self.log_connection(Level::Info, "Disconnected", "closed by user");
        self.close_current(back);
    }

    /// Close every session and the window.
    pub(super) fn close_all(&mut self) {
        while !self.order.is_empty() {
            let id = self.session.id;
            self.log_connection(Level::Info, "Disconnected", "closed by user");
            // The last one closes the window; the others hop to a neighbour first.
            self.close_current(None);
            if self.session.id == id {
                break;
            }
        }
        self.closed = true;
    }

    /// The red dot / window close: ends the window, asking first when several sessions are
    /// open.
    pub(super) fn request_close_window(&mut self) {
        if self.order.len() <= 1 {
            self.close_all();
            return;
        }
        if self.close_all_rx.is_some() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.close_all_rx = Some(rx);
        self.session.modal = Some(dialogs::close_all_modal(self.order.len(), tx));
        self.redraw();
    }

    /// Run `f` for session `id`, which may be a background tab.
    pub(super) fn with_session(&mut self, id: u64, f: impl FnOnce(&mut Self)) {
        if !self.has_session(id) {
            return; // late event of a tab that is already closed
        }
        if id == self.session.id {
            f(self);
            return;
        }
        let prev = self.session.id;
        self.swap_in(id);
        self.bg = true;
        self.return_to = Some(prev);
        f(self);
        self.bg = false;
        self.return_to = None;
        if self.session.id != prev && self.has_session(prev) {
            self.swap_in(prev);
        }
        self.sync_tabs();
        self.redraw();
    }

    /// The tab showing the saved connection `profile`, if one is open.
    pub(super) fn tab_of_profile(&self, profile: &str) -> Option<u64> {
        if self.session.log_profile == profile && self.has_session(self.session.id) {
            return Some(self.session.id);
        }
        self.parked
            .iter()
            .find(|p| p.session.log_profile == profile)
            .map(|p| p.session.id)
    }
}

/// A remote desktop size for a picture area of `w` x `h` screen pixels: even width (some
/// servers need it), within what RDP allows; `None` when the area is too small to use.
pub(super) fn desktop_size(w: u32, h: u32) -> Option<(u16, u16)> {
    if w < 200 || h < 200 {
        return None;
    }
    Some(((w.min(8192) & !1) as u16, h.min(8192) as u16))
}

/// Windows' desktop scale for a screen scale factor: the nearest step it supports.
pub(super) fn scale_percent(factor: f64) -> u32 {
    const STEPS: [u32; 9] = [100, 125, 150, 175, 200, 250, 300, 400, 500];
    let want = (factor * 100.0).round() as i64;
    STEPS
        .into_iter()
        .min_by_key(|s| (i64::from(*s) - want).abs())
        .unwrap_or(100)
}

#[cfg(test)]
mod size_tests {
    use super::*;

    #[test]
    fn desktop_follows_the_picture_area() {
        assert_eq!(desktop_size(1281, 680), Some((1280, 680)));
        assert_eq!(desktop_size(9000, 9000), Some((8192, 8192)));
        assert_eq!(desktop_size(150, 680), None);
        assert_eq!(scale_percent(1.0), 100);
        assert_eq!(scale_percent(1.25), 125);
        assert_eq!(scale_percent(1.33), 125);
        assert_eq!(scale_percent(2.0), 200);
    }
}
