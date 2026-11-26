//! Collapsible sidebar: navigation generated from `navigation::PRIMARY` / `LOGS`, plus the
//! user dock and relay indicator pinned to the bottom.

use gpui::{div, prelude::*, px, Context, FontWeight, IntoElement, SharedString};

use crate::{
    app::NexDeskApp,
    components::{badge, ico, Tone},
    navigation::{Badge, NavItem, Screen, LOGS, PRIMARY, SETTINGS},
    theme::*,
};

/// Live numbers shown as badges next to sidebar labels.
#[derive(Clone, Copy, Default)]
pub struct Counts {
    pub connections: usize,
    pub devices: usize,
    pub clients: usize,
    pub vault: usize,
    pub active_sessions: usize,
}

impl Counts {
    fn get(&self, b: Badge) -> usize {
        match b {
            Badge::Connections => self.connections,
            Badge::Devices => self.devices,
            Badge::Clients => self.clients,
            Badge::Vault => self.vault,
            Badge::ActiveSessions => self.active_sessions,
        }
    }
}

/// Everything the sidebar needs to draw itself.
pub struct SidebarState {
    pub active: Screen,
    pub collapsed: bool,
    pub logs_open: bool,
    pub counts: Counts,
    pub user: String,
}

fn badge_tone(b: Badge) -> Tone {
    match b {
        Badge::Connections => Tone::Neutral,
        Badge::Devices | Badge::Vault => Tone::Ok,
        Badge::Clients | Badge::ActiveSessions => Tone::Accent,
    }
}

/// One navigation row (icon, label, optional counter).
fn nav_row(
    item: NavItem,
    st: &SidebarState,
    indent: bool,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let active = st.active == item.screen;
    let screen = item.screen;
    let count = item
        .badge
        .map(|b| (b, st.counts.get(b)))
        .filter(|(_, n)| *n > 0);
    div()
        .id(SharedString::from(format!("nav-{screen:?}")))
        .w_full()
        .h(px(38.))
        .px_3()
        .when(indent, |d| d.pl(px(28.)))
        .flex()
        .items_center()
        .gap_3()
        .rounded(px(10.))
        .when(st.collapsed, |d| d.justify_center())
        .bg(if active { accent_soft() } else { sidebar() })
        .text_color(if active { text() } else { muted() })
        .cursor_pointer()
        .when(!active, |d| d.hover(|s| s.bg(row_hover())))
        .on_click(cx.listener(move |this, _e, _w, cx| this.navigate(screen, cx)))
        .child(div().w(px(22.)).flex().justify_center().child(ico(
            item.icon,
            18.,
            if active { accent() } else { icon() },
        )))
        .when(!st.collapsed, |d| {
            d.child(
                div()
                    .flex_1()
                    .text_sm()
                    .font_weight(FontWeight::MEDIUM)
                    .child(item.label),
            )
            .when_some(count, |d, (b, n)| {
                d.child(badge(n.to_string(), badge_tone(b)))
            })
        })
}

fn divider() -> impl IntoElement {
    div().h(px(1.)).my_2().mx_2().bg(border())
}

/// Header row that expands the Logs group.
fn logs_group(st: &SidebarState, cx: &mut Context<NexDeskApp>) -> impl IntoElement {
    let in_logs = matches!(st.active, Screen::Logs(_));
    div()
        .id("logs-group")
        .w_full()
        .h(px(34.))
        .px_3()
        .flex()
        .items_center()
        .gap_3()
        .rounded(px(10.))
        .text_color(if in_logs { text() } else { muted() })
        .cursor_pointer()
        .hover(|s| s.bg(row_hover()))
        .on_click(cx.listener(|this, _e, _w, cx| {
            this.logs_open = !this.logs_open;
            cx.notify();
        }))
        .child(div().w(px(22.)).flex().justify_center().child(ico(
            "logs",
            18.,
            if in_logs { accent() } else { icon() },
        )))
        .child(
            div()
                .flex_1()
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .child("Logs"),
        )
        .child(ico(
            if st.logs_open {
                "chevron-down"
            } else {
                "chevron-right"
            },
            14.,
            dim(),
        ))
}

/// Avatar, name and the settings shortcut.
fn user_dock(st: &SidebarState, cx: &mut Context<NexDeskApp>) -> impl IntoElement {
    let initials: String = st.user.chars().take(2).collect::<String>().to_uppercase();
    div()
        .flex()
        .items_center()
        .gap_2()
        .p_2()
        .rounded(px(12.))
        .bg(panel())
        .border_1()
        .border_color(border())
        .child(
            div()
                .flex_none()
                .size(px(30.))
                .rounded_full()
                .bg(accent())
                .text_color(on_accent())
                .text_xs()
                .font_weight(FontWeight::BOLD)
                .flex()
                .items_center()
                .justify_center()
                .child(initials),
        )
        .when(!st.collapsed, |d| {
            d.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .child(st.user.clone()),
                    )
                    .child(div().text_xs().text_color(dim()).child("Local workspace")),
            )
            .child(
                div()
                    .id("dock-settings")
                    .p_1()
                    .rounded(px(8.))
                    .cursor_pointer()
                    .hover(|s| s.bg(hover()))
                    .on_click(cx.listener(|this, _e, _w, cx| this.navigate(SETTINGS.screen, cx)))
                    .child(ico(SETTINGS.icon, 16., icon())),
            )
        })
}

/// Render the collapsible sidebar.
pub fn sidebar_view(st: SidebarState, cx: &mut Context<NexDeskApp>) -> impl IntoElement {
    let in_logs = matches!(st.active, Screen::Logs(_));
    let mut nav = div()
        .id("nav-scroll")
        .flex_1()
        .flex()
        .flex_col()
        .gap_1()
        .overflow_y_scroll();
    if !st.collapsed {
        nav = nav.child(
            div()
                .px_3()
                .pb_1()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(dim())
                .child("WORKSPACE"),
        );
    }
    for item in PRIMARY {
        nav = nav.child(nav_row(item, &st, false, cx));
    }
    nav = nav.child(divider());
    if !st.collapsed {
        nav = nav.child(logs_group(&st, cx));
    }
    if st.collapsed || st.logs_open || in_logs {
        for item in LOGS {
            nav = nav.child(nav_row(item, &st, !st.collapsed, cx));
        }
    }
    div()
        .id("sidebar")
        .w(px(if st.collapsed { 68. } else { 244. }))
        .flex_none()
        .bg(sidebar())
        .p_2()
        .flex()
        .flex_col()
        .gap_2()
        .child(nav)
        .child(divider())
        .child(user_dock(&st, cx))
}
