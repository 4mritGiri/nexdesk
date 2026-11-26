//! Bottom status bar showing connection status, TLS info, and version.

use gpui::{div, px, IntoElement, SharedString};

use crate::theme::*;
use gpui::prelude::*;

/// Render the bottom status bar.
pub fn status_bar(status: impl Into<SharedString>) -> impl IntoElement {
    let status = status.into();
    div()
        .h(px(30.))
        .px_4()
        .flex()
        .items_center()
        .justify_between()
        .text_xs()
        .text_color(muted())
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .truncate()
                .child(div().size(px(7.)).rounded_full().bg(accent()).flex_none())
                .child(div().text_color(text()).truncate().child(status.clone())),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .flex_none()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_color(ok())
                        .child("TLS 1.3"),
                )
                .child("NexDesk v0.2.0"),
        )
}
