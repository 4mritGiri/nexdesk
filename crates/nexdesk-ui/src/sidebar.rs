//! Collapsible sidebar navigation with icons, labels, and expandable log sub-menus.

use gpui::{div, px, Context, FontWeight, IntoElement, SharedString};

use crate::{app::NexDeskApp, navigation::Screen, primitives::ico, theme::*};
use gpui::prelude::*;
use nexdesk_core::logs::Kind as LogKind;

/// Sidebar navigation button with icon and optional label.
pub fn sidebar_button(
    icon: &'static str,
    label: &'static str,
    collapsed: bool,
    active: bool,
    screen: Screen,
    indent: bool,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    div()
        .id(SharedString::from(format!("nav-{screen:?}")))
        .w_full()
        .h(px(38.))
        .px_3()
        .when(indent, |d| d.pl(px(28.)))
        .flex()
        .items_center()
        .when(collapsed, |d| d.justify_center())
        .gap_3()
        .rounded(px(8.))
        .bg(if active { panel_2() } else { sidebar() })
        .text_color(text())
        .cursor_pointer()
        .when(!active, |d| d.hover(|s| s.bg(row_hover())))
        .on_click(cx.listener(move |this, _event, _window, cx| this.navigate(screen, cx)))
        .child(div().w(px(22.)).flex().justify_center().child(ico(
            icon,
            18.,
            if active {
                accent_hover()
            } else {
                crate::theme::icon()
            },
        )))
        .when(!collapsed, |d| d.child(div().text_sm().child(label)))
}

/// Render the collapsible sidebar.
pub fn sidebar_view(
    active: Screen,
    collapsed: bool,
    logs_open: bool,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let in_logs = matches!(active, Screen::Logs(_));
    let sub = |icon: &'static str, kind: LogKind, cx: &mut Context<NexDeskApp>| {
        sidebar_button(
            icon,
            kind.label(),
            collapsed,
            active == Screen::Logs(kind),
            Screen::Logs(kind),
            !collapsed,
            cx,
        )
    };
    div()
        .id("sidebar")
        .w(px(if collapsed { 60. } else { 220. }))
        .flex_none()
        .bg(sidebar())
        .p_2()
        .flex()
        .flex_col()
        .gap_1()
        .overflow_y_scroll()
        .child(sidebar_button(
            "connections",
            "Connections",
            collapsed,
            active == Screen::Connections,
            Screen::Connections,
            false,
            cx,
        ))
        .child(sidebar_button(
            "devices",
            "Devices",
            collapsed,
            active == Screen::Devices,
            Screen::Devices,
            false,
            cx,
        ))
        .child(sidebar_button(
            "zap",
            "Remote Control",
            collapsed,
            active == Screen::Remote,
            Screen::Remote,
            false,
            cx,
        ))
        .child(sidebar_button(
            "book",
            "Address Books",
            collapsed,
            active == Screen::AddressBooks,
            Screen::AddressBooks,
            false,
            cx,
        ))
        .child(sidebar_button(
            "sessions",
            "Sessions",
            collapsed,
            active == Screen::Sessions,
            Screen::Sessions,
            false,
            cx,
        ))
        .child(div().h(px(1.)).my_2().mx_2().bg(border()))
        .when(!collapsed, |d| {
            d.child(
                div()
                    .id("logs-group")
                    .w_full()
                    .h(px(34.))
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_3()
                    .rounded(px(8.))
                    .text_color(if in_logs { text() } else { icon() })
                    .cursor_pointer()
                    .hover(|s| s.bg(row_hover()))
                    .on_click(cx.listener(|this, _e, _w, cx| {
                        this.logs_open = !this.logs_open;
                        cx.notify();
                    }))
                    .child(div().w(px(22.)).flex().justify_center().child(ico(
                        "logs",
                        18.,
                        if in_logs { accent_hover() } else { icon() },
                    )))
                    .child(
                        div()
                            .flex_1()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Logs"),
                    )
                    .child(ico(
                        if logs_open {
                            "chevron-down"
                        } else {
                            "chevron-right"
                        },
                        14.,
                        dim(),
                    )),
            )
        })
        .when(collapsed || logs_open || in_logs, |d| {
            d.child(sub("log-connection", LogKind::Connection, cx))
                .child(sub("log-file", LogKind::File, cx))
                .child(sub("log-alarm", LogKind::Alarm, cx))
                .child(sub("log-console", LogKind::Console, cx))
        })
        .child(div().h(px(1.)).my_2().mx_2().bg(border()))
        .child(sidebar_button(
            "settings",
            "Settings",
            collapsed,
            active == Screen::Settings,
            Screen::Settings,
            false,
            cx,
        ))
}
