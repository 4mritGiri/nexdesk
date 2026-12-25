//! Per-session state: everything one remote connection needs while it is open, on screen or
//! not.
//!
//! The visible session is [`App::session`](super::App); the other tabs are [`Parked`]. A tab
//! change swaps the two, so adding a field here keeps it per-session with no extra code.

use std::{
    path::PathBuf,
    sync::{atomic::AtomicBool, mpsc::Sender, Arc},
    time::Instant,
};

use ironrdp_client::rdp::RdpInputEvent;
use ironrdp_input::Database;
use nexdesk_clipboard::ClipboardHandle;
use tokio::sync::mpsc::UnboundedSender;
use winit::window::{Cursor, CursorIcon};

use crate::{
    ipc::Spec,
    session::Started,
    ui::{Modal, TabState},
};

use super::live::Live;

/// A remote picture in 0RGB pixels, `w * h` long.
#[derive(Clone)]
pub(super) struct Frame {
    pub(super) buf: Vec<u32>,
    pub(super) w: u32,
    pub(super) h: u32,
}

/// The state of one session.
pub(super) struct Session {
    /// Tab id (0 for the placeholder before the first session starts).
    pub(super) id: u64,
    /// Input for the protocol engine.
    pub(super) input_tx: UnboundedSender<RdpInputEvent>,
    /// Keys and buttons held on the remote side, so they can all be released.
    pub(super) db: Database,
    /// The newest remote picture.
    pub(super) frame: Option<Frame>,
    /// Copy of the picture taken when the view was paused.
    pub(super) frozen: Option<Frame>,
    /// Top-left of the visible part in 1:1 mode.
    pub(super) pan: (u32, u32),
    /// Next edge-scroll step in 1:1 mode.
    pub(super) pan_tick: Option<Instant>,
    /// Debounced desktop resize for the server: (deadline, width, height).
    pub(super) pending_resize: Option<(Instant, u16, u16)>,
    /// The remote desktop follows the window size.
    pub(super) dynamic_resize: bool,
    pub(super) modal: Option<Modal>,
    pub(super) clipboard: Option<ClipboardHandle>,
    /// Paste dropped files on the remote right away (else they are only offered).
    pub(super) drop_paste: bool,
    /// Files dropped on the window, handed over together once the drop settles.
    pub(super) drop_batch: Vec<PathBuf>,
    pub(super) drop_deadline: Option<Instant>,
    /// When to press Ctrl+V on the remote after a drop.
    pub(super) paste_at: Option<Instant>,
    pub(super) log_profile: String,
    pub(super) log_user: String,
    /// The first picture arrived and "Connected" was logged.
    pub(super) connected_logged: bool,
    pub(super) server_cursor: Cursor,
    pub(super) server_cursor_hidden: bool,
    /// Tells the process that handed this session over how it ended.
    pub(super) end: Option<Sender<Result<(), String>>>,
    /// Whether this session's clipboard forwards local changes to its server.
    pub(super) clip_active: Option<Arc<AtomicBool>>,
    /// The session ended with an error.
    pub(super) failed: bool,
    /// What the connection attempt is doing right now, shown instead of a bare "Connecting...".
    pub(super) stage: String,
    pub(super) stage_at: Instant,
    pub(super) live: Live,
    /// What the session was started with, to reconnect after a dropped connection.
    pub(super) spec: Option<Arc<Spec>>,
    /// Reconnect attempt in progress (0 = none).
    pub(super) retry: u32,
    /// Toast to show instead of "Reconnected" (a reconnect the user asked for)
    pub(super) reconnect_note: Option<String>,
    /// "Still the current engine" flag of the running protocol engine (see `Started`).
    pub(super) engine_current: Option<Arc<std::sync::atomic::AtomicBool>>,
    /// Frame-rate limit (0 = none).
    pub(super) max_fps: u8,
}

impl Session {
    /// The stand-in shown before the first session starts.
    pub(super) fn placeholder() -> Self {
        let (input_tx, _) = tokio::sync::mpsc::unbounded_channel();
        Self::idle(0, input_tx)
    }

    /// The state of a session the protocol engine has just started for `spec`.
    pub(super) fn started(
        id: u64,
        spec: &Spec,
        started: Started,
        end: Option<Sender<Result<(), String>>>,
    ) -> Self {
        Self {
            // a resize would fold a desktop spread over several screens into one
            dynamic_resize: spec.dynamic_resize && spec.monitors.is_empty(),
            clipboard: started.clip,
            drop_paste: spec.drop_paste,
            log_profile: spec.profile.clone(),
            log_user: spec.user.clone(),
            end,
            clip_active: Some(started.clip_active),
            engine_current: Some(started.current),
            live: Live::new(spec, started.traffic, started.rtt),
            spec: Some(Arc::new(spec.clone())),
            max_fps: spec.max_fps,
            ..Self::idle(id, started.input_tx)
        }
    }

    fn idle(id: u64, input_tx: UnboundedSender<RdpInputEvent>) -> Self {
        Self {
            id,
            input_tx,
            db: Database::new(),
            frame: None,
            frozen: None,
            pan: (0, 0),
            pan_tick: None,
            pending_resize: None,
            dynamic_resize: false,
            modal: None,
            clipboard: None,
            drop_paste: true,
            drop_batch: Vec::new(),
            drop_deadline: None,
            paste_at: None,
            log_profile: String::new(),
            log_user: String::new(),
            connected_logged: false,
            server_cursor: Cursor::Icon(CursorIcon::Default),
            server_cursor_hidden: false,
            end: None,
            clip_active: None,
            failed: false,
            stage: String::new(),
            stage_at: Instant::now(),
            live: Live::default(),
            spec: None,
            retry: 0,
            reconnect_note: None,
            engine_current: None,
            max_fps: 0,
        }
    }

    /// The picture currently shown (the frozen copy while paused).
    pub(super) fn shown(&self) -> Option<&Frame> {
        self.frozen.as_ref().or(self.frame.as_ref())
    }

    /// The tab's status dot.
    pub(super) fn tab_state(&self, paused: bool) -> TabState {
        tab_state(self.failed, paused, self.frame.is_some())
    }
}

/// A session tab that is not on screen, with the toolbar state that belongs to it (the visible
/// session keeps these in the toolbar itself).
pub(super) struct Parked {
    pub(super) session: Session,
    pub(super) paused: bool,
    pub(super) actual: bool,
    pub(super) title: String,
}

impl Parked {
    /// An empty slot to swap a window's only session into.
    pub(super) fn placeholder() -> Self {
        Self {
            session: Session::placeholder(),
            paused: false,
            actual: false,
            title: String::new(),
        }
    }
}

fn tab_state(failed: bool, paused: bool, has_frame: bool) -> TabState {
    if failed {
        TabState::Failed
    } else if paused {
        TabState::Paused
    } else if has_frame {
        TabState::Live
    } else {
        TabState::Connecting
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_state_prefers_failure_then_pause() {
        assert!(matches!(tab_state(true, true, true), TabState::Failed));
        assert!(matches!(tab_state(false, true, true), TabState::Paused));
        assert!(matches!(tab_state(false, false, true), TabState::Live));
        assert!(matches!(
            tab_state(false, false, false),
            TabState::Connecting
        ));
    }

    #[test]
    fn the_placeholder_is_an_idle_session() {
        let s = Session::placeholder();
        assert_eq!(s.id, 0);
        assert!(s.shown().is_none());
        assert!(s.drop_paste);
        assert!(s.spec.is_none());
    }
}
