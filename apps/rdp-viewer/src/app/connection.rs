//! Protocol output of the visible session, reconnecting after a dropped connection, and the
//! connection log.
//!
//! Background tabs are swapped in by [`App::with_session`] before their events reach this
//! code, so it always works on [`App::session`].

use std::{
    num::NonZeroU16,
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

use ironrdp_client::rdp::{RdpInputEvent, RdpOutputEvent};
use ironrdp_input::Database;
use nexdesk_core::logs::Level;
use winit::{dpi::PhysicalSize, event_loop::ActiveEventLoop};

use nexdesk_core::profiles::{Optimize, Speed};

use super::{session::Frame, App, UserEvent};

/// "Balanced", "Low bandwidth · Sharp text": what the menu shows next to Image quality.
pub(super) fn quality_label(spec: &crate::ipc::Spec) -> String {
    let speed = match spec.speed {
        Speed::Lan => "Best quality",
        Speed::Balanced => "Balanced",
        Speed::Slow => "Low bandwidth",
    };
    match spec.optimize {
        Optimize::Auto => speed.to_string(),
        o => format!("{speed} · {}", o.label()),
    }
}

/// The checked image quality choices: (speed 0..3, picture 3..6).
pub(super) fn quality_picked(spec: &crate::ipc::Spec) -> (u8, u8) {
    let speed = match spec.speed {
        Speed::Lan => 0,
        Speed::Balanced => 1,
        Speed::Slow => 2,
    };
    let picture = match spec.optimize {
        Optimize::Auto => 3,
        Optimize::Text => 4,
        Optimize::Motion => 5,
    };
    (speed, picture)
}

/// Pauses before each reconnect attempt after a dropped connection, in seconds.
const RECONNECT_DELAYS: [u64; 6] = [2, 4, 8, 15, 30, 30];

/// Largest desktop side requested from the server.
const MAX_DESKTOP_SIDE: u32 = 8192;

/// Phrases of errors that must not be retried (see [`reconnectable`]).
const PERMANENT_FAILURES: [&str; 7] = [
    "credssp",
    "logon",
    "credential",
    "access denied",
    "0xc000006d",
    "another user connected",
    "certificate",
];

impl App {
    /// Handle output of the visible session.
    pub(super) fn handle_rdp(&mut self, el: &ActiveEventLoop, event: RdpOutputEvent) {
        match event {
            RdpOutputEvent::Frame(shared) => self.on_shared_frame(&shared),
            RdpOutputEvent::Image {
                buffer,
                width,
                height,
            } => self.on_image(buffer, width, height),
            RdpOutputEvent::Stage(name) => self.on_stage(name),
            RdpOutputEvent::Security { nla } => {
                self.session.live.set_nla(nla);
                self.redraw();
            }
            RdpOutputEvent::PointerHidden => {
                self.session.server_cursor_hidden = true;
                self.apply_server_cursor();
            }
            RdpOutputEvent::PointerDefault => self.set_default_server_cursor(),
            RdpOutputEvent::PointerBitmap(p) => self.set_server_cursor(
                el,
                &p.bitmap_data,
                (p.width, p.height),
                (p.hotspot_x, p.hotspot_y),
            ),
            RdpOutputEvent::PointerPosition { .. } => {}
            RdpOutputEvent::ConnectionFailure(e) => {
                let msg = crate::diag::explain("connection failed", &e);
                self.fail_session(el, "Connection failed", &msg);
            }
            RdpOutputEvent::Terminated(Ok(reason)) => {
                eprintln!("session ended: {reason:?}");
                self.log_connection(Level::Info, "Disconnected", &format!("{reason:?}"));
                let back = self.return_to;
                self.close_current(el, back);
            }
            RdpOutputEvent::Terminated(Err(e)) => {
                // the whole chain: "[payload error] PDU error" alone hides which PDU and why
                let cause = crate::diag::strip_locations(&crate::diag::chain(&e));
                let msg = match crate::diag::hint(&cause) {
                    Some(hint) => format!("{hint}\n\nDetails: {cause}"),
                    None => format!("session error: {cause}"),
                };
                self.fail_session(el, "Session ended", &msg);
            }
        }
    }

    /// The remote picture changed: copy it out of the engine's shared frame (into the
    /// existing buffer when the size is unchanged, so nothing is allocated per picture).
    fn on_shared_frame(&mut self, shared: &ironrdp_client::rdp::SharedFrame) {
        // cleared before reading: a change made meanwhile is announced again
        shared.pending.store(false, Ordering::Release);
        let px = shared.pixels.lock().unwrap_or_else(|p| p.into_inner());
        let (w, h) = (u32::from(px.width), u32::from(px.height));
        if w == 0 || h == 0 || px.buf.len() != (w * h) as usize {
            return;
        }
        match &mut self.session.frame {
            Some(f) if f.w == w && f.h == h => f.buf.copy_from_slice(&px.buf),
            slot => {
                *slot = Some(Frame {
                    buf: px.buf.clone(),
                    w,
                    h,
                })
            }
        }
        drop(px);
        self.after_new_picture();
    }

    /// A new remote picture.
    fn on_image(&mut self, buffer: Vec<u32>, width: NonZeroU16, height: NonZeroU16) {
        self.session.frame = Some(Frame {
            buf: buffer,
            w: u32::from(width.get()),
            h: u32::from(height.get()),
        });
        self.after_new_picture();
    }

    /// Bookkeeping for a new picture (first picture, reconnects, frame counter), then draw.
    fn after_new_picture(&mut self) {
        if self.session.max_fps == 0 {
            self.session.live.frames += 1; // with a limit, drawn pictures are counted instead
        }
        if self.session.retry > 0 {
            self.on_reconnected();
        }
        if !self.session.connected_logged {
            self.session.live.card_until = Some(Instant::now() + Duration::from_secs(8));
            self.session.connected_logged = true;
            self.log_connection(Level::Info, "Connected", "");
        }
        self.present_frame();
    }

    /// The first picture after a reconnect.
    fn on_reconnected(&mut self) {
        self.session.retry = 0;
        let note = self.session.reconnect_note.take();
        self.log_connection(Level::Info, "Reconnected", note.as_deref().unwrap_or(""));
        if !self.bg {
            self.show_toast(note.unwrap_or_else(|| "Reconnected".into()));
        }
        // The new session starts at the saved size; follow the window again.
        if self.session.dynamic_resize {
            if let Some(size) = self.window.as_ref().map(|w| w.inner_size()) {
                self.queue_desktop_resize(size, Duration::from_millis(500));
            }
        }
        self.sync_tabs();
    }

    fn on_stage(&mut self, name: &str) {
        self.session.stage = name.to_string();
        self.session.stage_at = Instant::now();
        self.log_connection(Level::Info, "Step", name);
        self.redraw();
    }

    /// The session failed with `msg`: reconnect if that is worth it, else show the error.
    pub(super) fn fail_session(&mut self, el: &ActiveEventLoop, heading: &str, msg: &str) {
        tracing::error!(profile = %self.session.log_profile, "{heading}: {msg}");
        self.log_connection(Level::Error, "Failed", msg);
        if self.schedule_reconnect(msg) {
            return;
        }
        self.failure = Some(msg.to_string());
        self.show_error(el, heading, msg);
    }

    /// Ask the server for a desktop of the window's size once `delay` has passed without
    /// another request (the window is still being dragged).
    pub(super) fn queue_desktop_resize(&mut self, size: PhysicalSize<u32>, delay: Duration) {
        let width = (size.width.min(MAX_DESKTOP_SIDE) & !1) as u16; // width must be even
        let height = size
            .height
            .saturating_sub(self.header_h() as u32)
            .min(MAX_DESKTOP_SIDE) as u16;
        self.session.pending_resize = Some((Instant::now() + delay, width, height));
    }

    /// The visible session's connection dropped with `msg`. If it had been connected (or is
    /// already being reconnected) and the cause is not a rejected sign-in, try again after a
    /// growing pause instead of showing the error. Returns false when giving up.
    pub(super) fn schedule_reconnect(&mut self, msg: &str) -> bool {
        if !(self.session.connected_logged || self.session.retry > 0) || !reconnectable(msg) {
            return false;
        }
        let Some(delay) = RECONNECT_DELAYS.get(self.session.retry as usize).copied() else {
            return false;
        };
        self.session.retry += 1;
        self.session.frame = None;
        self.session.frozen = None;
        self.session.modal = None;
        self.session.stage = format!(
            "Connection lost. Reconnecting in {delay} s (attempt {} of {})",
            self.session.retry,
            RECONNECT_DELAYS.len()
        );
        self.session.stage_at = Instant::now();
        self.log_connection(
            Level::Warn,
            "Reconnecting",
            &format!("attempt {} in {delay} s", self.session.retry),
        );
        let (proxy, id) = (self.proxy.clone(), self.session.id);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(delay));
            let _ = proxy.send_event(UserEvent::Reconnect(id));
        });
        self.sync_tabs();
        self.redraw();
        true
    }

    /// Start a new engine for the visible session (same id, same settings).
    /// The menu's image quality choice `i` (see [`crate::ui::QUALITY_CHOICES`]): connection
    /// speed and picture mode are agreed when connecting, so the session reconnects with the
    /// new setting (this session only; the saved connection keeps its own).
    pub(super) fn apply_quality(&mut self, el: &ActiveEventLoop, i: u8) {
        let Some(old) = self.session.spec.clone() else {
            return;
        };
        let mut spec = (*old).clone();
        match i {
            0 => spec.speed = Speed::Lan,
            1 => spec.speed = Speed::Balanced,
            2 => spec.speed = Speed::Slow,
            3 => spec.optimize = Optimize::Auto,
            4 => spec.optimize = Optimize::Text,
            5 => spec.optimize = Optimize::Motion,
            _ => return,
        }
        if spec.speed == old.speed && spec.optimize == old.optimize {
            return;
        }
        let label = quality_label(&spec);
        self.session.live.quality.clone_from(&label);
        self.session.spec = Some(std::sync::Arc::new(spec));
        self.log_connection(Level::Info, "Step", &format!("Image quality: {label}"));
        // reconnect at once through the usual path; the toast replaces "Reconnected"
        self.session.retry = self.session.retry.max(1);
        self.session.reconnect_note = Some(format!("Image quality: {label}"));
        self.reconnect_now(el);
        self.session.stage = format!("Applying image quality: {label}");
        self.show_toast(format!("Applying image quality: {label}…"));
    }

    pub(super) fn reconnect_now(&mut self, el: &ActiveEventLoop) {
        let Some(spec) = self.session.spec.clone().filter(|_| self.session.retry > 0) else {
            return;
        };
        self.session.stage = "Reconnecting".into();
        self.session.stage_at = Instant::now();
        let started = match crate::session::start(self.session.id, &spec, self.proxy.clone()) {
            Ok(started) => started,
            Err(e) => {
                let msg = format!("cannot reconnect: {e:#}");
                if !self.schedule_reconnect(&msg) {
                    self.failure = Some(msg.clone());
                    self.show_error(el, "Connection lost", &msg);
                }
                return;
            }
        };
        // the old engine is told to stop; whatever it still reports is no longer ours
        if let Some(old) = self.session.engine_current.replace(started.current) {
            old.store(false, Ordering::Relaxed);
        }
        let _ = self.session.input_tx.send(RdpInputEvent::Close);
        self.session.input_tx = started.input_tx;
        self.session.db = Database::new();
        self.session.clipboard = started.clip;
        started
            .clip_active
            .store(self.clip_sync && !self.bg, Ordering::Relaxed);
        self.session.clip_active = Some(started.clip_active);
        self.session
            .live
            .reset_counters(started.traffic, started.rtt);
        self.redraw();
    }

    /// Write `event` for the visible session to the connection log.
    pub(super) fn log_connection(&self, level: Level, event: &str, detail: &str) {
        nexdesk_core::logs::connection(
            level,
            event,
            &self.session.log_profile,
            &self.toolbar.title,
            &self.session.log_user,
            detail,
        );
    }
}

/// A dropped connection worth retrying: not a rejected sign-in or a session taken over by
/// someone else (retrying those would only lock the account or kick the other person out).
fn reconnectable(msg: &str) -> bool {
    let msg = msg.to_ascii_lowercase();
    !PERMANENT_FAILURES.iter().any(|k| msg.contains(k))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_drops_are_retried() {
        assert!(reconnectable("session error: connection reset by peer"));
        assert!(reconnectable("cannot reconnect: timed out"));
    }

    #[test]
    fn rejected_sign_ins_and_takeovers_are_not_retried() {
        assert!(!reconnectable("CredSSP: the logon attempt failed"));
        assert!(!reconnectable("STATUS 0xC000006D"));
        assert!(!reconnectable("Another user connected to the session"));
        assert!(!reconnectable("certificate changed"));
    }
}
