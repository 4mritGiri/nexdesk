//! The viewer window: draws the remote framebuffer with softbuffer and translates window
//! events into RDP fast-path input.
//!
//! One window ([`App`]) holds several sessions as tabs; [`Windows`] owns every window of the
//! process and moves tabs between them. The visible session lives in [`App::session`],
//! so the drawing and input code reads it directly; the others wait in [`App::parked`] and are
//! swapped in on a tab change.
//!
//! The module is split by responsibility; every file adds methods to [`App`]:
//!
//! | Module       | Owns                                                                |
//! |--------------|---------------------------------------------------------------------|
//! | `session`    | per-session state ([`Session`], [`Parked`])                         |
//! | `live`       | live statistics for the toolbar and the manager's Sessions screen   |
//! | `tabs`       | opening, switching and closing session tabs                         |
//! | `connection` | protocol output, reconnecting, the connection log                   |
//! | `input`      | keyboard, pointer and wheel input forwarded to the remote computer  |
//! | `layout`     | window geometry and hit testing of the overlays                     |
//! | `cursor`     | the pointer shape (ours over the overlays, the server's elsewhere)  |
//! | `toolbar`    | actions behind the toolbar and its menus                            |
//! | `files`      | file transfer: send, pull, drops and the transfer panel             |
//! | `dialogs`    | modal dialogs and toasts                                            |
//! | `render`     | painting a frame and the frame-rate limit                           |
//! | `events`     | this window's events and the timers between them                    |
//! | `windows`    | the winit [`ApplicationHandler`]: all windows, moving tabs between them |
//!
//! [`ApplicationHandler`]: winit::application::ApplicationHandler

mod connection;
mod cursor;
mod dialogs;
mod events;
mod files;
mod input;
mod layout;
mod live;
mod render;
mod session;
mod tabs;
mod toolbar;
mod windows;

pub use windows::Windows;

use std::{
    path::PathBuf,
    sync::{
        mpsc::{Receiver, Sender},
        Arc,
    },
    time::Instant,
};

use ironrdp_client::rdp::RdpOutputEvent;
use winit::{
    event_loop::EventLoopProxy,
    window::{Window, WindowId},
};

use crate::{
    chrome::PanelHit,
    grab::KeyboardGrab,
    ipc::Spec,
    tls::CertInfo,
    ui::{Toast, Toolbar},
};

use self::session::{Parked, Session};

/// Events posted to the window's event loop by background threads and other processes.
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
    /// Files dragged over or dropped on a window (Wayland; X11 drops come as window events).
    Drop(WindowId, crate::wldnd::DropEvent),
}

/// How the windows are set up.
#[derive(Clone)]
pub struct Options {
    /// Use the system title bar instead of NexDesk's own header bar.
    pub native_frame: bool,
    /// Lets background threads post events back to the window.
    pub proxy: EventLoopProxy<UserEvent>,
}

/// The viewer window and its session tabs.
pub struct App {
    // ---- window
    /// Logical size this connection's window was last left at (else it opens at the size of
    /// the remote desktop plus the header, in screen pixels, so the picture is shown 1:1).
    initial_size: Option<(u32, u32)>,
    window: Option<Arc<Window>>,
    context: Option<softbuffer::Context<Arc<Window>>>,
    surface: Option<softbuffer::Surface<Arc<Window>, Arc<Window>>>,
    proxy: EventLoopProxy<UserEvent>,
    start_fullscreen: bool,
    /// Full screen means every local screen ("Use all my monitors").
    multimon: bool,
    /// The window is spread over all screens (a borderless window, not winit full screen).
    span: Option<crate::monitors::Span>,
    /// Wayland does not let a window place itself, so it cannot span screens there.
    wayland: bool,
    /// Use the system title bar instead of NexDesk's own header bar.
    native_frame: bool,
    /// Capture Super, Alt+Tab etc. while full screen and focused.
    capture_keys: bool,
    focused: bool,
    grab: KeyboardGrab,
    /// Set when a session ended abnormally; `main` turns this into an error exit.
    failure: Option<String>,
    /// The window is done: [`Windows`] removes it.
    closed: bool,

    // ---- pointer
    /// Pointer position in physical window pixels.
    cursor: (f64, f64),
    cursor_in: bool,
    /// One of our cursors (resize, pointer, grab) is shown instead of the server's.
    cursor_overridden: bool,
    last_header_click: Option<Instant>,
    /// A press closed the menu or hit an overlay card: its release is not for the remote.
    swallow_release: bool,
    /// Escape closed the session menu: drop its release too, so the remote never sees it.
    escape_closed_menu: bool,

    // ---- overlays
    toolbar: Toolbar,
    bar_was_visible: bool,
    toast: Option<Toast>,
    /// File transfer panel (bottom right).
    files_open: bool,
    /// Files are being dragged over the window.
    drop_hover: bool,
    /// Drawing time per step (`NEXDESK_PERF=1`).
    perf: Option<render::DrawPerf>,
    files_scroll: i32,
    files_hover: PanelHit,
    card_close_hot: bool,
    /// Answer of the "Close all sessions?" dialog while it is open.
    close_all_rx: Option<Receiver<bool>>,

    // ---- tabs
    /// The visible session.
    session: Session,
    /// The sessions of the other tabs.
    parked: Vec<Parked>,
    /// Tab order (includes the visible session).
    order: Vec<u64>,
    /// A tab pressed in the strip, maybe on its way out of the window.
    tab_drag: Option<input::TabDrag>,
    /// A tab to move to another window; [`Windows`] picks it up after the event.
    tab_move: Option<windows::TabMove>,
    /// The other open windows, in the order of the menu's "Move to" rows.
    other_windows: Vec<WindowId>,
    /// The connection to start once the window exists.
    first: Option<Spec>,
    /// True while a background tab's event is being handled (no window side effects then).
    bg: bool,
    /// Tab to go back to when the session being handled in the background closes.
    return_to: Option<u64>,
    /// Forward local clipboard changes to the remote (menu: Sync clipboard).
    clip_sync: bool,

    // ---- timing
    /// Next time the live stats and previews are written for the manager.
    publish_at: Instant,
    /// Last time a new remote picture was drawn, and when the next one is due (FPS limit).
    last_present: Instant,
    present_due: Option<Instant>,
}

impl App {
    pub fn new(options: Options, first: Spec) -> Self {
        // The size this connection's window was last left at, else the desktop size.
        let initial_size = nexdesk_core::winsize::load(&first.profile).map(|g| (g.width, g.height));
        let mut toolbar = Toolbar::new(String::new());
        toolbar.load_place(); // where the user last left the full-screen bar

        Self {
            initial_size,
            window: None,
            context: None,
            surface: None,
            proxy: options.proxy,
            start_fullscreen: first.fullscreen || first.multimon,
            multimon: first.multimon,
            span: None,
            wayland: false,
            native_frame: options.native_frame,
            capture_keys: first.capture_keys,
            focused: false,
            grab: KeyboardGrab::new(),
            failure: None,
            closed: false,
            cursor: (0.0, 0.0),
            cursor_in: false,
            cursor_overridden: false,
            last_header_click: None,
            swallow_release: false,
            escape_closed_menu: false,
            toolbar,
            bar_was_visible: false,
            toast: None,
            files_open: false,
            drop_hover: false,
            perf: render::DrawPerf::from_env(),
            files_scroll: 0,
            files_hover: PanelHit::None,
            card_close_hot: false,
            close_all_rx: None,
            session: Session::placeholder(),
            parked: Vec::new(),
            order: Vec::new(),
            tab_drag: None,
            tab_move: None,
            other_windows: Vec::new(),
            first: Some(first),
            bg: false,
            return_to: None,
            clip_sync: true,
            publish_at: Instant::now(),
            last_present: Instant::now(),
            present_due: None,
        }
    }
}
