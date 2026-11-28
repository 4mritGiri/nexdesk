//! GPUI presentation layer of NexDesk.
//!
//! * `app`        window root, actions and dialogs
//! * `shell`      permanent chrome: header, sidebar, status bar
//! * `screens`    one module per sidebar destination
//! * `components` shared building blocks (button, badge, card, ...)
//! * `theme`      palettes and colour tokens
pub mod app;
pub mod assets;
pub mod components;
#[cfg(unix)]
pub mod instance;
pub mod keyring;
pub mod navigation;
pub mod screens;
pub mod shell;
pub mod state;
pub mod theme;
