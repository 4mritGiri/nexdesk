//! Bottom status bar: status text left; the security of the open sessions and the version right.

use gpui::{div, px, IntoElement, SharedString};

use crate::{components::ico, theme::*};
use gpui::prelude::*;

/// What the open sessions really negotiated (from their live stats).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkSecurity {
    /// Every session verified the computer's certificate.
    pub secure: bool,
    /// Every session signed in with Network Level Authentication.
    pub nla: bool,
}

/// Render the bottom status bar. The security badge shows only while sessions are open, and
/// says what they actually use.
pub fn status_bar(status: impl Into<SharedString>, link: Option<LinkSecurity>) -> impl IntoElement {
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
        // Right: security of the open sessions + version
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .flex_none()
                .when_some(link, |d, l| {
                    let col = if l.secure { ok() } else { warn() };
                    d.child(
                        div()
                            .id("status-security")
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(ico("lock", 11., col))
                            .child(div().text_color(col).child(if l.secure {
                                "TLS"
                            } else {
                                "TLS unverified"
                            }))
                            .when(l.nla, |d| {
                                d.child(div().text_color(dim()).child("/"))
                                    .child(div().child("NLA"))
                            }),
                    )
                })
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
