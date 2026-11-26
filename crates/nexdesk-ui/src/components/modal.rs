//! Scaffold shared by every popup: dimmed full-window overlay and a rounded card.

use gpui::{div, prelude::*, px, IntoElement, Rgba};

use crate::theme::*;

/// Full-window scrim that centres its child and blocks the mouse for everything behind it.
pub fn modal_overlay(card: impl IntoElement) -> impl IntoElement {
    div()
        .absolute()
        .inset_0()
        .occlude()
        .bg(scrim())
        .flex()
        .items_center()
        .justify_center()
        .child(card)
}

/// Popup card of the given width, background and vertical gap between its children.
pub fn modal_card(width: f32, background: Rgba, gap: f32) -> gpui::Div {
    div()
        .w(px(width))
        .p_6()
        .rounded(px(16.))
        .bg(background)
        .border_1()
        .border_color(border())
        .shadow_lg()
        .flex()
        .flex_col()
        .gap(px(gap))
}
