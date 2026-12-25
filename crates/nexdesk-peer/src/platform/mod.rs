//! Operating-system backends for sharing this computer's screen and injecting input.
//! Each backend provides `Display`, `Capture` and `Injector` with the same API; the session code in
//! `host.rs` is platform independent.
#[cfg(target_os = "linux")]
mod linux;
#[cfg(all(target_os = "linux", feature = "wayland"))]
pub use linux::wayland;
#[cfg(target_os = "linux")]
pub use linux::{Capture, Display, Injector};

// The Windows backend's arithmetic is plain Rust, so it is compiled and tested everywhere.
mod win_geom;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{Capture, Display, Injector};

#[cfg(not(any(target_os = "linux", windows)))]
mod unsupported;
#[cfg(not(any(target_os = "linux", windows)))]
pub use unsupported::{Capture, Display, Injector};
