//! Vector icons and icon tiles.

use gpui::{div, prelude::*, px, IntoElement, SharedString};

use crate::theme::*;

/// Vector icon from `assets/icons`, tinted with `color`.
pub fn ico(name: &str, icon_size: f32, color: gpui::Rgba) -> impl IntoElement {
    gpui::svg()
        .path(SharedString::from(format!("icons/{name}.svg")))
        .size(px(icon_size))
        .flex_none()
        .text_color(color)
}

/// Rounded icon tile used in card headers.
pub fn icon_tile(name: &'static str, tint: gpui::Rgba) -> impl IntoElement {
    div()
        .flex_none()
        .size(px(34.))
        .rounded(px(10.))
        .bg(icon_bg())
        .flex()
        .items_center()
        .justify_center()
        .child(ico(name, 18., tint))
}
