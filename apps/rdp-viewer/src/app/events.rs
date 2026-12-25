//! One window's part of the event loop: creating it, routing its events to the code that owns
//! them, and running the timers between events.

use std::{
    sync::{mpsc::Sender, Arc},
    time::{Duration, Instant},
};

use ironrdp_client::rdp::RdpInputEvent;
use nexdesk_core::logs::Level;
use winit::{
    dpi::{LogicalSize, PhysicalPosition, PhysicalSize},
    event::WindowEvent,
    event_loop::ActiveEventLoop,
    window::{Fullscreen, Window, WindowAttributes},
};

use crate::{ipc::Spec, tls::CertInfo};

use super::{App, UserEvent};

/// The window is resized on the server once the user stops dragging for this long.
const RESIZE_DEBOUNCE: Duration = Duration::from_millis(150);

/// Edge-scroll interval of the 1:1 view.
const PAN_INTERVAL: Duration = Duration::from_millis(16);

/// Live stats refresh of the toolbar.
const STATS_INTERVAL: Duration = Duration::from_secs(1);

/// Live stats and previews for the manager's Sessions screen.
const PUBLISH_INTERVAL: Duration = Duration::from_secs(2);

/// The security card shown when the manager's Focus button brings a tab forward.
const FOCUS_CARD: Duration = Duration::from_secs(6);

/// Slack added to the next wake-up, so the deadline has surely passed.
const WAKE_SLACK: Duration = Duration::from_millis(5);

impl App {
    /// Create the window and start its first connection.
    pub(super) fn open(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        #[cfg(target_os = "linux")]
        {
            use winit::platform::wayland::ActiveEventLoopExtWayland;
            self.wayland = el.is_wayland();
        }
        if self.start_fullscreen {
            self.span = self.multimon_span(el.available_monitors(), el.primary_monitor());
        }
        if let Err(msg) = self.create_window(el) {
            self.failure = Some(msg);
            self.closed = true;
            return;
        }
        if let Some(spec) = self.first.take() {
            let maximized = nexdesk_core::winsize::load(&spec.profile).is_some_and(|g| g.maximized);
            if let (Some(w), true, false) = (&self.window, maximized, self.start_fullscreen) {
                w.set_maximized(true);
            }
            if let Err(msg) = self.add_session(&spec, None) {
                let msg = format!("cannot start the connection: {msg}");
                self.failure = Some(msg.clone());
                self.closed = true;
                eprintln!("Error: {msg}");
            }
        }
    }

    pub(super) fn user_event(&mut self, el: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::Toast(text) => self.show_toast(text),
            UserEvent::PickedFiles(id, paths) => self.on_picked_files(id, paths),
            UserEvent::NewSession { spec, ack, end } => self.on_new_session(&spec, &ack, end),
            UserEvent::CloseSession(id) => self.close_tab(id),
            UserEvent::SessionError(id, msg) => {
                self.with_session(id, |app| {
                    app.fail_session("Connection failed", &msg);
                });
            }
            UserEvent::Reconnect(id) => {
                self.with_session(id, |app| app.reconnect_now());
            }
            UserEvent::Drop(_, crate::wldnd::DropEvent::Hover(on)) => self.set_drop_hover(on),
            UserEvent::Drop(_, crate::wldnd::DropEvent::Files(paths)) => {
                self.set_drop_hover(false);
                for p in paths {
                    self.on_dropped_file(p);
                }
            }
            UserEvent::FocusProfile(name, reply) => self.on_focus_profile(&name, &reply),
            UserEvent::CertPrompt(id, info, reply) => self.on_cert_prompt(id, &info, reply),
            UserEvent::Rdp(id, event) => {
                self.with_session(id, |app| app.handle_rdp(el, event));
            }
        }
    }

    pub(super) fn window_event(&mut self, event: WindowEvent) {
        self.toolbar.docked = self.docked();
        self.sync_tabs();
        match event {
            WindowEvent::CloseRequested => self.on_close_requested(),
            WindowEvent::HoveredFile(_) => self.set_drop_hover(true),
            WindowEvent::HoveredFileCancelled => self.set_drop_hover(false),
            WindowEvent::DroppedFile(path) => {
                self.set_drop_hover(false);
                self.on_dropped_file(path);
            }
            WindowEvent::CursorEntered { .. } => self.cursor_in = true,
            WindowEvent::CursorLeft { .. } => self.on_cursor_left(),
            WindowEvent::RedrawRequested => {
                self.toolbar.docked = self.docked();
                self.draw();
            }
            WindowEvent::Resized(size) => self.on_resized(size),
            WindowEvent::Focused(focused) => {
                self.focused = focused;
                if !focused {
                    self.release_all_keys();
                }
                self.sync_grab();
            }
            WindowEvent::KeyboardInput { event, .. } => self.on_keyboard_input(&event),
            WindowEvent::CursorMoved { position, .. } => self.on_cursor_moved(position),
            WindowEvent::MouseInput { state, button, .. } => {
                self.on_mouse_input(state, button);
            }
            WindowEvent::MouseWheel { delta, .. } => self.on_mouse_wheel(delta),
            _ => {}
        }
    }

    /// Give the keyboard back while the window and display still exist. Tearing the
    /// grab down after winit has closed the display is what crashed on close.
    pub(super) fn exiting(&mut self) {
        if self.session.id != 0 {
            self.remember_geometry();
            nexdesk_core::live::remove(&self.session.log_profile);
        }
        for p in &self.parked {
            nexdesk_core::live::remove(&p.session.log_profile);
        }
        if let Some(w) = self.window.clone() {
            self.grab.set(&w, false);
        }
    }

    /// Run the timers that are due; returns when the next one is.
    pub(super) fn run_timers(&mut self) -> Option<Instant> {
        let now = Instant::now();
        self.send_pending_resize(now);
        self.flush_dropped_files(now);
        self.paste_dropped_files(now);
        self.edge_pan(now);
        if self.toast.as_ref().is_some_and(|t| now >= t.until) {
            self.toast = None;
            self.redraw();
        }
        let stats_due = self.sample_stats(now);
        if now >= self.publish_at {
            self.publish_at = now + PUBLISH_INTERVAL;
            self.publish_live(now);
        }
        if self.session.live.card_until.is_some_and(|t| now >= t) {
            self.session.live.card_until = None;
            self.redraw();
        }
        let transfer_tick = self.tick_transfers(now);
        // Repaint when the connection bar appears/disappears (auto-hide timer expiry).
        let bar_visible = self.bar_visible();
        if bar_visible != self.bar_was_visible {
            self.bar_was_visible = bar_visible;
            self.redraw();
        }
        self.present_due_frame(now);

        let deadlines = [
            self.present_due,
            self.session.pending_resize.map(|(d, _, _)| d),
            self.session.drop_deadline,
            self.session.paste_at,
            self.toast.as_ref().map(|t| t.until),
            self.toolbar.hide_deadline(),
            self.session.pan_tick,
            self.bar_visible().then_some(stats_due),
            self.session.live.card_until,
            transfer_tick,
            Some(self.publish_at),
        ];
        deadlines
            .into_iter()
            .flatten()
            .min()
            .map(|d| d + WAKE_SLACK)
    }

    pub(super) fn create_window(&mut self, el: &ActiveEventLoop) -> Result<(), String> {
        let window = el
            .create_window(self.window_attributes(el))
            .map(Arc::new)
            .map_err(|e| format!("cannot create window: {e}"))?;
        let context = softbuffer::Context::new(window.clone())
            .map_err(|e| format!("cannot draw in the window: {e}"))?;
        let surface = softbuffer::Surface::new(&context, window.clone())
            .map_err(|e| format!("cannot draw in the window: {e}"))?;
        self.window = Some(window);
        self.context = Some(context);
        self.surface = Some(surface);
        Ok(())
    }

    fn window_attributes(&self, el: &ActiveEventLoop) -> WindowAttributes {
        let monitor = el
            .primary_monitor()
            .or_else(|| el.available_monitors().next());
        let screen = monitor.as_ref().map(|m| {
            let s = m.size();
            (f64::from(s.width), f64::from(s.height), m.scale_factor())
        });
        let size: winit::dpi::Size = match (self.initial_size, screen) {
            // the size the user left this connection's window at
            (Some((w, h)), Some((sw, sh, k))) => {
                let (w, h) = fit_on_screen((w, h), (sw / k, sh / k));
                LogicalSize::new(w, h).into()
            }
            (Some((w, h)), None) => LogicalSize::new(w, h).into(),
            // the remote desktop 1:1 in screen pixels, plus our header bar
            (None, screen) => {
                let k = screen.map_or(1.0, |s| s.2);
                let header = if self.native_frame {
                    0
                } else {
                    super::layout::HEADER_H as u32 * (k.round() as u32).clamp(1, 4)
                };
                let (dw, dh) = self
                    .first
                    .as_ref()
                    .map_or((1280, 720), |f| (u32::from(f.width), u32::from(f.height)));
                let (w, h) = match screen {
                    Some((sw, sh, _)) => fit_on_screen((dw, dh + header), (sw, sh)),
                    None => (dw, dh + header),
                };
                PhysicalSize::new(w, h).into()
            }
        };
        let attrs = Window::default_attributes()
            .with_title("nexdesk")
            .with_decorations(self.native_frame)
            .with_inner_size(size)
            .with_fullscreen(
                self.start_fullscreen
                    .then_some(Fullscreen::Borderless(None)),
            );
        // All my monitors: one borderless window over every screen instead of full screen
        // (winit's full screen covers a single screen).
        let attrs = match &self.span {
            Some(span) => attrs
                .with_fullscreen(None)
                .with_decorations(false)
                .with_position(PhysicalPosition::new(span.origin.0, span.origin.1))
                .with_inner_size(PhysicalSize::new(
                    u32::from(span.width),
                    u32::from(span.height),
                )),
            None => attrs,
        };
        // Window class / app id: lets the dock match the window to the .desktop entry (name + icon).
        #[cfg(target_os = "linux")]
        let attrs = {
            use winit::platform::{
                wayland::WindowAttributesExtWayland, x11::WindowAttributesExtX11,
            };
            let attrs = WindowAttributesExtWayland::with_name(attrs, "nexdesk", "nexdesk");
            WindowAttributesExtX11::with_name(attrs, "nexdesk", "nexdesk")
        };
        attrs
    }

    /// Another process handed over a connection: open it as a tab and bring the window up.
    fn on_new_session(
        &mut self,
        spec: &Spec,
        ack: &Sender<Result<u64, String>>,
        end: Sender<Result<(), String>>,
    ) {
        let result = self.add_session(spec, Some(end));
        if let Ok(id) = &result {
            nexdesk_core::logs::connection(
                Level::Info,
                "Started",
                &spec.profile,
                &spec.host,
                &spec.user,
                &format!("opened as tab {id}"),
            );
            self.raise_window();
        }
        let _ = ack.send(result);
    }

    /// The manager's Focus button: show the tab of connection `profile`, if open.
    fn on_focus_profile(&mut self, profile: &str, reply: &Sender<bool>) {
        let id = self.tab_of_profile(profile);
        let _ = reply.send(id.is_some());
        let Some(id) = id else { return };
        self.switch_to(id);
        self.raise_window();
        // Same banner as on connect: the bar with live stats, and the security card.
        self.toolbar.touch();
        self.session.live.card_until = Some(Instant::now() + FOCUS_CARD);
        self.redraw();
    }

    fn on_cert_prompt(&mut self, id: u64, info: &CertInfo, reply: Sender<bool>) {
        if !self.has_session(id) {
            let _ = reply.send(false);
            return;
        }
        self.switch_to(id);
        self.show_cert_prompt(info, reply);
    }

    pub(super) fn raise_window(&self) {
        if let Some(w) = &self.window {
            w.set_minimized(false);
            w.focus_window();
        }
    }

    fn on_close_requested(&mut self) {
        if self.close_all_rx.is_some() {
            return;
        }
        if self.order.len() <= 1 {
            self.decline_modal();
        }
        self.request_close_window();
    }

    fn on_resized(&mut self, size: PhysicalSize<u32>) {
        self.toolbar.win_h = size.height as i32;
        self.sync_grab(); // leaving/entering full screen via the window manager
        if self.session.dynamic_resize && size.width > 0 && size.height > 0 {
            self.queue_desktop_resize(size, RESIZE_DEBOUNCE);
        }
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    /// Debounced dynamic resize: only tell the server once the user stops dragging.
    fn send_pending_resize(&mut self, now: Instant) {
        let Some((deadline, width, height)) = self.session.pending_resize else {
            return;
        };
        if now >= deadline {
            self.session.pending_resize = None;
            let _ = self.session.input_tx.send(RdpInputEvent::Resize {
                width,
                height,
                scale_factor: 100,
                physical_size: None,
            });
        }
    }

    /// 1:1 view: scroll while the pointer rests at a window edge.
    fn edge_pan(&mut self, now: Instant) {
        if !self.session.pan_tick.is_some_and(|d| now >= d) {
            return;
        }
        self.session.pan_tick = None;
        let (dx, dy) = self.edge_dir();
        if (dx, dy) == (0, 0) || !self.pan_step(dx, dy) {
            return;
        }
        if !self.toolbar.paused {
            self.send_pointer_position();
        }
        self.redraw();
        self.session.pan_tick = Some(now + PAN_INTERVAL);
    }

    /// Live stats for the bar, about once a second while it is on screen. Returns when the
    /// stats were due.
    fn sample_stats(&mut self, now: Instant) -> Instant {
        let due = self.session.live.sample_at + STATS_INTERVAL;
        if now >= due {
            self.session.live.sample(now);
            if self.bar_visible() {
                self.redraw();
            }
        }
        due
    }

    /// Write each session's stats and a preview of its screen for the manager.
    fn publish_live(&mut self, now: Instant) {
        if self.has_session(self.session.id) {
            let session = &mut self.session;
            let frame = session.frozen.as_ref().or(session.frame.as_ref());
            session
                .live
                .publish(&session.log_profile, frame, false, now);
        }
        for p in &mut self.parked {
            let s = &mut p.session;
            s.live.publish(&s.log_profile, s.frame.as_ref(), true, now);
        }
    }
}

/// Shrink a window of `size` (keeping its shape) so it fits on a screen of `screen` with room
/// for panels and the title bar: a 1920x1080 desktop must not open half off a laptop screen.
pub(crate) fn fit_on_screen(size: (u32, u32), screen: (f64, f64)) -> (u32, u32) {
    let (w, h) = (f64::from(size.0.max(1)), f64::from(size.1.max(1)));
    let (max_w, max_h) = (screen.0 * 0.92, screen.1 * 0.88);
    let k = (max_w / w).min(max_h / h);
    if k >= 1.0 || max_w < 320.0 || max_h < 240.0 {
        return size;
    }
    ((w * k).round() as u32, (h * k).round() as u32)
}

#[cfg(test)]
mod fit_tests {
    use super::*;

    #[test]
    fn fits_big_desktops_on_small_screens() {
        // fits already: unchanged
        assert_eq!(
            fit_on_screen((1280, 720), (1920.0, 1080.0)),
            (1280, 720)
        );
        // 1920x1080 on a 1600x1000 screen: same shape, inside the screen
        let (w, h) = fit_on_screen((1920, 1080), (1600.0, 1000.0));
        assert!(w <= 1472 && h <= 880, "{w}x{h}");
        assert!(
            (f64::from(w) / f64::from(h) - 16.0 / 9.0).abs() < 0.01,
            "{w}x{h}"
        );
        // a nonsense monitor size does not shrink the window to nothing
        assert_eq!(
            fit_on_screen((1920, 1080), (0.0, 0.0)),
            (1920, 1080)
        );
    }
}
