//! Session tabs: opening, switching and closing them, and running code for a background tab.

use std::sync::{atomic::Ordering, mpsc::Sender};

use ironrdp_client::rdp::RdpInputEvent;
use nexdesk_core::logs::Level;
use winit::event_loop::ActiveEventLoop;

use crate::{ipc::Spec, ui::TabInfo};

use super::{
    dialogs,
    session::{Parked, Session},
    App,
};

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
        let id = self.next_id;
        let spec = &self.desktop_for_window(spec);
        let started =
            crate::session::start(id, spec, self.proxy.clone()).map_err(|e| format!("{e:#}"))?;
        self.next_id += 1;
        let mut parked = Parked {
            session: Session::started(id, spec, started, end),
            paused: false,
            actual: false,
            title: spec.profile.clone(),
        };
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
        Ok(id)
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
    pub(super) fn close_current(&mut self, el: &ActiveEventLoop, prefer: Option<u64>) {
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
            el.exit();
            return;
        };
        if let Some(i) = self.parked.iter().position(|p| p.session.id == next) {
            let mut parked = self.parked.swap_remove(i);
            self.swap_with(&mut parked); // `parked` now holds the closed session; dropped here
        }
        self.show_visible_tab();
    }

    /// Close any tab (visible or not) by id.
    pub(super) fn close_tab(&mut self, el: &ActiveEventLoop, id: u64) {
        if !self.has_session(id) {
            return;
        }
        let back = (id != self.session.id).then_some(self.session.id);
        if back.is_some() {
            self.release_all_keys();
            self.swap_in(id);
        }
        self.log_connection(Level::Info, "Disconnected", "closed by user");
        self.close_current(el, back);
    }

    /// Close every session and the window.
    pub(super) fn close_all(&mut self, el: &ActiveEventLoop) {
        while !self.order.is_empty() {
            let id = self.session.id;
            self.log_connection(Level::Info, "Disconnected", "closed by user");
            // The last one calls el.exit(); the others hop to a neighbour first.
            self.close_current(el, None);
            if self.session.id == id {
                break;
            }
        }
        el.exit();
    }

    /// The red dot / window close: ends the window, asking first when several sessions are
    /// open.
    pub(super) fn request_close_window(&mut self, el: &ActiveEventLoop) {
        if self.order.len() <= 1 {
            self.close_all(el);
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
    pub(super) fn with_session(
        &mut self,
        el: &ActiveEventLoop,
        id: u64,
        f: impl FnOnce(&mut Self, &ActiveEventLoop),
    ) {
        if !self.has_session(id) {
            return; // late event of a tab that is already closed
        }
        if id == self.session.id {
            f(self, el);
            return;
        }
        let prev = self.session.id;
        self.swap_in(id);
        self.bg = true;
        self.return_to = Some(prev);
        f(self, el);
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
