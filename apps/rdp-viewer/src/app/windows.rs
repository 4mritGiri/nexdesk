//! All viewer windows of the process: hands each event to its window, and moves tabs between
//! windows (a tab dragged out of the bar, or moved from the menu) with the connection running.
//!
//! A window cannot do this itself, so it leaves a [`TabMove`] behind and [`Windows`] carries it
//! out once the event is handled. Events of a session are delivered by tab id to whichever
//! window holds the tab at that moment.

use std::time::{Duration, Instant};

use winit::{
    application::ApplicationHandler,
    dpi::PhysicalPosition,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow},
    window::WindowId,
};

use crate::{ipc::Spec, ui::BarHit, wldnd};

use super::{layout::HEADER_H, App, Options, UserEvent};

/// How long a tab let go outside its window waits for another of our windows to report the
/// pointer. A Wayland client is never told where its windows or the pointer are on the screen,
/// but the window under the pointer hears of it as soon as the button is up.
const DROP_WAIT: Duration = Duration::from_millis(150);

/// Where the pointer holds a new window's header, from its left edge in logical pixels.
const HOLD_X: i32 = 120;

/// A tab on its way to another window.
pub(super) enum TabMove {
    /// Give the tab its own window.
    NewWindow(u64),
    /// Move the tab to this window.
    Window(u64, WindowId),
    /// The tab was dragged out and let go here (in pixels of the window it came from).
    Dropped(u64, PhysicalPosition<f64>),
}

/// A tab let go outside its window, until it is known what is under the pointer.
struct Dropping {
    id: u64,
    from: WindowId,
    at: PhysicalPosition<f64>,
    until: Instant,
}

/// The windows of the process. They share the sessions' event loop, so a tab can change
/// windows without reconnecting; the process ends with the last one.
pub struct Windows {
    options: Options,
    windows: Vec<App>,
    /// The window used last: new connections open there.
    front: Option<WindowId>,
    dropping: Option<Dropping>,
    file_targets: wldnd::Targets,
    /// Set when a session ended abnormally; `main` turns this into an error exit.
    pub failure: Option<String>,
}

impl Windows {
    pub fn new(options: Options, first: Spec) -> Self {
        Self {
            windows: vec![App::new(options.clone(), first)],
            options,
            front: None,
            dropping: None,
            file_targets: wldnd::Targets::default(),
            failure: None,
        }
    }

    fn index_of(&self, id: WindowId) -> Option<usize> {
        self.windows.iter().position(|w| w.window_id() == Some(id))
    }

    fn holder_of(&self, tab: u64) -> Option<usize> {
        self.windows.iter().position(|w| w.has_session(tab))
    }

    /// The window `event` is for. Events of a tab that is gone go to any window, which
    /// declines them.
    fn receiver_of(&self, event: &UserEvent) -> Option<usize> {
        let found = match event {
            UserEvent::Toast(_) | UserEvent::NewSession { .. } => {
                self.front.and_then(|id| self.index_of(id))
            }
            UserEvent::FocusProfile(name, _) => self
                .windows
                .iter()
                .position(|w| w.tab_of_profile(name).is_some()),
            UserEvent::Drop(window, _) => return self.index_of(*window),
            UserEvent::Rdp(id, _)
            | UserEvent::CertPrompt(id, ..)
            | UserEvent::CloseSession(id)
            | UserEvent::PickedFiles(id, _)
            | UserEvent::Reconnect(id)
            | UserEvent::SessionError(id, _) => self.holder_of(*id),
        };
        found.or(Some(0))
    }

    /// Tell window `i` which other windows its menu can move a tab to.
    fn list_other_windows(&mut self, i: usize) {
        let (ids, titles) = self
            .windows
            .iter()
            .enumerate()
            .filter(|(j, w)| *j != i && !w.closed)
            .filter_map(|(_, w)| Some((w.window_id()?, w.toolbar.title.clone())))
            .unzip();
        self.windows[i].other_windows = ids;
        self.windows[i].toolbar.windows = titles;
    }

    /// Carry out what the windows asked for during the last event.
    fn settle(&mut self, el: &ActiveEventLoop) {
        for i in 0..self.windows.len() {
            let from = self.windows[i].window_id();
            match (self.windows[i].tab_move.take(), from) {
                (Some(TabMove::NewWindow(id)), _) => self.pop_out(el, id, None),
                (Some(TabMove::Window(id, to)), _) => self.move_to(id, to),
                (Some(TabMove::Dropped(id, at)), Some(_)) if self.windows[i].is_inside(at) => {
                    self.pop_out(el, id, Some(at));
                }
                (Some(TabMove::Dropped(id, at)), Some(from)) => {
                    self.dropping = Some(Dropping {
                        id,
                        from,
                        at,
                        until: Instant::now() + DROP_WAIT,
                    });
                }
                _ => {}
            }
        }
        self.remove_closed(el);
    }

    /// The pointer turned up in window `over` after a tab was let go: put the tab there if it
    /// is on the bar, else give it its own window.
    fn finish_drop(&mut self, el: &ActiveEventLoop, over: WindowId) {
        let Some(drop) = self.dropping.take_if(|d| d.from != over) else {
            return;
        };
        let on_bar = self
            .index_of(over)
            .is_some_and(|i| self.windows[i].bar_hit() != BarHit::None);
        if on_bar {
            self.move_to(drop.id, over);
        } else {
            self.pop_out(el, drop.id, Some(drop.at));
        }
    }

    /// Give tab `id` its own window; a window's only tab already has one.
    fn pop_out(&mut self, el: &ActiveEventLoop, id: u64, at: Option<PhysicalPosition<f64>>) {
        let Some(i) = self.holder_of(id) else { return };
        let source = &mut self.windows[i];
        if source.order.len() < 2 || !source.can_detach(id) {
            return;
        }
        // the window first: when it cannot be made, the tab stays where it is
        let mut app = match source.window_for_tab(el, id, at, self.options.clone()) {
            Ok(app) => app,
            Err(msg) => {
                source.show_toast(msg);
                return;
            }
        };
        let Some(tab) = source.detach(id) else { return };
        app.attach(tab);
        app.raise_window();
        self.front = app.window_id();
        self.take_file_drops(&app);
        self.windows.push(app);
    }

    fn move_to(&mut self, id: u64, to: WindowId) {
        let (Some(from), Some(to)) = (self.holder_of(id), self.index_of(to)) else {
            return;
        };
        if from == to || self.windows[to].closed {
            return;
        }
        if let Some(tab) = self.windows[from].detach(id) {
            self.windows[to].attach(tab);
            self.windows[to].raise_window();
            self.front = self.windows[to].window_id();
        }
    }

    fn take_file_drops(&self, app: &App) {
        if let (Some(id), Ok(mut targets)) = (app.window_id(), self.file_targets.lock()) {
            targets.insert(id);
        }
    }

    /// Drop the windows that are done; the last one ends the process.
    fn remove_closed(&mut self, el: &ActiveEventLoop) {
        for w in &mut self.windows {
            if let Some(msg) = w.failure.take() {
                self.failure = Some(msg);
            }
        }
        if self.windows.iter().all(|w| w.closed) {
            el.exit(); // the windows stay until then: `exiting` still needs them
            return;
        }
        while let Some(i) = self.windows.iter().position(|w| w.closed) {
            let mut app = self.windows.remove(i);
            app.exiting();
            if let (Some(id), Ok(mut targets)) = (app.window_id(), self.file_targets.lock()) {
                targets.remove(&id);
            }
        }
    }
}

impl ApplicationHandler<UserEvent> for Windows {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.front.is_some() {
            return;
        }
        let Some(first) = self.windows.first_mut() else {
            return;
        };
        first.open(el);
        self.front = first.window_id();
        if let Some(window) = first.window.clone() {
            // winit only reports file drops on X11; on Wayland they are received here
            let proxy = self.options.proxy.clone();
            wldnd::start(&window, self.file_targets.clone(), move |id, e| {
                let _ = proxy.send_event(UserEvent::Drop(id, e));
            });
            self.take_file_drops(&self.windows[0]);
        }
        self.settle(el);
    }

    fn user_event(&mut self, el: &ActiveEventLoop, event: UserEvent) {
        if let Some(i) = self.receiver_of(&event) {
            self.windows[i].user_event(el, event);
        }
        self.settle(el);
    }

    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(i) = self.index_of(id) else {
            return; // late event of a window that is already closed
        };
        if matches!(event, WindowEvent::Focused(true)) {
            self.front = Some(id);
        }
        let pointer = matches!(event, WindowEvent::CursorMoved { .. });
        self.list_other_windows(i);
        self.windows[i].window_event(event);
        if pointer {
            self.finish_drop(el, id);
        }
        self.settle(el);
    }

    fn exiting(&mut self, _el: &ActiveEventLoop) {
        for w in &mut self.windows {
            w.exiting();
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if let Some(d) = self.dropping.take_if(|d| Instant::now() >= d.until) {
            self.pop_out(el, d.id, Some(d.at));
        }
        let timers = self.windows.iter_mut().filter_map(App::run_timers).min();
        let drop = self.dropping.as_ref().map(|d| d.until);
        el.set_control_flow(match timers.into_iter().chain(drop).min() {
            Some(d) => ControlFlow::WaitUntil(d),
            None => ControlFlow::Wait,
        });
        self.settle(el);
    }
}

impl App {
    pub(super) fn window_id(&self) -> Option<WindowId> {
        self.window.as_ref().map(|w| w.id())
    }

    fn is_inside(&self, at: PhysicalPosition<f64>) -> bool {
        self.window.as_ref().is_some_and(|w| {
            let size = w.inner_size();
            (0.0..f64::from(size.width)).contains(&at.x)
                && (0.0..f64::from(size.height)).contains(&at.y)
        })
    }

    /// An empty window for tab `id`: as large as this one unless this one fills the screen,
    /// and under the pointer `at` where the window system lets programs place windows (X11).
    fn window_for_tab(
        &self,
        el: &ActiveEventLoop,
        id: u64,
        at: Option<PhysicalPosition<f64>>,
        options: Options,
    ) -> Result<Self, String> {
        let mut spec = self
            .spec_of(id)
            .cloned()
            .ok_or("this tab cannot be moved")?;
        spec.fullscreen = false;
        let mut app = Self::new(options, spec);
        app.clip_sync = self.clip_sync;
        let source = self.window.as_ref();
        if let Some(w) = source.filter(|w| w.fullscreen().is_none() && !w.is_maximized()) {
            app.initial_size = Some(w.inner_size().to_logical::<u32>(w.scale_factor()).into());
        }
        app.create_window(el)?;
        app.first = None; // it only gave the size: the session is already running
        if let (Some(at), Some(Ok(origin)), Some(w)) =
            (at, source.map(|w| w.inner_position()), &app.window)
        {
            let u = self.ui_scale();
            w.set_outer_position(PhysicalPosition::new(
                origin.x + at.x as i32 - HOLD_X * u,
                origin.y + at.y as i32 - HEADER_H * u / 2,
            ));
        }
        Ok(app)
    }
}
