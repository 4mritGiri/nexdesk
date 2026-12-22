//! Files dragged onto the window on Wayland.
//!
//! winit 0.30 implements drag and drop only on X11, so on a Wayland desktop a file dropped on
//! the session window was silently ignored. This listens on winit's own Wayland connection
//! (a separate event queue on a background thread, like `grab.rs`) with a `wl_data_device`,
//! accepts `text/uri-list` drags over our windows and reports them as [`DropEvent`]s.

use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{Arc, Mutex},
};

use winit::window::{Window, WindowId};

/// The windows that take drops; the owner keeps it up to date as windows open and close.
pub type Targets = Arc<Mutex<HashSet<WindowId>>>;

/// What the background listener reports to the window.
#[derive(Debug)]
pub enum DropEvent {
    /// Files are dragged over the window (`true`) or left it (`false`).
    Hover(bool),
    /// Files were dropped.
    Files(Vec<PathBuf>),
}

#[cfg(target_os = "linux")]
pub use linux::start;

#[cfg(not(target_os = "linux"))]
pub fn start(_: &Window, _: Targets, _: impl Fn(WindowId, DropEvent) + Send + 'static) {}

#[cfg(target_os = "linux")]
mod linux {
    use std::io::Read;
    use std::os::fd::{AsFd, FromRawFd, OwnedFd};
    use std::sync::Mutex;

    use wayland_client::backend::Backend;
    use wayland_client::globals::{registry_queue_init, GlobalListContents};
    use wayland_client::protocol::wl_data_device_manager::DndAction;
    use wayland_client::protocol::{
        wl_data_device, wl_data_device_manager, wl_data_offer, wl_registry, wl_seat,
    };
    use wayland_client::{event_created_child, Connection, Dispatch, Proxy, QueueHandle};
    use winit::raw_window_handle::{
        HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle,
    };

    use super::{DropEvent, Targets, Window, WindowId};

    const URI_LIST: &str = "text/uri-list";

    /// Mime types announced for one offer.
    type Mimes = Mutex<Vec<String>>;

    struct State {
        targets: Targets,
        version: u32,
        /// The offer currently dragged over one of our windows, with the serial of its enter event.
        current: Option<(wl_data_offer::WlDataOffer, u32, WindowId)>,
        send: Box<dyn Fn(WindowId, DropEvent) + Send>,
    }

    impl State {
        fn leave(&mut self) {
            if let Some((offer, _, window)) = self.current.take() {
                offer.destroy();
                (self.send)(window, DropEvent::Hover(false));
            }
        }
    }

    impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
        fn event(
            _: &mut Self,
            _: &wl_registry::WlRegistry,
            _: wl_registry::Event,
            _: &GlobalListContents,
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }
    impl Dispatch<wl_seat::WlSeat, ()> for State {
        fn event(
            _: &mut Self,
            _: &wl_seat::WlSeat,
            _: wl_seat::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }
    impl Dispatch<wl_data_device_manager::WlDataDeviceManager, ()> for State {
        fn event(
            _: &mut Self,
            _: &wl_data_device_manager::WlDataDeviceManager,
            _: wl_data_device_manager::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }
    impl Dispatch<wl_data_offer::WlDataOffer, Mimes> for State {
        fn event(
            _: &mut Self,
            _: &wl_data_offer::WlDataOffer,
            event: wl_data_offer::Event,
            mimes: &Mimes,
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            if let wl_data_offer::Event::Offer { mime_type } = event {
                if let Ok(mut m) = mimes.lock() {
                    m.push(mime_type);
                }
            }
        }
    }

    fn has_uris(offer: &wl_data_offer::WlDataOffer) -> bool {
        offer
            .data::<Mimes>()
            .and_then(|m| m.lock().ok().map(|m| m.iter().any(|t| t == URI_LIST)))
            .unwrap_or(false)
    }

    impl Dispatch<wl_data_device::WlDataDevice, ()> for State {
        fn event(
            st: &mut Self,
            _: &wl_data_device::WlDataDevice,
            event: wl_data_device::Event,
            _: &(),
            conn: &Connection,
            _: &QueueHandle<Self>,
        ) {
            match event {
                wl_data_device::Event::Enter {
                    serial,
                    surface,
                    id: Some(offer),
                    ..
                } => {
                    st.leave();
                    // winit's window id is the address of the surface
                    let window = WindowId::from(surface.id().as_ptr() as u64);
                    let ours = st.targets.lock().is_ok_and(|t| t.contains(&window));
                    if !ours || !has_uris(&offer) {
                        offer.destroy();
                        return;
                    }
                    offer.accept(serial, Some(URI_LIST.into()));
                    if st.version >= 3 {
                        offer.set_actions(DndAction::Copy, DndAction::Copy);
                    }
                    st.current = Some((offer, serial, window));
                    (st.send)(window, DropEvent::Hover(true));
                }
                wl_data_device::Event::Enter { id: None, .. } | wl_data_device::Event::Leave => {
                    st.leave()
                }
                wl_data_device::Event::Motion { .. } => {
                    // keep telling the source we take it (some sources ask on every move)
                    if let Some((offer, serial, _)) = &st.current {
                        offer.accept(*serial, Some(URI_LIST.into()));
                    }
                }
                wl_data_device::Event::Drop => {
                    let Some((offer, _, window)) = st.current.take() else {
                        return;
                    };
                    let paths = receive(conn, &offer);
                    if st.version >= 3 {
                        offer.finish();
                    }
                    offer.destroy();
                    let _ = conn.flush();
                    (st.send)(window, DropEvent::Hover(false));
                    if !paths.is_empty() {
                        (st.send)(window, DropEvent::Files(paths));
                    }
                }
                // clipboard offers: not ours to keep
                wl_data_device::Event::Selection { id: Some(offer) } => offer.destroy(),
                _ => {}
            }
        }

        event_created_child!(State, wl_data_device::WlDataDevice, [
            wl_data_device::EVT_DATA_OFFER_OPCODE => (wl_data_offer::WlDataOffer, Mimes::default()),
        ]);
    }

    /// Read the dropped `text/uri-list` (the source writes it into a pipe).
    fn receive(conn: &Connection, offer: &wl_data_offer::WlDataOffer) -> Vec<std::path::PathBuf> {
        let mut fds = [0; 2];
        // SAFETY: plain pipe creation into a local array.
        if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
            return Vec::new();
        }
        // SAFETY: both descriptors were just created and are owned here.
        let (read, write) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
        offer.receive(URI_LIST.into(), write.as_fd());
        drop(write); // only the source keeps a write end, so EOF comes when it is done
        if conn.flush().is_err() {
            return Vec::new();
        }
        let mut data = Vec::new();
        let _ = std::fs::File::from(read)
            .take(4 * 1024 * 1024)
            .read_to_end(&mut data);
        nexdesk_clipboard::parse_uri_list(&String::from_utf8_lossy(&data))
            .into_iter()
            .filter(|p| p.exists())
            .collect()
    }

    /// Listen for drops on `targets` when `window` (any of them) is a Wayland window; does
    /// nothing on X11 (winit handles drops there). Call once per process.
    pub fn start(
        window: &Window,
        targets: Targets,
        send: impl Fn(WindowId, DropEvent) + Send + 'static,
    ) {
        let (Ok(wh), Ok(dh)) = (window.window_handle(), window.display_handle()) else {
            return;
        };
        let (RawWindowHandle::Wayland(_), RawDisplayHandle::Wayland(d)) =
            (wh.as_raw(), dh.as_raw())
        else {
            return;
        };
        let display = d.display.as_ptr() as usize;
        let send: Box<dyn Fn(WindowId, DropEvent) + Send> = Box::new(send);
        let started = std::thread::Builder::new()
            .name("wayland-dnd".into())
            .spawn(move || {
                if let Err(e) = run(display, targets, send) {
                    tracing::warn!("drag and drop unavailable: {e}");
                }
            });
        if let Err(e) = started {
            tracing::warn!("drag and drop unavailable: {e}");
        }
    }

    fn run(
        display: usize,
        targets: Targets,
        send: Box<dyn Fn(WindowId, DropEvent) + Send>,
    ) -> Result<(), String> {
        // Wrap winit's connection (not ours: never closed here). The connection lives as
        // long as the process, so the pointer stays valid for this thread's lifetime.
        let backend = unsafe { Backend::from_foreign_display(display as *mut _) };
        let conn = Connection::from_backend(backend);
        let (globals, mut queue) =
            registry_queue_init::<State>(&conn).map_err(|e| e.to_string())?;
        let qh = queue.handle();
        let manager: wl_data_device_manager::WlDataDeviceManager = globals
            .bind(&qh, 1..=3, ())
            .map_err(|_| "the compositor has no wl_data_device_manager".to_string())?;
        let seat: wl_seat::WlSeat = globals
            .bind(&qh, 1..=1, ())
            .map_err(|_| "no wl_seat".to_string())?;
        let _device = manager.get_data_device(&seat, &qh, ());
        let mut st = State {
            targets,
            version: manager.version(),
            current: None,
            send,
        };
        loop {
            queue
                .blocking_dispatch(&mut st)
                .map_err(|e| e.to_string())?;
        }
    }
}
