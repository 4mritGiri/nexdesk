//! winit application: draws the remote framebuffer with softbuffer and
//! translates window events into RDP fast-path input.
use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::chrome::{self, PanelHit};
use crate::ipc::Spec;
use crate::tls::CertInfo;
use crate::ui::{self, BarHit, Canvas, Modal, ModalHit, Stats, TabInfo, TabState, Toast, Toolbar};
use ironrdp_client::rdp::{RdpInputEvent, RdpOutputEvent, Traffic};
use ironrdp_input::{
    Database, MouseButton as RdpButton, MousePosition, Operation, Scancode, WheelRotations,
};
use nexdesk_clipboard::ClipboardHandle;
use nexdesk_core::scale::{Actual, Fit, View};
use std::path::PathBuf;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::mpsc::Sender;
use tokio::sync::mpsc::UnboundedSender;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoopProxy};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{
    Cursor, CursorIcon, CustomCursor, Fullscreen, ResizeDirection, Window, WindowId,
};

use crate::grab::KeyboardGrab;
use crate::keymap;

pub enum UserEvent {
    /// Output of session `id`.
    Rdp(u64, RdpOutputEvent),
    /// The TLS verifier of session `id` needs the user to decide about an unknown/changed certificate.
    CertPrompt(u64, CertInfo, Sender<bool>),
    /// A short message for the toast (sent by background jobs such as the screenshot saver).
    Toast(String),
    /// Another nexdesk-rdp process hands over a connection to open as a new tab.
    NewSession {
        spec: Spec,
        ack: Sender<Result<u64, String>>,
        end: Sender<Result<(), String>>,
    },
    /// The process that handed over session `id` went away: close its tab.
    CloseSession(u64),
    /// Files chosen in the "Send files" picker for session `id`.
    PickedFiles(u64, Vec<PathBuf>),
    /// The manager's Focus button: show the tab of this connection (reply: found or not).
    FocusProfile(String, Sender<bool>),
    /// Time for the next reconnect attempt of session `id` (after a dropped connection).
    Reconnect(u64),
    /// Session `id` could not start outside the protocol engine (e.g. its SSH tunnel failed).
    SessionError(u64, String),
}

/// Per-session live data for the bar, the security card and the transfer panel.
struct Live {
    traffic: Option<Arc<Traffic>>,
    rtt: Option<Arc<AtomicU32>>,
    frames: u32,
    last: (u64, u64),
    sample_at: Instant,
    stats: Option<Stats>,
    host: String,
    secure: bool,
    /// Card text, e.g. "Encrypted · TLS · NLA required".
    security_line: String,
    /// Menu text, e.g. "TLS · NLA".
    security_short: String,
    quality: String,
    /// Show the security card until then.
    card_until: Option<Instant>,
    /// Newest transfer already seen (a newer running one opens the panel).
    seen_transfer: u64,
    /// Transfers running at the last tick (for the "finished" message).
    was_running: Vec<u64>,
    /// Preview sequence number published for the manager's Sessions screen.
    seq: u64,
}

impl Default for Live {
    fn default() -> Self {
        Self {
            traffic: None,
            rtt: None,
            frames: 0,
            last: (0, 0),
            sample_at: Instant::now(),
            stats: None,
            host: String::new(),
            secure: false,
            security_line: String::new(),
            security_short: String::new(),
            quality: String::new(),
            card_until: None,
            seen_transfer: 0,
            was_running: Vec::new(),
            seq: 0,
        }
    }
}

impl Live {
    fn new(spec: &Spec, traffic: Arc<Traffic>, rtt: Arc<AtomicU32>) -> Self {
        let secure = spec.tls != crate::tls::Policy::Insecure;
        let nla = spec.require_nla || spec.zero_trust;
        let (line, short) = if !secure {
            (
                "Encrypted (TLS) · certificate NOT verified".to_string(),
                "Unverified".to_string(),
            )
        } else if nla {
            (
                "Encrypted · TLS · NLA required".to_string(),
                "TLS · NLA".to_string(),
            )
        } else {
            (
                "Encrypted · TLS · certificate verified".to_string(),
                "TLS".to_string(),
            )
        };
        Self {
            traffic: Some(traffic),
            rtt: Some(rtt),
            host: spec.host.clone(),
            secure,
            security_line: if spec.zero_trust {
                format!("{line} · zero trust")
            } else {
                line
            },
            security_short: short,
            quality: spec.speed.label().to_string(),
            ..Self::default()
        }
    }

    /// Recompute the stats chip from the counters (called about once a second).
    fn sample(&mut self, now: Instant) {
        let dt = now.duration_since(self.sample_at).as_secs_f64().max(0.001);
        let (rx, tx) = self.traffic.as_ref().map_or((0, 0), |t| {
            (t.rx.load(Ordering::Relaxed), t.tx.load(Ordering::Relaxed))
        });
        let rtt = self
            .rtt
            .as_ref()
            .map(|r| r.load(Ordering::Relaxed))
            .filter(|ms| *ms != u32::MAX);
        self.stats = Some(Stats {
            down_bps: rx.saturating_sub(self.last.0) as f64 / dt,
            up_bps: tx.saturating_sub(self.last.1) as f64 / dt,
            fps: (f64::from(self.frames) / dt).round() as u32,
            rtt_ms: rtt,
        });
        self.last = (rx, tx);
        self.frames = 0;
        self.sample_at = now;
    }
}

pub struct Options {
    /// Use the system title bar instead of NexDesk's own header bar.
    pub native_frame: bool,
    /// Lets background threads post events back to the window.
    pub proxy: EventLoopProxy<UserEvent>,
}

struct Frame {
    buf: Vec<u32>,
    w: u32,
    h: u32,
}

/// State of a session tab that is not on screen. The visible session lives directly in `App`
/// (so the drawing and input code stays simple) and is swapped with one of these on tab change.
struct Parked {
    id: u64,
    input_tx: UnboundedSender<RdpInputEvent>,
    db: Database,
    frame: Option<Frame>,
    frozen: Option<Frame>,
    pan: (u32, u32),
    pan_tick: Option<Instant>,
    pending_resize: Option<(Instant, u16, u16)>,
    dynamic_resize: bool,
    modal: Option<Modal>,
    clipboard: Option<ClipboardHandle>,
    drop_paste: bool,
    drop_batch: Vec<PathBuf>,
    drop_deadline: Option<Instant>,
    paste_at: Option<Instant>,
    log_profile: String,
    log_user: String,
    connected_logged: bool,
    server_cursor: Cursor,
    server_cursor_hidden: bool,
    paused: bool,
    actual: bool,
    title: String,
    end: Option<Sender<Result<(), String>>>,
    clip_active: Option<Arc<AtomicBool>>,
    failed: bool,
    stage: String,
    stage_at: Instant,
    live: Live,
    spec: Option<Arc<Spec>>,
    retry: u32,
    max_fps: u8,
}

pub struct App {
    initial_size: (u32, u32),
    dynamic_resize: bool,
    input_tx: UnboundedSender<RdpInputEvent>,
    db: Database,
    window: Option<Arc<Window>>,
    context: Option<softbuffer::Context<Arc<Window>>>,
    surface: Option<softbuffer::Surface<Arc<Window>, Arc<Window>>>,
    frame: Option<Frame>,
    /// Copy of the picture taken when the view was paused.
    frozen: Option<Frame>,
    /// Top-left of the visible part in 1:1 mode.
    pan: (u32, u32),
    pan_tick: Option<Instant>,
    cursor_in: bool,
    proxy: EventLoopProxy<UserEvent>,
    pending_resize: Option<(Instant, u16, u16)>,
    start_fullscreen: bool,
    capture_keys: bool,
    focused: bool,
    grab: KeyboardGrab,
    toolbar: Toolbar,
    bar_was_visible: bool,
    modal: Option<Modal>,
    toast: Option<Toast>,
    cursor: (f64, f64),
    clipboard: Option<ClipboardHandle>,
    drop_paste: bool,
    drop_batch: Vec<PathBuf>,
    drop_deadline: Option<Instant>,
    paste_at: Option<Instant>,
    native_frame: bool,
    log_profile: String,
    log_user: String,
    connected_logged: bool,
    server_cursor: Cursor,
    server_cursor_hidden: bool,
    cursor_overridden: bool,
    last_header_click: Option<Instant>,
    /// Set when the session ended abnormally; `main` turns this into an error exit.
    pub failure: Option<String>,

    // ---- tabs
    cur_id: u64,
    next_id: u64,
    /// Tab order (includes the visible session).
    order: Vec<u64>,
    parked: Vec<Parked>,
    /// True while a background tab's event is being handled (no window side effects then).
    bg: bool,
    /// Tab to go back to when the session being handled in the background closes.
    return_to: Option<u64>,
    end: Option<Sender<Result<(), String>>>,
    clip_active: Option<Arc<AtomicBool>>,
    failed: bool,
    /// What the connection attempt is doing right now, shown instead of a bare "Connecting...".
    stage: String,
    stage_at: Instant,
    first: Option<Spec>,
    close_all_rx: Option<Receiver<bool>>,
    live: Live,
    /// File transfer panel (bottom right).
    files_open: bool,
    files_scroll: i32,
    files_hover: PanelHit,
    card_close_hot: bool,
    /// Forward local clipboard changes to the remote (menu: Sync clipboard).
    clip_sync: bool,
    /// A press closed the menu or hit an overlay card: its release is not for the remote.
    swallow_release: bool,
    /// Next time the live stats and previews are written for the manager.
    publish_at: Instant,
    /// What the visible session was started with, to reconnect after a dropped connection.
    spec: Option<Arc<Spec>>,
    /// Reconnect attempt in progress (0 = none).
    retry: u32,
    /// Frame-rate limit of the visible session (0 = none).
    max_fps: u8,
    /// Last time a new remote picture was drawn, and when the next one is due (FPS limit).
    last_present: Instant,
    present_due: Option<Instant>,
}

impl App {
    pub fn new(o: Options, first: Spec) -> Self {
        let (placeholder, _) = tokio::sync::mpsc::unbounded_channel();
        Self {
            // The size this connection's window was last left at, else the desktop size.
            initial_size: nexdesk_core::winsize::load(&first.profile)
                .map_or((u32::from(first.width), u32::from(first.height)), |g| {
                    (g.width, g.height)
                }),
            dynamic_resize: false,
            input_tx: placeholder,
            db: Database::new(),
            window: None,
            context: None,
            surface: None,
            frame: None,
            frozen: None,
            pan: (0, 0),
            pan_tick: None,
            cursor_in: false,
            proxy: o.proxy,
            pending_resize: None,
            start_fullscreen: first.fullscreen,
            capture_keys: first.capture_keys,
            focused: false,
            grab: KeyboardGrab::new(),
            toolbar: {
                let mut t = Toolbar::new(String::new());
                t.load_place(); // where the user last left the full-screen bar
                t
            },
            bar_was_visible: false,
            modal: None,
            toast: None,
            cursor: (0.0, 0.0),
            clipboard: None,
            drop_paste: true,
            drop_batch: Vec::new(),
            drop_deadline: None,
            paste_at: None,
            native_frame: o.native_frame,
            log_profile: String::new(),
            log_user: String::new(),
            connected_logged: false,
            server_cursor: Cursor::Icon(CursorIcon::Default),
            server_cursor_hidden: false,
            cursor_overridden: false,
            last_header_click: None,
            failure: None,
            cur_id: 0,
            next_id: 1,
            order: Vec::new(),
            parked: Vec::new(),
            bg: false,
            return_to: None,
            end: None,
            clip_active: None,
            failed: false,
            stage: String::new(),
            stage_at: Instant::now(),
            first: Some(first),
            close_all_rx: None,
            live: Live::default(),
            files_open: false,
            files_scroll: 0,
            files_hover: PanelHit::None,
            card_close_hot: false,
            clip_sync: true,
            swallow_release: false,
            publish_at: Instant::now(),
            spec: None,
            retry: 0,
            max_fps: 0,
            last_present: Instant::now(),
            present_due: None,
        }
    }

    // ------------------------------------------------------------------ tabs

    /// Exchange the visible session's state with a parked one.
    fn swap_with(&mut self, p: &mut Parked) {
        use std::mem::swap;
        swap(&mut self.cur_id, &mut p.id);
        swap(&mut self.input_tx, &mut p.input_tx);
        swap(&mut self.db, &mut p.db);
        swap(&mut self.frame, &mut p.frame);
        swap(&mut self.frozen, &mut p.frozen);
        swap(&mut self.pan, &mut p.pan);
        swap(&mut self.pan_tick, &mut p.pan_tick);
        swap(&mut self.pending_resize, &mut p.pending_resize);
        swap(&mut self.dynamic_resize, &mut p.dynamic_resize);
        swap(&mut self.modal, &mut p.modal);
        swap(&mut self.clipboard, &mut p.clipboard);
        swap(&mut self.drop_paste, &mut p.drop_paste);
        swap(&mut self.drop_batch, &mut p.drop_batch);
        swap(&mut self.drop_deadline, &mut p.drop_deadline);
        swap(&mut self.paste_at, &mut p.paste_at);
        swap(&mut self.log_profile, &mut p.log_profile);
        swap(&mut self.log_user, &mut p.log_user);
        swap(&mut self.connected_logged, &mut p.connected_logged);
        swap(&mut self.server_cursor, &mut p.server_cursor);
        swap(&mut self.server_cursor_hidden, &mut p.server_cursor_hidden);
        swap(&mut self.toolbar.paused, &mut p.paused);
        swap(&mut self.toolbar.actual, &mut p.actual);
        swap(&mut self.toolbar.title, &mut p.title);
        swap(&mut self.end, &mut p.end);
        swap(&mut self.clip_active, &mut p.clip_active);
        swap(&mut self.failed, &mut p.failed);
        swap(&mut self.stage, &mut p.stage);
        swap(&mut self.stage_at, &mut p.stage_at);
        swap(&mut self.live, &mut p.live);
        swap(&mut self.spec, &mut p.spec);
        swap(&mut self.retry, &mut p.retry);
        swap(&mut self.max_fps, &mut p.max_fps);
        self.present_due = None;
        self.files_scroll = 0;
        // Only the visible tab forwards local clipboard changes to its server (if sync is on).
        if let Some(a) = &p.clip_active {
            a.store(false, Ordering::Relaxed);
        }
        if let Some(a) = &self.clip_active {
            a.store(self.clip_sync, Ordering::Relaxed);
        }
    }

    fn has_session(&self, id: u64) -> bool {
        self.order.contains(&id)
    }

    /// Make session `id` the visible one without any window side effects.
    fn swap_in(&mut self, id: u64) {
        if id == self.cur_id {
            return;
        }
        if let Some(i) = self.parked.iter().position(|p| p.id == id) {
            let mut p = self.parked.swap_remove(i);
            self.swap_with(&mut p);
            self.parked.push(p);
        }
    }

    /// User-visible tab switch.
    fn switch_to(&mut self, id: u64) {
        if id == self.cur_id || !self.has_session(id) {
            return;
        }
        self.release_all_keys();
        self.swap_in(id);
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

    fn sync_tabs(&mut self) {
        let mut tabs = Vec::with_capacity(self.order.len());
        for id in &self.order {
            if *id == self.cur_id {
                tabs.push(TabInfo {
                    title: self.toolbar.title.clone(),
                    active: true,
                    state: Self::tab_state(self.failed, self.toolbar.paused, self.frame.is_some()),
                    secure: self.live.secure,
                });
            } else if let Some(p) = self.parked.iter().find(|p| p.id == *id) {
                tabs.push(TabInfo {
                    title: p.title.clone(),
                    active: false,
                    state: Self::tab_state(p.failed, p.paused, p.frame.is_some()),
                    secure: p.live.secure,
                });
            }
        }
        self.toolbar.tabs = tabs;
    }

    /// Open a new session as a tab. Returns its id.
    fn add_session(
        &mut self,
        spec: &Spec,
        end: Option<Sender<Result<(), String>>>,
    ) -> Result<u64, String> {
        let id = self.next_id;
        let started =
            crate::session::start(id, spec, self.proxy.clone()).map_err(|e| format!("{e:#}"))?;
        self.next_id += 1;
        let mut p = Parked {
            id,
            input_tx: started.input_tx,
            db: Database::new(),
            frame: None,
            frozen: None,
            pan: (0, 0),
            pan_tick: None,
            pending_resize: None,
            dynamic_resize: spec.dynamic_resize,
            modal: None,
            clipboard: started.clip,
            drop_paste: spec.drop_paste,
            drop_batch: Vec::new(),
            drop_deadline: None,
            paste_at: None,
            log_profile: spec.profile.clone(),
            log_user: spec.user.clone(),
            connected_logged: false,
            server_cursor: Cursor::Icon(CursorIcon::Default),
            server_cursor_hidden: false,
            paused: false,
            actual: false,
            title: spec.profile.clone(),
            end,
            clip_active: Some(started.clip_active),
            failed: false,
            stage: String::new(),
            stage_at: Instant::now(),
            live: Live::new(spec, started.traffic, started.rtt),
            spec: Some(Arc::new(spec.clone())),
            retry: 0,
            max_fps: spec.max_fps,
        };
        if self.order.is_empty() {
            self.swap_with(&mut p); // p now holds the empty placeholder; dropped
        } else {
            self.release_all_keys();
            self.parked.push(p);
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

    /// Close the visible session. Goes to `prefer` if given and still open, else a neighbour.
    /// When it was the last one the window closes.
    fn close_current(&mut self, el: &ActiveEventLoop, prefer: Option<u64>) {
        let id = self.cur_id;
        self.remember_geometry();
        nexdesk_core::live::remove(&self.log_profile);
        if let Some(m) = self.modal.take() {
            if let Some(r) = m.reply {
                let _ = r.send(false);
            }
        }
        let _ = self.input_tx.send(RdpInputEvent::Close);
        if let Some(end) = self.end.take() {
            let _ = end.send(if self.failed {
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
        match next {
            None => {
                self.cur_id = 0;
                self.toolbar.tabs.clear();
                el.exit();
            }
            Some(n) => {
                if let Some(i) = self.parked.iter().position(|p| p.id == n) {
                    let mut p = self.parked.swap_remove(i);
                    self.swap_with(&mut p); // p now holds the closed session; dropped here
                }
                self.cursor_overridden = false;
                self.apply_server_cursor();
                self.update_window_title();
                self.sync_tabs();
                self.redraw();
            }
        }
    }

    /// Close any tab (visible or not) by id.
    fn close_tab(&mut self, el: &ActiveEventLoop, id: u64) {
        if !self.has_session(id) {
            return;
        }
        let back = if id == self.cur_id {
            None
        } else {
            Some(self.cur_id)
        };
        if id != self.cur_id {
            self.release_all_keys();
            self.swap_in(id);
        }
        nexdesk_core::logs::connection(
            nexdesk_core::logs::Level::Info,
            "Disconnected",
            &self.log_profile,
            &self.toolbar.title,
            &self.log_user,
            "closed by user",
        );
        self.close_current(el, back);
    }

    /// Close every session and the window.
    fn close_all(&mut self, el: &ActiveEventLoop) {
        while !self.order.is_empty() {
            let id = self.cur_id;
            nexdesk_core::logs::connection(
                nexdesk_core::logs::Level::Info,
                "Disconnected",
                &self.log_profile,
                &self.toolbar.title,
                &self.log_user,
                "closed by user",
            );
            // The last one calls el.exit(); the others hop to a neighbour first.
            self.close_current(el, None);
            if self.cur_id == id {
                break;
            }
        }
        el.exit();
    }

    /// Ask before closing a window that has several sessions.
    fn request_close_window(&mut self, el: &ActiveEventLoop) {
        if self.order.len() <= 1 {
            self.close_all(el);
            return;
        }
        if self.close_all_rx.is_some() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.close_all_rx = Some(rx);
        self.modal = Some(Modal {
            heading: "Close all sessions?".into(),
            lines: vec![
                (
                    format!(
                        "{} remote sessions are open in this window.",
                        self.order.len()
                    ),
                    ui::FG,
                ),
                (
                    "Closing the window disconnects all of them.".into(),
                    ui::DIM,
                ),
            ],
            accent: ui::WARN,
            accept: Some("Close all".into()),
            reject: "Keep open".into(),
            reply: Some(tx),
        });
        self.redraw();
    }

    /// Run `f` for session `id`, which may be a background tab.
    fn with_session(
        &mut self,
        el: &ActiveEventLoop,
        id: u64,
        f: impl FnOnce(&mut Self, &ActiveEventLoop),
    ) {
        if !self.has_session(id) {
            return; // late event of a tab that is already closed
        }
        if id == self.cur_id {
            f(self, el);
            return;
        }
        let prev = self.cur_id;
        self.swap_in(id);
        self.bg = true;
        self.return_to = Some(prev);
        f(self, el);
        self.bg = false;
        self.return_to = None;
        if self.cur_id != prev && self.has_session(prev) {
            self.swap_in(prev);
        }
        self.sync_tabs();
        self.redraw();
    }

    fn send_ops(&mut self, ops: impl IntoIterator<Item = Operation>) {
        let events = self.db.apply(ops);
        if !events.is_empty() {
            let _ = self.input_tx.send(RdpInputEvent::FastPath(events));
        }
    }

    fn release_all_keys(&mut self) {
        let events = self.db.release_all();
        if !events.is_empty() {
            let _ = self.input_tx.send(RdpInputEvent::FastPath(events));
        }
    }

    fn is_fullscreen(&self) -> bool {
        self.window
            .as_ref()
            .map(|w| w.fullscreen().is_some())
            .unwrap_or(false)
    }

    /// Capture Super / Alt+Tab etc. only while full screen and focused (mstsc's default).
    fn sync_grab(&mut self) {
        let want = self.capture_keys && self.focused && self.is_fullscreen();
        if let Some(w) = self.window.clone() {
            self.grab.set(&w, want);
        }
    }

    fn toggle_fullscreen(&mut self) {
        // Release keys first so Ctrl/Alt are not left "held" on the remote side.
        self.release_all_keys();
        if let Some(w) = &self.window {
            let next = if w.fullscreen().is_some() {
                None
            } else {
                Some(Fullscreen::Borderless(None))
            };
            w.set_fullscreen(next);
        }
        self.sync_grab();
    }

    /// The picture currently shown (frozen copy while paused).
    fn shown(&self) -> Option<&Frame> {
        self.frozen.as_ref().or(self.frame.as_ref())
    }

    fn view(&self) -> Option<View> {
        let s = self.window.as_ref()?.inner_size();
        let (w, h) = (s.width, s.height.saturating_sub(self.header_h() as u32));
        let f = self.shown()?;
        if self.toolbar.actual {
            Actual::new(f.w, f.h, w, h, self.pan.0, self.pan.1).map(View::Actual)
        } else {
            Fit::new(f.w, f.h, w, h).map(View::Fit)
        }
    }

    /// Direction (-1/0/1 per axis) the 1:1 view should scroll because the pointer is at a window edge.
    fn edge_dir(&self) -> (i64, i64) {
        let (Some(w), Some(View::Actual(a))) = (self.window.as_ref(), self.view()) else {
            return (0, 0);
        };
        if !self.cursor_in
            || self.toolbar.paused
            || self.modal.is_some()
            || self.bar_hit() != BarHit::None
        {
            return (0, 0);
        }
        let s = w.inner_size();
        let (aw, ah) = (
            f64::from(s.width),
            f64::from(s.height) - f64::from(self.header_h()),
        );
        let (x, y) = (self.cursor.0, self.cursor.1 - f64::from(self.header_h()));
        if y < 0.0 || self.resize_edge().is_some() {
            return (0, 0);
        }
        let e = 18.0 * f64::from(self.ui_scale());
        let (mx, my) = a.max_pan();
        let dx = if mx > 0 && x < e {
            -1
        } else if mx > 0 && x >= aw - e {
            1
        } else {
            0
        };
        let dy = if my > 0 && y < e {
            -1
        } else if my > 0 && y >= ah - e {
            1
        } else {
            0
        };
        (dx, dy)
    }

    /// Scroll the 1:1 view one step; returns whether it moved.
    fn pan_step(&mut self, dx: i64, dy: i64) -> bool {
        let Some(View::Actual(a)) = self.view() else {
            return false;
        };
        let (mx, my) = a.max_pan();
        let step = 24 * i64::from(self.ui_scale());
        let nx = (i64::from(self.pan.0) + dx * step).clamp(0, i64::from(mx)) as u32;
        let ny = (i64::from(self.pan.1) + dy * step).clamp(0, i64::from(my)) as u32;
        let moved = (nx, ny) != self.pan;
        self.pan = (nx, ny);
        moved
    }

    fn set_paused(&mut self, on: bool) {
        if on == self.toolbar.paused {
            return;
        }
        self.release_all_keys();
        self.toolbar.paused = on;
        self.frozen = if on {
            self.frame.as_ref().map(|f| Frame {
                buf: f.buf.clone(),
                w: f.w,
                h: f.h,
            })
        } else {
            None
        };
        self.show_toast(if on {
            "View paused: input is not sent"
        } else {
            "Resumed"
        });
    }

    fn send_cad(&mut self) {
        if self.toolbar.paused {
            self.show_toast("Resume first to send Ctrl+Alt+Del");
            return;
        }
        self.release_all_keys();
        let (ctrl, alt, del) = (
            Scancode::from_u16(0x1D),
            Scancode::from_u16(0x38),
            Scancode::from_u16(0xE053),
        );
        self.send_ops([
            Operation::KeyPressed(ctrl),
            Operation::KeyPressed(alt),
            Operation::KeyPressed(del),
            Operation::KeyReleased(del),
            Operation::KeyReleased(alt),
            Operation::KeyReleased(ctrl),
        ]);
        self.show_toast("Sent Ctrl+Alt+Del");
    }

    /// Lock the remote computer: Win+L as scancodes (the local desktop never sees it).
    fn send_win_l(&mut self) {
        if self.toolbar.paused {
            self.show_toast("Resume first to lock the remote computer");
            return;
        }
        self.release_all_keys();
        let (win, l) = (Scancode::from_u16(0xE05B), Scancode::from_u16(0x26));
        self.send_ops([
            Operation::KeyPressed(win),
            Operation::KeyPressed(l),
            Operation::KeyReleased(l),
            Operation::KeyReleased(win),
        ]);
        self.show_toast("Sent Win+L: the remote computer locks");
    }

    fn screenshot(&mut self) {
        let Some(f) = self.shown() else {
            self.show_toast("Nothing to capture yet");
            return;
        };
        let (buf, w, h) = (f.buf.clone(), f.w, f.h);
        let host = self.toolbar.title.clone();
        let proxy = self.proxy.clone();
        let spawned = std::thread::Builder::new()
            .name("screenshot".into())
            .spawn(move || {
                // Copy to the clipboard only; no file is written.
                let _ = &host;
                let msg = match crate::shot::copy(&buf, w, h) {
                    Ok(()) => "Screen copied to clipboard".to_string(),
                    Err(e) => format!("Copy failed: {e}"),
                };
                let _ = proxy.send_event(UserEvent::Toast(msg));
            });
        if spawned.is_err() {
            self.show_toast("Screenshot failed: cannot start worker");
        }
    }

    /// UI scale for overlay widgets (1 on normal screens, 2 on HiDPI).
    fn ui_scale(&self) -> i32 {
        self.window
            .as_ref()
            .map(|w| w.scale_factor().round() as i32)
            .unwrap_or(1)
            .clamp(1, 4)
    }

    fn redraw(&self) {
        if self.bg {
            return;
        }
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    /// Windowed mode with our own header bar (no system title bar).
    fn docked(&self) -> bool {
        !self.native_frame && !self.is_fullscreen()
    }

    /// Height of the docked header in physical pixels (0 when not docked).
    fn header_h(&self) -> i32 {
        if self.docked() {
            40 * self.ui_scale()
        } else {
            0
        }
    }

    fn bar_visible(&self) -> bool {
        self.docked() || (self.is_fullscreen() && self.modal.is_none() && self.toolbar.visible())
    }

    /// Window edge under the pointer, for resizing the undecorated window.
    fn resize_edge(&self) -> Option<ResizeDirection> {
        let w = self.window.as_ref()?;
        if !self.docked() || w.is_maximized() || self.modal.is_some() {
            return None;
        }
        let s = w.inner_size();
        let e = f64::from(6 * self.ui_scale());
        let (x, y) = self.cursor;
        let (l, r) = (x < e, x >= f64::from(s.width) - e);
        let (t, b) = (y < e, y >= f64::from(s.height) - e);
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

    /// Pointer cursor over buttons, resize cursors on edges, otherwise the server's cursor.
    fn update_cursor(&mut self) {
        let hit = self.bar_hit();
        let edge = self.resize_edge();
        let want: Option<CursorIcon> = match (hit, edge) {
            (_, Some(d)) => Some(match d {
                ResizeDirection::North | ResizeDirection::South => CursorIcon::NsResize,
                ResizeDirection::East | ResizeDirection::West => CursorIcon::EwResize,
                ResizeDirection::NorthWest | ResizeDirection::SouthEast => CursorIcon::NwseResize,
                ResizeDirection::NorthEast | ResizeDirection::SouthWest => CursorIcon::NeswResize,
            }),
            _ if self.toolbar.is_dragging() => Some(CursorIcon::Grabbing),
            // the empty part of the floating bar is its drag handle
            (BarHit::Bar, None) if !self.docked() => Some(CursorIcon::Grab),
            (BarHit::Bar, None) => Some(CursorIcon::Default),
            (BarHit::None, None) => None,
            (_, None) => Some(CursorIcon::Pointer), // every button is clickable
        };
        let Some(w) = self.window.clone() else { return };
        match want {
            Some(icon) => {
                w.set_cursor_visible(true);
                w.set_cursor(icon);
                self.cursor_overridden = true;
            }
            None if self.cursor_overridden => {
                self.cursor_overridden = false;
                self.apply_server_cursor();
            }
            None => {}
        }
    }

    fn apply_server_cursor(&self) {
        if self.cursor_overridden || self.bg {
            return;
        }
        if let Some(w) = &self.window {
            if self.server_cursor_hidden {
                w.set_cursor_visible(false);
            } else {
                w.set_cursor_visible(true);
                w.set_cursor(self.server_cursor.clone());
            }
        }
    }

    /// "Send files": pick local files with the desktop's file chooser, then send them like a drop.
    fn pick_files(&mut self) {
        if self.clipboard.is_none() {
            self.show_toast(
                "File transfer is off for this connection (clipboard redirection disabled)",
            );
            return;
        }
        let (id, proxy) = (self.cur_id, self.proxy.clone());
        std::thread::spawn(move || {
            let tries: [(&str, &[&str]); 2] = [
                (
                    "zenity",
                    &[
                        "--file-selection",
                        "--multiple",
                        "--separator=\n",
                        "--title=Send files to the remote computer",
                    ],
                ),
                (
                    "kdialog",
                    &["--getopenfilename", "--multiple", "--separate-output", "."],
                ),
            ];
            for (prog, args) in tries {
                match std::process::Command::new(prog).args(args).output() {
                    Ok(out) => {
                        let paths: Vec<PathBuf> = String::from_utf8_lossy(&out.stdout)
                            .lines()
                            .map(str::trim)
                            .filter(|l| !l.is_empty())
                            .map(PathBuf::from)
                            .filter(|p| p.exists())
                            .collect();
                        let _ = proxy.send_event(UserEvent::PickedFiles(id, paths));
                        return;
                    }
                    Err(_) => continue, // not installed: try the next chooser
                }
            }
            let _ = proxy.send_event(UserEvent::Toast(
                "No file chooser found (install zenity), or drag files onto the window".into(),
            ));
        });
    }

    /// "Download": save the files copied on the remote computer into the Downloads folder.
    fn pull_files(&mut self) {
        let Some(clip) = self.clipboard.clone() else {
            self.show_toast(
                "File transfer is off for this connection (clipboard redirection disabled)",
            );
            return;
        };
        let dir = std::process::Command::new("xdg-user-dir")
            .arg("DOWNLOAD")
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .filter(|d| !d.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Downloads")))
            .unwrap_or_else(std::env::temp_dir);
        if clip.save_remote_files(dir.clone()) {
            self.files_open = true;
            self.show_toast(format!(
                "Fetching the files copied on the remote computer into {}",
                dir.display()
            ));
        } else {
            self.show_toast("The clipboard channel is not ready yet");
        }
    }

    /// Where the remote picture starts (below the docked header).
    fn content_top(&self) -> i32 {
        self.header_h()
    }

    fn card_visible(&self) -> bool {
        self.modal.is_none() && self.live.card_until.is_some_and(|t| t > Instant::now())
    }

    fn transfers(&self) -> Vec<nexdesk_clipboard::Transfer> {
        self.clipboard
            .as_ref()
            .map(|c| c.transfers().snapshot())
            .unwrap_or_default()
    }

    fn panel_geom(&self, n: usize) -> Option<chrome::PanelGeom> {
        let w = self.window.as_ref()?.inner_size();
        Some(chrome::panel_geom(
            w.width as i32,
            w.height as i32,
            self.content_top(),
            n,
            self.ui_scale(),
        ))
    }

    /// Overlay card under the pointer: (on the security card, on its close button, panel part).
    fn overlay_hit(&self) -> (bool, bool, PanelHit) {
        if self.modal.is_some() {
            return (false, false, PanelHit::None);
        }
        let (x, y) = self.cursor;
        let (mut on_card, mut on_close) = (false, false);
        if self.card_visible() {
            let (card, close) =
                chrome::security_geom(self.win_w(), self.content_top(), self.ui_scale());
            on_card = card.contains(x, y);
            on_close = close.contains(x, y);
        }
        let panel = if self.files_open {
            self.panel_geom(self.transfers().len())
                .map_or(PanelHit::None, |g| chrome::panel_hit(&g, x, y))
        } else {
            PanelHit::None
        };
        (on_card, on_close, panel)
    }

    /// Write each session's stats and a preview of its screen (see `nexdesk_core::live`).
    fn publish_live(&mut self, now: Instant) {
        fn one(live: &mut Live, profile: &str, frame: Option<&Frame>, sample: bool, now: Instant) {
            if profile.is_empty() {
                return;
            }
            if sample {
                live.sample(now);
            }
            let st = live.stats.unwrap_or_default();
            let thumb = frame.and_then(|f| nexdesk_core::live::thumbnail(&f.buf, f.w, f.h));
            live.seq += u64::from(thumb.is_some());
            let (tw, th) = thumb.as_ref().map_or((0, 0), |t| (t.1, t.2));
            nexdesk_core::live::publish(
                profile,
                &nexdesk_core::live::LiveStats {
                    fps: st.fps,
                    rtt_ms: st.rtt_ms,
                    down_bps: st.down_bps,
                    up_bps: st.up_bps,
                    secure: live.secure,
                    security: live.security_line.clone(),
                    seq: live.seq,
                    thumb_w: tw,
                    thumb_h: th,
                },
                thumb.as_ref().map(|t| t.0.as_slice()),
            );
        }
        if self.has_session(self.cur_id) {
            let frame = self.frozen.as_ref().or(self.frame.as_ref());
            one(&mut self.live, &self.log_profile, frame, false, now);
        }
        for p in &mut self.parked {
            one(&mut p.live, &p.log_profile, p.frame.as_ref(), true, now);
        }
    }

    fn win_w(&self) -> i32 {
        self.window
            .as_ref()
            .map(|w| w.inner_size().width as i32)
            .unwrap_or(0)
    }

    fn bar_hit(&self) -> BarHit {
        if !self.bar_visible() {
            return BarHit::None;
        }
        let w = self
            .window
            .as_ref()
            .map(|w| w.inner_size().width as i32)
            .unwrap_or(0);
        if self.modal.is_some() {
            return BarHit::None;
        }
        self.toolbar
            .hit(w, self.ui_scale(), self.cursor.0, self.cursor.1)
    }

    fn modal_hit(&self) -> ModalHit {
        match (&self.modal, &self.window) {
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

    fn show_toast(&mut self, text: impl Into<String>) {
        self.toast = Some(Toast {
            text: text.into(),
            until: Instant::now() + Duration::from_secs(4),
        });
        self.redraw();
    }

    /// The red dot / window close: ends the window (asks first when several sessions are open).
    fn close_session(&mut self, el: &ActiveEventLoop) {
        self.request_close_window(el);
    }

    fn resolve_modal(&mut self, accept: bool, el: &ActiveEventLoop) {
        if let Some(m) = self.modal.take() {
            let was_error = m.reply.is_none();
            if let Some(r) = m.reply {
                let _ = r.send(accept);
            }
            if let Some(rx) = self.close_all_rx.take() {
                if rx.try_recv().unwrap_or(false) {
                    self.close_all(el);
                    return;
                }
            } else if was_error {
                // a plain error box: closing it ends that session's tab
                let id = self.cur_id;
                self.close_tab(el, id);
                return;
            }
            self.redraw();
        }
    }

    /// Remember this window's size for the visible connection (not while full screen).
    fn remember_geometry(&self) {
        let Some(w) = &self.window else { return };
        if w.fullscreen().is_some() || self.log_profile.is_empty() {
            return;
        }
        let size = w.inner_size().to_logical::<f64>(w.scale_factor());
        nexdesk_core::winsize::save(
            &self.log_profile,
            nexdesk_core::winsize::Geometry {
                width: size.width.round() as u32,
                height: size.height.round() as u32,
                maximized: w.is_maximized(),
            },
        );
    }

    /// A new remote picture arrived: draw it now, or once the frame-rate limit allows.
    fn present_frame(&mut self) {
        if self.max_fps == 0 || self.bg {
            self.redraw();
            return;
        }
        let gap = Duration::from_secs_f64(1.0 / f64::from(self.max_fps));
        let now = Instant::now();
        if now >= self.last_present + gap {
            self.last_present = now;
            self.present_due = None;
            self.live.frames += 1;
            self.redraw();
        } else if self.present_due.is_none() {
            self.present_due = Some(self.last_present + gap);
        }
    }

    /// The visible session's connection dropped with `msg`. If it had been connected (or is
    /// already being reconnected) and the cause is not a rejected sign-in, try again after a
    /// growing pause instead of showing the error. Returns false when giving up.
    fn schedule_reconnect(&mut self, msg: &str) -> bool {
        if !(self.connected_logged || self.retry > 0) || !reconnectable(msg) {
            return false;
        }
        let Some(delay) = RECONNECT_DELAYS.get(self.retry as usize).copied() else {
            return false;
        };
        self.retry += 1;
        self.frame = None;
        self.frozen = None;
        self.modal = None;
        self.stage = format!(
            "Connection lost. Reconnecting in {delay} s (attempt {} of {})",
            self.retry,
            RECONNECT_DELAYS.len()
        );
        self.stage_at = Instant::now();
        nexdesk_core::logs::connection(
            nexdesk_core::logs::Level::Warn,
            "Reconnecting",
            &self.log_profile,
            &self.toolbar.title,
            &self.log_user,
            &format!("attempt {} in {delay} s", self.retry),
        );
        let (proxy, id) = (self.proxy.clone(), self.cur_id);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(delay));
            let _ = proxy.send_event(UserEvent::Reconnect(id));
        });
        self.sync_tabs();
        self.redraw();
        true
    }

    /// Start a new engine for the visible session (same id, same settings).
    fn reconnect_now(&mut self, el: &ActiveEventLoop) {
        let Some(spec) = self.spec.clone().filter(|_| self.retry > 0) else {
            return;
        };
        self.stage = "Reconnecting".into();
        self.stage_at = Instant::now();
        match crate::session::start(self.cur_id, &spec, self.proxy.clone()) {
            Ok(started) => {
                let _ = self.input_tx.send(RdpInputEvent::Close);
                self.input_tx = started.input_tx;
                self.db = Database::new();
                self.clipboard = started.clip;
                started
                    .clip_active
                    .store(self.clip_sync && !self.bg, Ordering::Relaxed);
                self.clip_active = Some(started.clip_active);
                self.live.traffic = Some(started.traffic);
                self.live.rtt = Some(started.rtt);
                self.live.last = (0, 0);
            }
            Err(e) => {
                let msg = format!("cannot reconnect: {e:#}");
                if !self.schedule_reconnect(&msg) {
                    self.failure = Some(msg.clone());
                    self.show_error(el, "Connection lost", &msg);
                }
                return;
            }
        }
        self.redraw();
    }

    fn show_error(&mut self, el: &ActiveEventLoop, heading: &str, msg: &str) {
        if self.window.is_none() {
            el.exit();
            return;
        }
        self.failed = true;
        self.sync_tabs();
        self.modal = Some(Modal {
            heading: heading.to_owned(),
            lines: ui::wrap_words(msg, 70)
                .into_iter()
                .map(|l| (l, ui::FG))
                .collect(),
            accent: ui::DANGER,
            accept: None,
            reject: "Close".into(),
            reply: None,
        });
        self.redraw();
    }

    /// "+": new connections are chosen in the NexDesk manager and open here as tabs.
    /// If the manager is already open, ask it to come to the front; otherwise start it.
    /// This window stays as it is.
    /// Open the saved connection `name` as a new tab: the manager asks for the password (or
    /// takes it from the vault) and hands the session to this window.
    fn open_saved(&mut self, name: &str) {
        if crate::ipc::connect_via_manager(name) {
            self.show_toast(format!("Opening {name}…"));
        } else if let Some(m) = manager_exe() {
            let _ = std::process::Command::new(m)
                .arg("--connect")
                .arg(name)
                .spawn();
            self.show_toast(format!("Opening {name}…"));
        } else {
            self.show_toast("Open the NexDesk window to start another connection");
        }
        self.release_all_keys();
    }

    fn new_tab_hint(&mut self) {
        if !crate::ipc::focus_manager() {
            let name = if cfg!(windows) {
                "nexdesk.exe"
            } else {
                "nexdesk"
            };
            if let Some(m) = std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.join(name)))
            {
                if m.is_file() {
                    let _ = std::process::Command::new(m).spawn();
                }
            }
        }
        self.release_all_keys();
    }

    fn bar_action(&mut self, hit: BarHit, el: &ActiveEventLoop) {
        if !matches!(hit, BarHit::Menu | BarHit::MenuBody | BarHit::Bar) {
            self.toolbar.menu_open = false;
        }
        if !matches!(hit, BarHit::NewTab | BarHit::MenuBody | BarHit::Bar) {
            self.toolbar.hosts_open = false;
        }
        match hit {
            BarHit::Menu => self.toolbar.menu_open = !self.toolbar.menu_open,
            BarHit::Files => {
                self.files_open = !self.files_open;
                self.files_scroll = 0;
            }
            BarHit::Fullscreen => {
                self.toolbar.hide_now();
                self.toggle_fullscreen();
            }
            BarHit::End => {
                self.close_session(el);
                return;
            }
            BarHit::Send => self.pick_files(),
            BarHit::History(i) => {
                let item = self.clipboard.as_ref().and_then(|c| c.history().get(i));
                match (item, self.clipboard.as_ref()) {
                    (Some(it), Some(c)) if c.offer_text(it.text.clone()) => {
                        self.show_toast("Ready on the remote clipboard: press Ctrl+V there")
                    }
                    _ => self.show_toast("Clipboard is not available in this session"),
                }
            }
            BarHit::ClearHistory => {
                if let Some(c) = &self.clipboard {
                    c.history().clear();
                }
                self.show_toast("Clipboard history cleared");
            }
            BarHit::Pull => self.pull_files(),
            BarHit::Clipboard => {
                self.clip_sync = !self.clip_sync;
                if let Some(a) = &self.clip_active {
                    a.store(self.clip_sync, Ordering::Relaxed);
                }
                self.show_toast(if self.clip_sync {
                    "Clipboard sync on: copying here pastes on the remote"
                } else {
                    "Clipboard sync off: local copies stay on this computer"
                });
            }
            BarHit::Security => {
                self.live.card_until = Some(Instant::now() + Duration::from_secs(30));
            }
            BarHit::Pin => {
                self.toolbar.pinned = !self.toolbar.pinned;
                self.toolbar.touch();
            }
            BarHit::Minimize => {
                self.release_all_keys();
                if let Some(w) = &self.window {
                    w.set_minimized(true);
                }
            }
            BarHit::Restore => {
                self.toolbar.hide_now();
                self.toggle_fullscreen();
            }
            BarHit::Close => self.close_session(el),
            BarHit::Cad => self.send_cad(),
            BarHit::LockRemote => self.send_win_l(),
            BarHit::Shot => self.screenshot(),
            BarHit::Scale => {
                self.toolbar.actual = !self.toolbar.actual;
                self.pan = (0, 0);
                self.show_toast(if self.toolbar.actual {
                    "Actual size: move the pointer to a window edge to scroll"
                } else {
                    "Fit to window"
                });
            }
            BarHit::Pause => self.set_paused(!self.toolbar.paused),
            BarHit::Tab(i) => {
                if let Some(id) = self.order.get(i).copied() {
                    self.switch_to(id);
                }
            }
            BarHit::TabClose(i) => {
                if let Some(id) = self.order.get(i).copied() {
                    self.close_tab(el, id);
                }
                return;
            }
            BarHit::NewTab => {
                self.toolbar.hosts_open = !self.toolbar.hosts_open;
                if self.toolbar.hosts_open {
                    self.toolbar.hosts = saved_hosts();
                }
            }
            BarHit::Host(i) => {
                self.toolbar.hosts_open = false;
                if let Some((name, _)) = self.toolbar.hosts.get(i).cloned() {
                    self.open_saved(&name);
                }
            }
            BarHit::MoreHosts => {
                self.toolbar.hosts_open = false;
                self.new_tab_hint();
            }
            _ => {}
        }
        self.redraw();
    }

    fn draw(&mut self) {
        if let Some(w) = &self.window {
            self.toolbar.win_h = w.inner_size().height as i32;
        }
        self.toolbar.stats = self.live.stats;
        self.toolbar.quality = self.live.quality.clone();
        self.toolbar.security = self.live.security_short.clone();
        self.toolbar.clip_on = self.clip_sync && self.clipboard.is_some();
        self.toolbar.history = self
            .clipboard
            .as_ref()
            .map(|c| {
                c.history()
                    .items()
                    .iter()
                    .map(|it| (history_preview(&it.text), it.from_remote))
                    .collect()
            })
            .unwrap_or_default();
        self.toolbar.files_open = self.files_open;
        let transfers = if self.files_open {
            self.transfers()
        } else {
            Vec::new()
        };
        let panel = if self.files_open {
            self.panel_geom(transfers.len())
        } else {
            None
        };
        let (files_scroll, files_hover) = (self.files_scroll, self.files_hover);
        let card = self.card_visible().then(|| {
            (
                self.toolbar.title.clone(),
                self.live.host.clone(),
                self.live.security_line.clone(),
                self.live.secure,
            )
        });
        let (card_close_hot, content_top) = (self.card_close_hot, self.content_top());
        // Hidden-state progress: a 2 px strip along the top while files move and neither the
        // panel nor the bar shows the progress.
        let strip = (!self.files_open && !self.bar_visible())
            .then(|| self.transfers())
            .and_then(|list| {
                let run: Vec<_> = list
                    .iter()
                    .filter(|t| t.state == nexdesk_clipboard::TransferState::Running)
                    .collect();
                if run.is_empty() {
                    return None;
                }
                let (done, total) = run.iter().fold((0u64, 0u64), |(d, t), x| {
                    (d + x.done.min(x.total), t + x.total)
                });
                Some(if total == 0 {
                    0.0
                } else {
                    done as f64 / total as f64
                })
            });
        // Messages sit in the top-right corner, under the security card when it is shown.
        let toast_top = content_top
            + if card.is_some() {
                chrome::security_geom(1, 0, self.ui_scale()).0.h + 22 * self.ui_scale()
            } else {
                0
            };
        let u = self.ui_scale();
        let hover = self.bar_hit();
        let modal_hover = self.modal_hit();
        let show_bar = self.bar_visible();
        let view = self.view();
        let pan = self.pan;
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
        let hb = (if self.native_frame || window.fullscreen().is_some() {
            0
        } else {
            40 * u
        }) as u32;
        let hb = hb.min(size.height);
        let src = self.frozen.as_ref().or(self.frame.as_ref());
        match (src, view) {
            (Some(frame), Some(v)) => {
                let skip = ((hb as usize) * (size.width as usize)).min(buffer.len());
                let (top, rest) = buffer.split_at_mut(skip);
                top.fill(ui::BG);
                v.blit(&frame.buf, rest);
            }
            _ => buffer.fill(ui::BG),
        }
        {
            let mut c = Canvas {
                buf: &mut buffer,
                w: size.width as usize,
                h: size.height as usize,
            };
            if self.frame.is_none() && self.modal.is_none() {
                let msg = if self.stage.is_empty() {
                    "Connecting...".to_string()
                } else {
                    format!("{}...", self.stage)
                };
                let msg = msg.as_str();
                let k = 3 * u;
                let tx = (size.width as i32 - ui::text_width(msg, k)) / 2;
                c.text(tx, size.height as i32 / 2 - 4 * k, msg, k, ui::DIM);
                if self.stage.starts_with("Waiting for the first") {
                    let hint = "Signed in. The computer has not sent a picture yet (is its screen locked or asleep?)";
                    let hk = (k / 2).max(1);
                    c.text(
                        (size.width as i32 - ui::text_width(hint, hk)) / 2,
                        size.height as i32 / 2 + 2 * k,
                        hint,
                        hk,
                        ui::DIM,
                    );
                }
            }
            if let Some(View::Actual(a)) = &view {
                // slim scroll indicators for the 1:1 view
                let (mx, my) = a.max_pan();
                let hb = hb as i32;
                let (aw, ah) = (a.dst_w as i32, a.dst_h as i32);
                if mx > 0 {
                    let thumb =
                        (aw as i64 * i64::from(a.dst_w) / i64::from(a.src_w)).max(24) as i32;
                    let x = (i64::from(pan.0.min(mx)) * i64::from((aw - thumb).max(0))
                        / i64::from(mx)) as i32;
                    c.rrect(x, hb + ah - 6 * u, thumb, 4 * u, 2 * u, ui::DIM);
                }
                if my > 0 {
                    let thumb =
                        (ah as i64 * i64::from(a.dst_h) / i64::from(a.src_h)).max(24) as i32;
                    let y = (i64::from(pan.1.min(my)) * i64::from((ah - thumb).max(0))
                        / i64::from(my)) as i32;
                    c.rrect(aw - 6 * u, hb + y, 4 * u, thumb, 2 * u, ui::DIM);
                }
            }
            if let Some((title, host, line, secure)) = &card {
                chrome::draw_security(
                    &mut c,
                    &chrome::SecurityCard {
                        title,
                        host,
                        line,
                        secure: *secure,
                    },
                    size.width as i32,
                    content_top,
                    u,
                    card_close_hot,
                );
            }
            if let Some(g) = &panel {
                chrome::draw_panel(&mut c, g, &transfers, files_scroll, files_hover, u);
            }
            if let Some(f) = strip {
                let ww = size.width as i32;
                c.rect(0, content_top, ww, 2 * u, 0x0033_4155);
                c.rect(
                    0,
                    content_top,
                    ((f64::from(ww) * f) as i32).max(6 * u),
                    2 * u,
                    ui::ACCENT_HI,
                );
            }
            if show_bar {
                self.toolbar.draw(&mut c, u, hover);
            }
            if let Some(t) = &self.toast {
                t.draw(&mut c, u, toast_top);
            }
            if let Some(m) = &self.modal {
                m.draw(&mut c, u, modal_hover);
            }
        }
        let _ = buffer.present();
    }

    fn handle_key(&mut self, code: KeyCode, state: ElementState) {
        if self.toolbar.paused {
            return;
        }
        let ctrl = self.db.is_key_pressed(Scancode::from_u16(0x1D));
        let alt = self.db.is_key_pressed(Scancode::from_u16(0x38));
        // Local hotkey: Ctrl+Alt+Break toggles full screen (same as mstsc).
        if code == KeyCode::Pause && state == ElementState::Pressed && ctrl && alt {
            self.toggle_fullscreen();
            return;
        }
        // Local hotkeys: Ctrl+Alt+PageDown / PageUp switch session tabs.
        if ctrl
            && alt
            && state == ElementState::Pressed
            && matches!(code, KeyCode::PageDown | KeyCode::PageUp)
        {
            let n = self.order.len();
            if n > 1 {
                let pos = self
                    .order
                    .iter()
                    .position(|x| *x == self.cur_id)
                    .unwrap_or(0);
                let next = if code == KeyCode::PageDown {
                    (pos + 1) % n
                } else {
                    (pos + n - 1) % n
                };
                let id = self.order[next];
                self.switch_to(id);
            }
            return;
        }
        // Local hotkey: Ctrl+Alt+End sends Ctrl+Alt+Del (the real one is grabbed by the local OS).
        if code == KeyCode::End && state == ElementState::Pressed {
            if ctrl && alt {
                let del = Scancode::from_u16(0xE053);
                self.send_ops([Operation::KeyPressed(del), Operation::KeyReleased(del)]);
                return;
            }
        }
        if let Some(sc) = keymap::scancode(code) {
            let op = match state {
                ElementState::Pressed => Operation::KeyPressed(sc),
                ElementState::Released => Operation::KeyReleased(sc),
            };
            self.send_ops([op]);
        }
    }
}

impl App {
    fn show_cert_prompt(&mut self, info: CertInfo, reply: Sender<bool>) {
        let changed = info.pinned.is_some();
        let mut lines: Vec<(String, u32)> = Vec::new();
        if changed {
            lines.push((
                "This computer's certificate is different from the one you trusted before.".into(),
                ui::DANGER,
            ));
            lines.push(("Someone may be intercepting the connection. Continue only if the server was reinstalled.".into(), ui::DANGER));
        } else {
            lines.push((
                "NexDesk cannot verify who this computer is.".into(),
                ui::WARN,
            ));
            lines.push((
                "Connect only if you recognise the fingerprint below.".into(),
                ui::DIM,
            ));
        }
        lines.push((String::new(), ui::FG));
        lines.push((format!("Computer:  {}", info.host), ui::FG));
        lines.push((format!("Subject:  {}", info.subject), ui::FG));
        lines.push((String::new(), ui::FG));
        lines.push(("Fingerprint (SHA-256):".into(), ui::DIM));
        for l in ui::wrap(&info.fingerprint, 48) {
            lines.push((format!("  {l}"), ui::ACCENT));
        }
        if let Some(old) = &info.pinned {
            lines.push((String::new(), ui::FG));
            lines.push(("Previously trusted:".into(), ui::DIM));
            for l in ui::wrap(old, 48) {
                lines.push((format!("  {l}"), ui::DIM));
            }
        }
        self.modal = Some(Modal {
            heading: if changed {
                "Certificate changed".into()
            } else {
                "Trust this computer?".into()
            },
            lines,
            accent: if changed { ui::DANGER } else { ui::WARN },
            accept: Some(if changed {
                "Trust new certificate".into()
            } else {
                "Trust and connect".into()
            }),
            reject: "Cancel".into(),
            reply: Some(reply),
        });
        if let Some(w) = &self.window {
            w.focus_window();
        }
        self.redraw();
    }

    /// Output of the visible session (background tabs are swapped in first by `with_session`).
    fn handle_rdp(&mut self, el: &ActiveEventLoop, ev: RdpOutputEvent) {
        match ev {
            RdpOutputEvent::Image {
                buffer,
                width,
                height,
            } => {
                if self.max_fps == 0 {
                    self.live.frames += 1; // with a limit, drawn pictures are counted instead
                }
                if self.retry > 0 {
                    self.retry = 0;
                    nexdesk_core::logs::connection(
                        nexdesk_core::logs::Level::Info,
                        "Reconnected",
                        &self.log_profile,
                        &self.toolbar.title,
                        &self.log_user,
                        "",
                    );
                    if !self.bg {
                        self.show_toast("Reconnected");
                    }
                    // the new session starts at the saved size; follow the window again
                    if let (true, Some(w)) = (self.dynamic_resize, &self.window) {
                        let sz = w.inner_size();
                        let h = sz.height.saturating_sub(self.header_h() as u32).min(8192) as u16;
                        let wd = (sz.width.min(8192) & !1) as u16;
                        self.pending_resize =
                            Some((Instant::now() + Duration::from_millis(500), wd, h));
                    }
                    self.sync_tabs();
                }
                if !self.connected_logged {
                    self.live.card_until = Some(Instant::now() + Duration::from_secs(8));
                    self.connected_logged = true;
                    nexdesk_core::logs::connection(
                        nexdesk_core::logs::Level::Info,
                        "Connected",
                        &self.log_profile,
                        &self.toolbar.title,
                        &self.log_user,
                        "",
                    );
                }
                self.frame = Some(Frame {
                    buf: buffer,
                    w: u32::from(width.get()),
                    h: u32::from(height.get()),
                });
                self.present_frame();
            }
            RdpOutputEvent::Stage(name) => {
                self.stage = name.to_string();
                self.stage_at = Instant::now();
                nexdesk_core::logs::connection(
                    nexdesk_core::logs::Level::Info,
                    "Step",
                    &self.log_profile,
                    &self.toolbar.title,
                    &self.log_user,
                    name,
                );
                self.redraw();
            }
            RdpOutputEvent::PointerHidden => {
                self.server_cursor_hidden = true;
                self.apply_server_cursor();
            }
            RdpOutputEvent::PointerDefault => {
                self.server_cursor_hidden = false;
                self.server_cursor = Cursor::Icon(CursorIcon::Default);
                self.apply_server_cursor();
            }
            RdpOutputEvent::PointerBitmap(p) => {
                // The server sends premultiplied RGBA; winit wants straight alpha.
                let mut rgba = p.bitmap_data.clone();
                for px in rgba.chunks_exact_mut(4) {
                    let a = u32::from(px[3]);
                    if a != 0 && a != 255 {
                        for c in &mut px[..3] {
                            *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
                        }
                    }
                }
                let (w, h) = (p.width, p.height);
                let (hx, hy) = (
                    p.hotspot_x.min(w.saturating_sub(1)),
                    p.hotspot_y.min(h.saturating_sub(1)),
                );
                match CustomCursor::from_rgba(rgba, w, h, hx, hy) {
                    Ok(src) => {
                        self.server_cursor = Cursor::Custom(el.create_custom_cursor(src));
                        self.server_cursor_hidden = false;
                        self.apply_server_cursor();
                    }
                    Err(e) => {
                        tracing::debug!("bad pointer bitmap: {e}");
                        self.server_cursor = Cursor::Icon(CursorIcon::Default);
                        self.server_cursor_hidden = false;
                        self.apply_server_cursor();
                    }
                }
            }
            RdpOutputEvent::PointerPosition { .. } => {}
            RdpOutputEvent::ConnectionFailure(e) => {
                let msg = crate::diag::explain("connection failed", &e);
                nexdesk_core::logs::connection(
                    nexdesk_core::logs::Level::Error,
                    "Failed",
                    &self.log_profile,
                    &self.toolbar.title,
                    &self.log_user,
                    &msg,
                );
                if self.schedule_reconnect(&msg) {
                    return;
                }
                self.failure = Some(msg.clone());
                self.show_error(el, "Connection failed", &msg);
            }
            RdpOutputEvent::Terminated(res) => {
                match res {
                    Ok(reason) => {
                        eprintln!("session ended: {reason:?}");
                        nexdesk_core::logs::connection(
                            nexdesk_core::logs::Level::Info,
                            "Disconnected",
                            &self.log_profile,
                            &self.toolbar.title,
                            &self.log_user,
                            &format!("{reason:?}"),
                        );
                    }
                    Err(e) => {
                        let c = format!("{e:#}");
                        let msg = match crate::diag::hint(&c) {
                            Some(h) => format!("session error: {c}\n\n{h}"),
                            None => format!("session error: {c}"),
                        };
                        nexdesk_core::logs::connection(
                            nexdesk_core::logs::Level::Error,
                            "Failed",
                            &self.log_profile,
                            &self.toolbar.title,
                            &self.log_user,
                            &msg,
                        );
                        if self.schedule_reconnect(&msg) {
                            return;
                        }
                        self.failure = Some(msg.clone());
                        self.show_error(el, "Session ended", &msg);
                        return;
                    }
                }
                let back = self.return_to;
                self.close_current(el, back);
            }
        }
    }
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("nexdesk")
            .with_decorations(self.native_frame)
            .with_inner_size(LogicalSize::new(self.initial_size.0, self.initial_size.1))
            .with_fullscreen(
                self.start_fullscreen
                    .then_some(Fullscreen::Borderless(None)),
            );
        // Window class / app id: lets the dock match the window to the .desktop entry (name + icon).
        #[cfg(target_os = "linux")]
        let attrs = {
            use winit::platform::wayland::WindowAttributesExtWayland;
            use winit::platform::x11::WindowAttributesExtX11;
            let attrs = WindowAttributesExtWayland::with_name(attrs, "nexdesk", "nexdesk");
            WindowAttributesExtX11::with_name(attrs, "nexdesk", "nexdesk")
        };
        let window = match el.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                self.failure = Some(format!("cannot create window: {e}"));
                el.exit();
                return;
            }
        };
        if self
            .first
            .as_ref()
            .and_then(|f| nexdesk_core::winsize::load(&f.profile))
            .is_some_and(|g| g.maximized)
            && !self.start_fullscreen
        {
            window.set_maximized(true);
        }
        let context = softbuffer::Context::new(window.clone()).expect("softbuffer context");
        let surface =
            softbuffer::Surface::new(&context, window.clone()).expect("softbuffer surface");
        self.window = Some(window);
        self.context = Some(context);
        self.surface = Some(surface);
        if let Some(spec) = self.first.take() {
            if let Err(msg) = self.add_session(&spec, None) {
                let msg = format!("cannot start the connection: {msg}");
                self.failure = Some(msg.clone());
                el.exit();
                eprintln!("Error: {msg}");
            }
        }
    }

    fn user_event(&mut self, el: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::Toast(t) => self.show_toast(t),
            UserEvent::PickedFiles(id, paths) => {
                if id == self.cur_id && !paths.is_empty() {
                    // Same path as a drop on the window: offer, then paste on the remote.
                    self.drop_batch.extend(paths);
                    self.drop_deadline = Some(Instant::now());
                    self.files_open = true;
                    self.redraw();
                }
            }
            UserEvent::NewSession { spec, ack, end } => {
                let r = self.add_session(&spec, Some(end));
                if let Ok(id) = &r {
                    nexdesk_core::logs::connection(
                        nexdesk_core::logs::Level::Info,
                        "Started",
                        &spec.profile,
                        &spec.host,
                        &spec.user,
                        &format!("opened as tab {id}"),
                    );
                    if let Some(w) = &self.window {
                        w.set_minimized(false);
                        w.focus_window();
                    }
                }
                let _ = ack.send(r);
            }
            UserEvent::CloseSession(id) => self.close_tab(el, id),
            UserEvent::SessionError(id, msg) => {
                self.with_session(el, id, |s, el| {
                    nexdesk_core::logs::connection(
                        nexdesk_core::logs::Level::Error,
                        "Failed",
                        &s.log_profile,
                        &s.toolbar.title,
                        &s.log_user,
                        &msg,
                    );
                    if !s.schedule_reconnect(&msg) {
                        s.failure = Some(msg.clone());
                        s.show_error(el, "Connection failed", &msg);
                    }
                });
            }
            UserEvent::Reconnect(id) => {
                self.with_session(el, id, |s, el| s.reconnect_now(el));
            }
            UserEvent::FocusProfile(name, reply) => {
                let id = if self.log_profile == name && self.has_session(self.cur_id) {
                    Some(self.cur_id)
                } else {
                    self.parked
                        .iter()
                        .find(|p| p.log_profile == name)
                        .map(|p| p.id)
                };
                let _ = reply.send(id.is_some());
                if let Some(id) = id {
                    self.switch_to(id);
                    if let Some(w) = &self.window {
                        w.set_minimized(false);
                        w.focus_window();
                    }
                    // Same banner as on connect: the bar with live stats, and the security card.
                    self.toolbar.touch();
                    self.live.card_until = Some(Instant::now() + Duration::from_secs(6));
                    self.redraw();
                }
            }
            UserEvent::CertPrompt(id, info, reply) => {
                if !self.has_session(id) {
                    let _ = reply.send(false);
                    return;
                }
                self.switch_to(id);
                self.show_cert_prompt(info, reply);
            }
            UserEvent::Rdp(id, ev) => self.with_session(el, id, |app, el| app.handle_rdp(el, ev)),
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        self.toolbar.docked = self.docked();
        self.sync_tabs();
        match event {
            WindowEvent::CloseRequested => {
                if self.close_all_rx.is_some() {
                    return;
                }
                if self.order.len() <= 1 {
                    if let Some(m) = self.modal.take() {
                        if let Some(r) = m.reply {
                            let _ = r.send(false);
                        }
                    }
                }
                self.close_session(el);
            }
            WindowEvent::DroppedFile(path) => {
                self.drop_batch.push(path);
                self.drop_deadline = Some(Instant::now() + Duration::from_millis(250));
            }
            WindowEvent::CursorEntered { .. } => self.cursor_in = true,
            WindowEvent::CursorLeft { .. } => {
                self.cursor_in = false;
                self.pan_tick = None;
                if self.bar_visible() && !self.toolbar.pinned {
                    self.toolbar.touch();
                    self.redraw();
                }
            }
            WindowEvent::RedrawRequested => {
                self.toolbar.docked = self.docked();
                self.draw()
            }
            WindowEvent::Resized(size) => {
                self.toolbar.win_h = size.height as i32;
                self.sync_grab(); // leaving/entering full screen via the window manager
                if self.dynamic_resize && size.width > 0 && size.height > 0 {
                    let w = (size.width.min(8192) & !1) as u16; // width must be even
                    let h = size.height.saturating_sub(self.header_h() as u32).min(8192) as u16;
                    self.pending_resize = Some((Instant::now() + Duration::from_millis(150), w, h));
                }
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
            WindowEvent::Focused(focused) => {
                self.focused = focused;
                if !focused {
                    self.release_all_keys();
                }
                self.sync_grab();
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if self.modal.is_some() {
                    if event.state == ElementState::Pressed {
                        match event.physical_key {
                            PhysicalKey::Code(KeyCode::Enter)
                            | PhysicalKey::Code(KeyCode::NumpadEnter) => {
                                let accept = self
                                    .modal
                                    .as_ref()
                                    .map(|m| m.accept.is_some())
                                    .unwrap_or(false);
                                // Enter only accepts when the dialog has an accept button and the user
                                // is not looking at a "changed certificate" warning (those need a click).
                                let dangerous = self
                                    .modal
                                    .as_ref()
                                    .map(|m| m.accent == ui::DANGER)
                                    .unwrap_or(false);
                                self.resolve_modal(accept && !dangerous, el);
                            }
                            PhysicalKey::Code(KeyCode::Escape) => self.resolve_modal(false, el),
                            _ => {}
                        }
                    }
                    return;
                }
                if event.repeat {
                    return; // the server generates its own key repeat
                }
                if let PhysicalKey::Code(code) = event.physical_key {
                    self.handle_key(code, event.state);
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = (position.x, position.y);
                // Dragging the full-screen bar: it follows the pointer and swallows the movement.
                if self
                    .toolbar
                    .drag_to(self.win_w(), self.ui_scale(), position.x, position.y)
                {
                    self.toolbar.touch();
                    self.update_cursor();
                    self.redraw();
                    return;
                }
                self.update_cursor();
                if self.modal.is_some() {
                    self.redraw();
                    return;
                }
                // Security card and transfer panel are ours: hover them, never send the pointer through.
                let (on_card, on_close, panel) = self.overlay_hit();
                if (on_close, panel) != (self.card_close_hot, self.files_hover) {
                    self.card_close_hot = on_close;
                    self.files_hover = panel;
                    self.redraw();
                }
                if (on_card || panel != PanelHit::None) && self.bar_hit() == BarHit::None {
                    return;
                }
                if self.is_fullscreen() {
                    if self.toolbar.at_reveal_edge(position.y, self.ui_scale()) {
                        // pushing the pointer to the bar's edge (top or bottom) reveals it
                        self.toolbar.touch();
                        self.redraw();
                    }
                    if self.bar_hit() != BarHit::None {
                        self.toolbar.touch();
                        self.redraw();
                        return; // the bar swallows pointer movement
                    }
                    if self.toolbar.visible() {
                        self.redraw(); // hover highlight cleared
                    }
                } else if self.docked() {
                    self.redraw(); // hover glyphs on the dots
                    if self.bar_hit() != BarHit::None || self.resize_edge().is_some() {
                        return;
                    }
                }
                self.cursor_in = true;
                if self.toolbar.actual && self.pan_tick.is_none() && self.edge_dir() != (0, 0) {
                    self.pan_tick = Some(Instant::now());
                }
                if self.toolbar.paused {
                    return;
                }
                if let Some(view) = self.view() {
                    let (x, y) =
                        view.to_remote(position.x, position.y - f64::from(self.header_h()));
                    self.send_ops([Operation::MouseMove(MousePosition { x, y })]);
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if self.modal.is_some() {
                    if state == ElementState::Released && button == MouseButton::Left {
                        match self.modal_hit() {
                            ModalHit::Accept => self.resolve_modal(true, el),
                            ModalHit::Reject => self.resolve_modal(false, el),
                            ModalHit::None => {}
                        }
                    }
                    return;
                }
                if state == ElementState::Released && self.swallow_release {
                    self.swallow_release = false;
                    return;
                }
                // A click outside the open menu closes it (and goes nowhere else).
                if state == ElementState::Pressed
                    && (self.toolbar.menu_open || self.toolbar.hosts_open)
                    && self.bar_hit() == BarHit::None
                {
                    self.toolbar.menu_open = false;
                    self.toolbar.hosts_open = false;
                    self.swallow_release = true;
                    self.redraw();
                    return;
                }
                let (on_card, on_close, panel) = self.overlay_hit();
                if (on_card || panel != PanelHit::None) && self.bar_hit() == BarHit::None {
                    if state == ElementState::Released && button == MouseButton::Left {
                        if on_close {
                            self.live.card_until = None;
                        }
                        let action = self.panel_geom(self.transfers().len()).and_then(|g| {
                            chrome::panel_row_action_at(
                                &g,
                                &self.transfers(),
                                self.files_scroll,
                                self.cursor.0,
                                self.cursor.1,
                                self.ui_scale(),
                            )
                        });
                        if let (Some((id, act)), Some(c)) = (action, self.clipboard.clone()) {
                            let t = c.transfers();
                            match act {
                                chrome::RowAction::Cancel => {
                                    if t.cancel(id) {
                                        self.show_toast("Transfer cancelled");
                                    }
                                }
                                chrome::RowAction::Pause => {
                                    let on = !t.is_paused(id);
                                    if t.set_paused(id, on) {
                                        self.show_toast(if on {
                                            "Download paused"
                                        } else {
                                            "Download resumed"
                                        });
                                    }
                                }
                            }
                        }
                        match panel {
                            PanelHit::Close => self.files_open = false,
                            PanelHit::Send => self.pick_files(),
                            PanelHit::Pull => self.pull_files(),
                            PanelHit::Clear => {
                                if let Some(c) = &self.clipboard {
                                    c.transfers().clear_finished();
                                }
                                self.files_scroll = 0;
                            }
                            PanelHit::Body | PanelHit::None => {}
                        }
                        self.redraw();
                    }
                    return;
                }
                if button == MouseButton::Left
                    && state == ElementState::Released
                    && self.toolbar.end_drag(self.win_w(), self.ui_scale())
                {
                    self.toolbar.save_place();
                    self.toolbar.touch();
                    self.show_toast(format!(
                        "Toolbar moved to the {}",
                        self.toolbar.place_name()
                    ));
                    self.update_cursor();
                    self.redraw();
                    return;
                }
                if state == ElementState::Pressed && button == MouseButton::Left {
                    if let (Some(dir), Some(w)) = (self.resize_edge(), self.window.as_ref()) {
                        let _ = w.drag_resize_window(dir);
                        return;
                    }
                }
                let hit = self.bar_hit();
                if let (
                    BarHit::Tab(i) | BarHit::TabClose(i),
                    ElementState::Released,
                    MouseButton::Middle,
                ) = (hit, state, button)
                {
                    if let Some(id) = self.order.get(i).copied() {
                        self.close_tab(el, id);
                    }
                    return;
                }
                if hit != BarHit::None {
                    if state == ElementState::Pressed
                        && button == MouseButton::Left
                        && hit == BarHit::Bar
                        && !self.docked()
                    {
                        // empty part of the full-screen bar: start dragging it
                        let (x, y) = self.cursor;
                        self.toolbar.begin_drag(self.win_w(), self.ui_scale(), x, y);
                        self.toolbar.touch();
                        return;
                    }
                    if state == ElementState::Pressed
                        && button == MouseButton::Left
                        && hit == BarHit::Bar
                        && self.docked()
                    {
                        // empty part of the header: drag the window, double-click maximises
                        let now = Instant::now();
                        let double = self
                            .last_header_click
                            .map(|t| now.duration_since(t) < Duration::from_millis(400))
                            .unwrap_or(false);
                        self.last_header_click = Some(now);
                        if let Some(w) = &self.window {
                            if double {
                                w.set_maximized(!w.is_maximized());
                            } else {
                                let _ = w.drag_window();
                            }
                        }
                    }
                    if state == ElementState::Released && button == MouseButton::Left {
                        self.bar_action(hit, el);
                    }
                    return;
                }
                if self.toolbar.paused {
                    return;
                }
                let b = match button {
                    MouseButton::Left => RdpButton::Left,
                    MouseButton::Right => RdpButton::Right,
                    MouseButton::Middle => RdpButton::Middle,
                    MouseButton::Back => RdpButton::X1,
                    MouseButton::Forward => RdpButton::X2,
                    MouseButton::Other(_) => return,
                };
                let op = match state {
                    ElementState::Pressed => Operation::MouseButtonPressed(b),
                    ElementState::Released => Operation::MouseButtonReleased(b),
                };
                self.send_ops([op]);
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let (on_card, _, panel) = self.overlay_hit();
                if panel != PanelHit::None {
                    let lines = match delta {
                        MouseScrollDelta::LineDelta(_, y) => y * 40.0,
                        MouseScrollDelta::PixelDelta(p) => p.y as f32,
                    };
                    let n = self.transfers().len();
                    if let Some(g) = self.panel_geom(n) {
                        let max = (chrome::content_h(n, self.ui_scale()) - g.list.h).max(0);
                        self.files_scroll = (self.files_scroll - lines as i32).clamp(0, max);
                        self.redraw();
                    }
                    return;
                }
                if on_card
                    || self.modal.is_some()
                    || self.bar_hit() != BarHit::None
                    || self.toolbar.paused
                {
                    return;
                }
                let (dx, dy) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (x * 120.0, y * 120.0),
                    MouseScrollDelta::PixelDelta(p) => (p.x as f32, p.y as f32),
                };
                let mut ops = Vec::new();
                if dy != 0.0 {
                    ops.push(Operation::WheelRotations(WheelRotations {
                        is_vertical: true,
                        rotation_units: dy.round().clamp(-32768.0, 32767.0) as i16,
                    }));
                }
                if dx != 0.0 {
                    ops.push(Operation::WheelRotations(WheelRotations {
                        is_vertical: false,
                        rotation_units: dx.round().clamp(-32768.0, 32767.0) as i16,
                    }));
                }
                self.send_ops(ops);
            }
            _ => {}
        }
    }

    /// Give the keyboard back while the window and display still exist. Tearing the
    /// grab down after winit has closed the display is what crashed on close.
    fn exiting(&mut self, _el: &ActiveEventLoop) {
        if self.cur_id != 0 {
            self.remember_geometry();
        }
        nexdesk_core::live::remove(&self.log_profile);
        for p in &self.parked {
            nexdesk_core::live::remove(&p.log_profile);
        }
        if let Some(w) = self.window.clone() {
            self.grab.set(&w, false);
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let now = Instant::now();

        // Debounced dynamic resize: only tell the server once the user stops dragging.
        if let Some((deadline, w, h)) = self.pending_resize {
            if now >= deadline {
                self.pending_resize = None;
                let _ = self.input_tx.send(RdpInputEvent::Resize {
                    width: w,
                    height: h,
                    scale_factor: 100,
                    physical_size: None,
                });
            }
        }

        // Dropped files: hand the whole batch to the clipboard once the drop settles.
        if self.drop_deadline.map(|d| now >= d).unwrap_or(false) {
            self.drop_deadline = None;
            let files = std::mem::take(&mut self.drop_batch);
            let n = files.len();
            let ok = self
                .clipboard
                .as_ref()
                .map(|c| c.offer_files(files))
                .unwrap_or(false);
            if ok && self.drop_paste {
                self.paste_at = Some(now + Duration::from_millis(600));
                self.show_toast(format!("Sending {n} file(s) to the remote desktop..."));
            } else if ok {
                self.show_toast(format!(
                    "{n} file(s) ready: press Ctrl+V on the remote desktop"
                ));
            } else {
                self.show_toast("Drop failed: clipboard redirection is not available");
            }
        }
        // Ctrl+V on the remote, after the file list has had time to reach the server.
        if self.paste_at.map(|d| now >= d).unwrap_or(false) {
            self.paste_at = None;
            let (ctrl, v) = (Scancode::from_u16(0x1D), Scancode::from_u16(0x2F));
            self.send_ops([
                Operation::KeyPressed(ctrl),
                Operation::KeyPressed(v),
                Operation::KeyReleased(v),
                Operation::KeyReleased(ctrl),
            ]);
        }

        // 1:1 view: scroll while the pointer rests at a window edge.
        if self.pan_tick.map(|d| now >= d).unwrap_or(false) {
            let (dx, dy) = self.edge_dir();
            self.pan_tick = None;
            if (dx, dy) != (0, 0) {
                if self.pan_step(dx, dy) {
                    if let (Some(view), false) = (self.view(), self.toolbar.paused) {
                        let (x, y) = view
                            .to_remote(self.cursor.0, self.cursor.1 - f64::from(self.header_h()));
                        self.send_ops([Operation::MouseMove(MousePosition { x, y })]);
                    }
                    self.redraw();
                    self.pan_tick = Some(now + Duration::from_millis(16));
                }
            }
        }

        if self.toast.as_ref().map(|t| now >= t.until).unwrap_or(false) {
            self.toast = None;
            self.redraw();
        }
        // Live stats for the bar, about once a second while it is on screen.
        let stats_due = self.live.sample_at + Duration::from_secs(1);
        if now >= stats_due {
            self.live.sample(now);
            if self.bar_visible() {
                self.redraw();
            }
        }
        // Live stats and previews for the manager's Sessions screen, every 2 s.
        if now >= self.publish_at {
            self.publish_at = now + Duration::from_secs(2);
            self.publish_live(now);
        }
        // Security card expiry.
        if self.live.card_until.is_some_and(|t| now >= t) {
            self.live.card_until = None;
            self.redraw();
        }
        // File transfers: messages from the engine, auto-open on a new transfer, progress ticks.
        let mut transfer_tick = None;
        if let Some(clip) = self.clipboard.clone() {
            let notice = clip.transfers().take_notice();
            let had_notice = notice.is_some();
            if let Some(msg) = notice {
                self.show_toast(msg);
            }
            let list = clip.transfers().snapshot();
            if let Some(newest) = list.first() {
                if newest.id > self.live.seen_transfer {
                    self.live.seen_transfer = newest.id;
                    if newest.state == nexdesk_clipboard::TransferState::Running && !self.files_open
                    {
                        self.files_open = true;
                        self.redraw();
                    }
                }
            }
            let running: Vec<u64> = list
                .iter()
                .filter(|t| t.state == nexdesk_clipboard::TransferState::Running)
                .map(|t| t.id)
                .collect();
            if !running.is_empty() {
                // panel, or the 2 px strip while the panel and the bar are hidden
                transfer_tick = Some(now + Duration::from_millis(250));
                self.redraw();
            } else if !self.live.was_running.is_empty() {
                self.redraw(); // remove the strip
                if !self.files_open && !had_notice {
                    let failed = list.iter().any(|t| {
                        self.live.was_running.contains(&t.id)
                            && matches!(t.state, nexdesk_clipboard::TransferState::Failed(_))
                    });
                    self.show_toast(if failed {
                        "File transfer failed: open Files for details"
                    } else {
                        "File transfer finished"
                    });
                }
            }
            self.live.was_running = running;
        }
        // Repaint when the connection bar appears/disappears (auto-hide timer expiry).
        let bar_now = self.bar_visible();
        if bar_now != self.bar_was_visible {
            self.bar_was_visible = bar_now;
            self.redraw();
        }

        // Frame-rate limit: the newest picture held back is drawn now.
        if self.present_due.is_some_and(|d| now >= d) {
            self.present_due = None;
            self.last_present = now;
            self.live.frames += 1;
            self.redraw();
        }

        let deadlines = [
            self.present_due,
            self.pending_resize.map(|(d, _, _)| d),
            self.drop_deadline,
            self.paste_at,
            self.toast.as_ref().map(|t| t.until),
            self.toolbar.hide_deadline(),
            self.pan_tick,
            self.bar_visible().then_some(stats_due),
            self.live.card_until,
            transfer_tick,
            Some(self.publish_at),
        ];
        match deadlines.into_iter().flatten().min() {
            Some(d) => {
                el.set_control_flow(ControlFlow::WaitUntil(d + Duration::from_millis(5)));
            }
            None => el.set_control_flow(ControlFlow::Wait),
        }
    }
}

/// Saved connections as (name, address), for the "+" quick-connect list.
fn saved_hosts() -> Vec<(String, String)> {
    nexdesk_core::profiles::default_store_dir()
        .map(|d| nexdesk_core::profiles::Store::new(d).list())
        .unwrap_or_default()
        .into_iter()
        .map(|p| (p.name, p.host))
        .collect()
}

/// The manager program next to this one.
fn manager_exe() -> Option<PathBuf> {
    let name = if cfg!(windows) {
        "nexdesk.exe"
    } else {
        "nexdesk"
    };
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join(name)))
        .filter(|m| m.is_file())
}

/// Pauses before each reconnect attempt after a dropped connection.
const RECONNECT_DELAYS: [u64; 6] = [2, 4, 8, 15, 30, 30];

/// A dropped connection worth retrying: not a rejected sign-in or a session taken over by
/// someone else (retrying those would only lock the account or kick the other person out).
fn reconnectable(msg: &str) -> bool {
    let m = msg.to_ascii_lowercase();
    ![
        "credssp",
        "logon",
        "credential",
        "access denied",
        "0xc000006d",
        "another user connected",
        "certificate",
    ]
    .iter()
    .any(|k| m.contains(k))
}

/// One line of a clipboard-history entry for the menu.
fn history_preview(text: &str) -> String {
    let line: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out: String = line.chars().take(22).collect();
    if line.chars().count() > 22 {
        out.push('…');
    }
    out
}
