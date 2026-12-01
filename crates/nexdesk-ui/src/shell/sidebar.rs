//! Collapsible sidebar: navigation generated from `navigation::PRIMARY` / `LOGS`, plus the
//! user dock and relay indicator pinned to the bottom.

use gpui::{
    anchored, deferred, div, point, prelude::*, px, relative, Anchor, Context, Div, FontWeight,
    IntoElement, SharedString, Stateful,
};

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

/// One connection in the sidebar folder tree.
pub struct TreeItem {
    pub name: SharedString,
    /// Answered the last reachability probe (`None`: not measured yet).
    pub online: Option<bool>,
}

/// An address book shown as a folder (or "Other" for connections in no book).
pub struct Folder {
    pub name: SharedString,
    pub open: bool,
    pub items: Vec<TreeItem>,
}

/// Everything the sidebar needs to draw itself.
pub struct SidebarState {
    /// The "Folders" section is expanded.
    pub tree_open: bool,
    pub folders: Vec<Folder>,
    pub active: Screen,
    pub collapsed: bool,
    pub logs_open: bool,
    /// Entry under the pointer (collapsed sidebar only), see [`hover_label`].
    pub hover: Option<SharedString>,
    pub counts: Counts,
    pub user: String,
    /// Saved endpoints that answered the last probe, how many there are, and the mean latency.
    pub net_online: usize,
    pub net_total: usize,
    pub net_avg_ms: Option<u32>,
}

fn badge_noun(b: Badge) -> &'static str {
    match b {
        Badge::Connections => "saved",
        Badge::Devices => "endpoints",
        Badge::Clients => "clients",
        Badge::Vault => "stored",
        Badge::ActiveSessions => "running",
    }
}

fn badge_tone(b: Badge) -> Tone {
    match b {
        Badge::Connections => Tone::Neutral,
        Badge::Devices | Badge::Vault => Tone::Ok,
        Badge::Clients | Badge::ActiveSessions => Tone::Accent,
    }
}

/// Dark label pill with a left-pointing arrow, drawn beside `key`'s element while it is
/// hovered in the collapsed sidebar. Painted deferred so the scroll area cannot clip it.
fn hover_label(
    d: Stateful<Div>,
    key: impl Into<SharedString>,
    label: impl Into<SharedString>,
    st: &SidebarState,
    cx: &mut Context<NexDeskApp>,
) -> Stateful<Div> {
    if !st.collapsed {
        return d;
    }
    let key: SharedString = key.into();
    let shown = st.hover.as_ref() == Some(&key);
    let label: SharedString = label.into();
    d.relative()
        .on_hover(cx.listener(move |this, hovered: &bool, _w, cx| {
            if *hovered {
                if this.sidebar_hover.as_ref() != Some(&key) {
                    this.sidebar_hover = Some(key.clone());
                    cx.notify();
                }
            } else if this.sidebar_hover.as_ref() == Some(&key) {
                this.sidebar_hover = None;
                cx.notify();
            }
        }))
        .when(shown, |d| {
            d.child(
                div()
                    .absolute()
                    .left(relative(1.))
                    .top(relative(0.5))
                    .child(
                        deferred(
                            anchored()
                                .anchor(Anchor::LeftCenter)
                                .offset(point(px(8.), px(0.)))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .child(
                                            gpui::svg()
                                                .path("icons/tooltip-arrow.svg")
                                                .w(px(6.))
                                                .h(px(12.))
                                                .flex_none()
                                                .text_color(tooltip_bg()),
                                        )
                                        .child(
                                            div()
                                                .px(px(10.))
                                                .py(px(6.))
                                                .rounded(px(6.))
                                                .bg(tooltip_bg())
                                                .shadow_md()
                                                .text_sm()
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(tooltip_text())
                                                .whitespace_nowrap()
                                                .child(label),
                                        ),
                                ),
                        )
                        .with_priority(2),
                    ),
            )
        })
}

/// One navigation row (icon, label, optional counter). `indent` marks a Logs sub-entry,
/// which the collapsed sidebar draws slightly smaller.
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
    let sub = st.collapsed && indent;
    let label = match count {
        Some((b, n)) => format!("{} · {n} {}", item.label, badge_noun(b)),
        None => item.label.to_string(),
    };
    let key = format!("nav-{screen:?}");
    let row = div()
        .id(SharedString::from(key.clone()))
        .w_full()
        .h(px(if sub { 34. } else { 38. }))
        .min_h(px(if sub { 30. } else { 32. }))
        .when(!st.collapsed, |d| {
            d.px_3().when(indent, |d| d.pl(px(14.))).gap_3()
        })
        .flex()
        .items_center()
        .rounded(px(10.))
        .when(st.collapsed, |d| d.justify_center())
        .bg(if active { accent_soft() } else { sidebar() })
        .when(active, |d| d.border_1().border_color(border_strong()))
        .text_color(if active { text() } else { muted() })
        .cursor_pointer()
        .when(!active, |d| d.hover(|s| s.bg(row_hover())))
        .on_click(cx.listener(move |this, _e, _w, cx| this.navigate(screen, cx)))
        .child(div().w(px(22.)).flex().justify_center().child(ico(
            item.icon,
            if sub { 16. } else { 18. },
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
        });
    hover_label(row, key, label, st, cx)
}

fn divider() -> impl IntoElement {
    div().h(px(1.)).my_2().mx_2().bg(border())
}

/// Header row that expands the Logs group.
fn logs_group(st: &SidebarState, cx: &mut Context<NexDeskApp>) -> impl IntoElement {
    let in_logs = matches!(st.active, Screen::Logs(_));
    // Collapsed + expanded group: tile behind the icon, like an open folder.
    let open_tile = st.collapsed && st.logs_open;
    let row = div()
        .id("logs-group")
        .w_full()
        .h(px(if st.collapsed { 38. } else { 34. }))
        .min_h(px(30.))
        .when(!st.collapsed, |d| d.px_3().gap_3())
        .when(st.collapsed, |d| d.justify_center())
        .when(open_tile, |d| {
            d.bg(panel_2()).border_1().border_color(border_strong())
        })
        .flex()
        .items_center()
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
        .when(!st.collapsed, |d| {
            d.child(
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
        });
    hover_label(row, "logs-group", "Logs", st, cx)
}

/// Header row of the "Folders" section (address books with their connections).
fn tree_header(st: &SidebarState, cx: &mut Context<NexDeskApp>) -> impl IntoElement {
    div()
        .id("tree-header")
        .w_full()
        .h(px(34.))
        .min_h(px(30.))
        .px_3()
        .gap_3()
        .flex()
        .items_center()
        .rounded(px(10.))
        .text_color(muted())
        .cursor_pointer()
        .hover(|s| s.bg(row_hover()))
        .on_click(cx.listener(|this, _e, _w, cx| {
            this.tree_open = !this.tree_open;
            cx.notify();
        }))
        .child(div().w(px(22.)).flex().justify_center().child(ico("book", 18., icon())))
        .child(
            div()
                .flex_1()
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .child("Folders"),
        )
        .child(ico(
            if st.tree_open {
                "chevron-down"
            } else {
                "chevron-right"
            },
            14.,
            dim(),
        ))
}

/// A folder row and, when open, its connections. A click on a connection connects; the
/// pencil shown on hover opens it in the editor.
fn tree_folder(f: &Folder, cx: &mut Context<NexDeskApp>) -> impl IntoElement {
    let name = f.name.clone();
    let mut col = div().flex().flex_col().gap(px(2.));
    col = col.child(
        div()
            .id(SharedString::from(format!("folder-{}", f.name)))
            .h(px(30.))
            .min_h(px(28.))
            .pl(px(14.))
            .pr_2()
            .gap_2()
            .flex()
            .items_center()
            .rounded(px(8.))
            .cursor_pointer()
            .hover(|s| s.bg(row_hover()))
            .on_click(cx.listener(move |this, _e, _w, cx| {
                if !this.folders_open.remove(name.as_ref()) {
                    this.folders_open.insert(name.to_string());
                }
                cx.notify();
            }))
            .child(ico(
                if f.open { "chevron-down" } else { "chevron-right" },
                12.,
                dim(),
            ))
            .child(
                div()
                    .flex_1()
                    .truncate()
                    .text_sm()
                    .text_color(text())
                    .child(f.name.clone()),
            )
            .child(div().text_xs().text_color(dim()).child(f.items.len().to_string())),
    );
    if f.open {
        let mut items = div()
            .ml(px(20.))
            .pl_2()
            .border_l_1()
            .border_color(border())
            .flex()
            .flex_col()
            .gap(px(2.));
        if f.items.is_empty() {
            items = items.child(div().px_2().py_1().text_xs().text_color(dim()).child("Empty"));
        }
        for it in &f.items {
            let (connect, edit) = (it.name.clone(), it.name.clone());
            let group = SharedString::from(format!("tree-row-{}-{}", f.name, it.name));
            let dot = match it.online {
                Some(true) => ok(),
                Some(false) => danger(),
                None => dim(),
            };
            items = items.child(
                div()
                    .id(SharedString::from(format!("tree-{}-{}", f.name, it.name)))
                    .group(group.clone())
                    .h(px(28.))
                    .min_h(px(26.))
                    .px_2()
                    .gap_2()
                    .flex()
                    .items_center()
                    .rounded(px(8.))
                    .cursor_pointer()
                    .hover(|s| s.bg(row_hover()))
                    .on_click(cx.listener(move |this, _e, window, cx| {
                        this.connect_to_profile(&connect, window, cx);
                    }))
                    .child(div().flex_none().size(px(7.)).rounded_full().bg(dot))
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .text_sm()
                            .text_color(muted())
                            .child(it.name.clone()),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("tree-edit-{}-{}", f.name, it.name)))
                            .invisible()
                            .group_hover(group, |s| s.visible())
                            .flex_none()
                            .size(px(22.))
                            .rounded(px(6.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .hover(|s| s.bg(panel_2()))
                            .on_click(cx.listener(move |this, _e, window, cx| {
                                cx.stop_propagation();
                                this.edit_profile_named(&edit, window, cx);
                            }))
                            .child(ico("pencil", 12., muted())),
                    ),
            );
        }
        col = col.child(items);
    }
    col
}

/// Avatar, name, role and the settings shortcut.
fn user_dock(st: &SidebarState, cx: &mut Context<NexDeskApp>) -> impl IntoElement {
    // Build initials from first two words
    let initials: String = st
        .user
        .split_whitespace()
        .take(2)
        .filter_map(|w| w.chars().next())
        .collect::<String>()
        .to_uppercase();
    let initials = if initials.is_empty() {
        st.user.chars().take(2).collect::<String>().to_uppercase()
    } else {
        initials
    };

    let avatar = div()
        .relative()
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
        .child(initials)
        .child(
            div()
                .absolute()
                .bottom(px(-1.))
                .right(px(-1.))
                .size(px(9.))
                .rounded_full()
                .bg(ok())
                .border_1()
                .border_color(sidebar()),
        );

    let settings_btn = hover_label(
        div()
            .id("dock-settings")
            .flex_none()
            .size(px(34.))
            .rounded(px(10.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(row_hover()))
            .on_click(cx.listener(|this, _e, _w, cx| this.navigate(SETTINGS.screen, cx)))
            .child(ico(SETTINGS.icon, 16., icon())),
        "dock-settings",
        SETTINGS.label,
        st,
        cx,
    );

    let user_card = div()
        .id("user-dock-btn")
        .when(!st.collapsed, |d| d.flex_1().min_w_0().px_2().py_1p5())
        .when(st.collapsed, |d| d.size(px(40.)).justify_center())
        .flex()
        .items_center()
        .gap_2()
        .rounded(px(12.))
        .bg(panel())
        .border_1()
        .border_color(border())
        .cursor_pointer()
        .hover(|s| s.bg(hover()))
        .on_click(cx.listener(|this, _e, _w, cx| {
            this.user_menu_open = !this.user_menu_open;
            cx.notify();
        }))
        .child(avatar)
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
                    .child(div().text_xs().text_color(dim()).child("Enterprise · Pro")),
            )
            .child(
                div()
                    .flex_none()
                    .p_1()
                    .child(ico("chevron-down", 12., dim())),
            )
        });
    let user_card = hover_label(
        user_card,
        "user-dock-btn",
        format!("{} · Online", st.user),
        st,
        cx,
    );

    if st.collapsed {
        div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .gap_1()
            .child(user_card)
            .child(settings_btn)
    } else {
        div()
            .w_full()
            .flex()
            .items_center()
            .gap_2()
            .child(user_card)
            .child(settings_btn)
    }
}

/// Reachability of the saved endpoints, measured by the app (see `app/probe.rs`).
fn network_indicator(st: &SidebarState, cx: &mut Context<NexDeskApp>) -> impl IntoElement {
    let collapsed = st.collapsed;
    let (online, total) = (st.net_online, st.net_total);
    let (color, summary) = if total == 0 {
        (dim(), "No endpoints".to_string())
    } else if online == 0 {
        (danger(), format!("0 of {total} reachable"))
    } else if online < total {
        (warn(), format!("{online} of {total} reachable"))
    } else {
        (ok(), format!("All {total} reachable"))
    };
    let right = match (total, st.net_avg_ms) {
        (0, _) => "-".to_string(),
        (_, Some(ms)) => format!("{ms} ms"),
        _ => format!("{online}/{total}"),
    };
    let label = match (total, st.net_avg_ms) {
        (0, _) => summary,
        (_, Some(ms)) => format!("{summary} · {ms} ms"),
        _ => summary,
    };
    let row = div()
        .id("network-indicator")
        .w_full()
        .h(px(28.))
        .px_2p5()
        .rounded(px(10.))
        .bg(panel())
        .border_1()
        .border_color(border())
        .flex()
        .items_center()
        .gap_2()
        .when(collapsed, |d| d.justify_center())
        .child(div().flex_none().size(px(7.)).rounded_full().bg(color))
        .when(!collapsed, |d| {
            d.child(
                div()
                    .flex_1()
                    .text_xs()
                    .text_color(muted())
                    .child("Endpoints"),
            )
            .child(div().text_xs().text_color(color).child(right))
        });
    hover_label(row, "network-indicator", label, st, cx)
}

/// Render the collapsible sidebar.
pub fn sidebar_view(st: SidebarState, cx: &mut Context<NexDeskApp>) -> impl IntoElement {
    let in_logs = matches!(st.active, Screen::Logs(_));
    // Rows may give up a few pixels to fit a short window, down to their minimum height;
    // beyond that the list scrolls.
    let mut nav = div()
        .id("nav-scroll")
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .gap_1()
        .overflow_y_scroll();
    if !st.collapsed {
        nav = nav.child(
            div()
                .px_3()
                .pt_1()
                .pb_2()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(dim())
                .child("WORKSPACE"),
        );
    }
    for item in PRIMARY {
        nav = nav.child(nav_row(item, &st, false, cx));
    }
    // Address books as folders (expanded sidebar only: names need the room)
    if !st.collapsed && !st.folders.is_empty() {
        nav = nav.child(divider());
        nav = nav.child(tree_header(&st, cx));
        if st.tree_open {
            let mut tree = div().flex().flex_col().gap(px(2.));
            for f in &st.folders {
                tree = tree.child(tree_folder(f, cx));
            }
            nav = nav.child(tree);
        }
    }
    nav = nav.child(divider());
    nav = nav.child(logs_group(&st, cx));
    if st.collapsed {
        // Icon-only sub-menu, shown only while the Logs group is toggled open.
        if st.logs_open {
            for item in LOGS {
                nav = nav.child(nav_row(item, &st, true, cx));
            }
        }
    } else if st.logs_open || in_logs {
        let mut sub = div()
            .ml_5()
            .pl_2()
            .border_l_1()
            .border_color(border())
            .flex()
            .flex_col()
            .gap_1();
        for item in LOGS {
            sub = sub.child(nav_row(item, &st, true, cx));
        }
        nav = nav.child(sub);
    }
    div()
        .id("sidebar")
        .w(px(if st.collapsed { 58. } else { 244. }))
        .flex_none()
        .bg(sidebar())
        .p_2()
        .flex()
        .flex_col()
        .gap_2()
        .child(nav)
        .child(divider())
        .child(user_dock(&st, cx))
        .child(network_indicator(&st, cx))
}
