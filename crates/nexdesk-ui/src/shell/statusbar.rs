//! Bottom status bar: relay status left, TLS/NLA/version right.

use gpui::{div, px, IntoElement, SharedString};

use crate::{components::ico, theme::*};
use gpui::prelude::*;

/// Render the bottom status bar matching the reference design.
pub fn status_bar(status: impl Into<SharedString>) -> impl IntoElement {
    let status = status.into();
    div()
        .h(px(28.))
        .px_4()
        .flex()
        .items_center()
        .justify_between()
        .text_xs()
        .text_color(muted())
        .bg(sidebar())
        .border_t_1()
        .border_color(border())
        // Left: dot + status text
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .truncate()
                .child(div().flex_none().size(px(7.)).rounded_full().bg(accent()))
                .child(div().text_color(text()).truncate().child(status.clone())),
        )
        // Right: TLS badge + NLA + version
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
                        .child(ico("lock", 11., ok()))
                        .child(div().text_color(ok()).child("TLS 1.3"))
                        .child(div().text_color(dim()).child("/"))
                        .child(div().child("NLA")),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_color(muted())
                        .child(concat!("NexDesk v", env!("CARGO_PKG_VERSION"))),
                ),
        )
}
