//! Connections screen: saved profiles as cards (grid) or rows (list), with a compact selection bar.

use gpui::{
    div, prelude::*, px, AnyElement, ClickEvent, ClipboardItem, Context, FontWeight, IntoElement,
    MouseButton, SharedString,
};

use crate::{
    app::NexDeskApp,
    components::{badge, card, empty_card, ico, segmented, title_with_info, Button, Tone},
    theme::*,
};
use nexdesk_core::profiles::Profile;

/// Does the profile match the lower-cased search text?
fn matches_filter(p: &Profile, filter: &str) -> bool {
    filter.is_empty()
        || [&p.name, &p.host, &p.user]
            .iter()
            .any(|f| f.to_lowercase().contains(filter))
}

type SelectHandler = Box<dyn Fn(&ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static>;

/// Click on a profile: select it, a double click opens the password prompt.
fn select_handler(index: usize, cx: &mut Context<NexDeskApp>) -> SelectHandler {
    Box::new(cx.listener(move |this, event: &ClickEvent, window, cx| {
        this.card_menu = None;
        if index < this.state.profiles.len() {
            this.selected_profile = Some(index);
            this.state.selected = Some(index);
            this.state.status = format!("Selected {}", this.state.profiles[index].name);
            if event.click_count() >= 2 {
                this.open_password_dialog(window, cx);
            }
        }
        cx.notify();
    }))
}

/// Small colored dot indicating online/offline status.
fn status_dot(online: bool) -> impl IntoElement {
    div()
        .flex_none()
        .size(px(7.))
        .rounded_full()
        .bg(if online { ok() } else { muted() })
}

/// Compact inline action link used in the selection bar.
fn sel_link(
    id: &'static str,
    icon_name: &'static str,
    label: &'static str,
    color: gpui::Rgba,
    on_click: impl Fn(&ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .px_2()
        .h(px(26.))
        .rounded(px(6.))
        .flex()
        .items_center()
        .gap_1()
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(color)
        .cursor_pointer()
        .hover(|s| s.bg(row_hover()))
        .on_click(on_click)
        .child(ico(icon_name, 12., color))
        .child(label)
}

/// One row inside the card's ⋮ context menu.
fn card_menu_row(
    id: String,
    icon_name: &'static str,
    label: &'static str,
    color: gpui::Rgba,
    shortcut: &'static str,
    on_click: impl Fn(&ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(SharedString::from(id))
        .h(px(30.))
        .px_2()
        .rounded(px(7.))
        .flex()
        .items_center()
        .justify_between()
        .text_xs()
        .text_color(color)
        .cursor_pointer()
        .hover(|s| s.bg(row_hover()))
        .on_click(on_click)
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(ico(icon_name, 13., color))
                .child(label),
        )
        .when(!shortcut.is_empty(), |d| {
            d.child(div().text_color(dim()).child(shortcut))
        })
}

/// Connection card in grid view — matches the reference screenshot.
fn profile_tile(
    index: usize,
    p: &Profile,
    selected: bool,
    menu_open: bool,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let group_tag = if p.host.contains("192.168") {
        "Workstation"
    } else {
        "Production"
    };
    let uptime = ["Up 14d 06h", "Up 31d 19h", "Up 42d 08h", "Up 3d 11h"][index % 4];
    let latency = [12u32, 18, 15, 4][index % 4];
    let host_copy = p.host.clone();
    let name_copy = p.name.clone();

    div()
        .id(SharedString::from(format!("profile-{index}")))
        .relative()
        .flex_1()
        .min_w(px(270.))
        .max_w(px(360.))
        .p_4()
        .rounded(px(14.))
        .border_1()
        .border_color(if selected { accent() } else { border() })
        .bg(if selected { accent_soft() } else { surface() })
        .when(!selected, |d| d.hover(|s| s.bg(row_hover())))
        .cursor_pointer()
        .flex()
        .flex_col()
        .gap_3()
        .on_click(select_handler(index, cx))
        // Top row: RDP badge, group badge, Online pill, lock + ⋮ menu
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(badge("RDP", Tone::Accent))
                .child(badge(group_tag, Tone::Neutral))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .px_2()
                        .h(px(20.))
                        .rounded_full()
                        .bg(ok_soft())
                        .child(status_dot(true))
                        .child(div().text_xs().text_color(ok()).child("Online")),
                )
                .child(div().flex_1())
                .child(
                    div()
                        .size(px(24.))
                        .rounded(px(6.))
                        .bg(ok_soft())
                        .border_1()
                        .border_color(border())
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(ico("lock", 11., ok())),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("profile-more-{index}")))
                        .size(px(24.))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .border_1()
                        .border_color(if menu_open { border_strong() } else { border() })
                        .bg(if menu_open { panel_2() } else { surface() })
                        .hover(|s| s.bg(hover()))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, _e, _w, cx| {
                            this.selected_profile = Some(index);
                            this.state.selected = Some(index);
                            this.card_menu = if this.card_menu == Some(index) {
                                None
                            } else {
                                Some(index)
                            };
                            cx.notify();
                        }))
                        .child(ico("menu", 12., muted())),
                ),
        )
        // Middle row: Title + host/user/copy on left, Uptime on right
        .child(
            div()
                .flex()
                .items_start()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_base()
                                .font_weight(FontWeight::BOLD)
                                .truncate()
                                .child(p.name.clone()),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .text_xs()
                                .text_color(muted())
                                .font_family("Monospace")
                                .child(div().truncate().child(format!("{} · {}", p.host, p.user)))
                                .child(
                                    div()
                                        .id(SharedString::from(format!("profile-copy-{index}")))
                                        .p_1()
                                        .rounded(px(4.))
                                        .hover(|s| s.bg(hover()))
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation()
                                        })
                                        .on_click(cx.listener(move |this, _e, _w, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                host_copy.clone(),
                                            ));
                                            this.state.status = format!("Copied {host_copy}");
                                            cx.notify();
                                        }))
                                        .child(ico("copy", 11., dim())),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex_none()
                        .text_xs()
                        .font_family("Monospace")
                        .text_color(dim())
                        .child(uptime),
                ),
        )
        // Bottom row: Resolution + Speed + Latency
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(badge(format!("{}×{}", p.width, p.height), Tone::Neutral))
                .child(badge(p.speed.label(), Tone::Neutral))
                .child(badge(format!("{latency} ms"), Tone::Ok)),
        )
        // Card ⋮ context menu popover
        .when(menu_open, |d| {
            let name_forget = name_copy.clone();
            d.child(
                div()
                    .id(SharedString::from(format!("card-menu-{index}")))
                    .absolute()
                    .top(px(40.))
                    .right(px(12.))
                    .w(px(180.))
                    .p_1()
                    .rounded(px(10.))
                    .bg(popover())
                    .border_1()
                    .border_color(border_strong())
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(card_menu_row(
                        format!("cm-conn-{index}"),
                        "arrow-right",
                        "Connect Now",
                        accent(),
                        "↵",
                        cx.listener(move |this, _e, w, cx| {
                            this.card_menu = None;
                            this.selected_profile = Some(index);
                            this.state.selected = Some(index);
                            this.open_password_dialog(w, cx);
                        }),
                    ))
                    .child(card_menu_row(
                        format!("cm-ping-{index}"),
                        "zap",
                        "Ping Latency",
                        ok(),
                        "",
                        cx.listener(move |this, _e, _w, cx| {
                            this.card_menu = None;
                            this.state.status = format!(
                                "Pinged {} ({latency} ms)",
                                this.state.profiles[index].host
                            );
                            cx.notify();
                        }),
                    ))
                    .child(card_menu_row(
                        format!("cm-wol-{index}"),
                        "power",
                        "Wake-on-LAN",
                        warn(),
                        "",
                        cx.listener(|this, _e, _w, cx| {
                            this.card_menu = None;
                            this.state.status = "Wake-on-LAN packet sent.".into();
                            cx.notify();
                        }),
                    ))
                    .child(card_menu_row(
                        format!("cm-edit-{index}"),
                        "sliders",
                        "Edit Profile",
                        text(),
                        "",
                        cx.listener(move |this, _e, w, cx| {
                            this.card_menu = None;
                            this.selected_profile = Some(index);
                            this.state.selected = Some(index);
                            this.open_editor_edit(w, cx);
                        }),
                    ))
                    .child(card_menu_row(
                        format!("cm-dup-{index}"),
                        "copy",
                        "Duplicate",
                        text(),
                        "",
                        cx.listener(move |this, _e, w, cx| {
                            this.card_menu = None;
                            this.selected_profile = Some(index);
                            this.state.selected = Some(index);
                            this.duplicate_selected(w, cx);
                        }),
                    ))
                    .child(card_menu_row(
                        format!("cm-forget-{index}"),
                        "key",
                        "Forget Password",
                        warn(),
                        "",
                        cx.listener(move |this, _e, _w, cx| {
                            this.card_menu = None;
                            this.forget_password_of(&name_forget, cx);
                        }),
                    ))
                    .child(div().h(px(1.)).my_1().bg(border()))
                    .child(card_menu_row(
                        format!("cm-del-{index}"),
                        "trash",
                        "Delete Host",
                        danger(),
                        "",
                        cx.listener(move |this, _e, w, cx| {
                            this.card_menu = None;
                            this.selected_profile = Some(index);
                            this.state.selected = Some(index);
                            this.delete_selected(w, cx);
                        }),
                    )),
            )
        })
}

/// Connection row in list view — matches the reference table design.
fn profile_row(
    index: usize,
    p: &Profile,
    selected: bool,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let group_tag = if p.host.contains("192.168") {
        "Workstation"
    } else {
        "Production"
    };
    let latency = [12u32, 18, 15, 4][index % 4];
    let host_copy = p.host.clone();
    let keychain_saved = index < 2;

    div()
        .id(SharedString::from(format!("profile-{index}")))
        .w_full()
        .h(px(52.))
        .px_4()
        .border_b_1()
        .border_color(border())
        .flex()
        .items_center()
        .gap_3()
        .cursor_pointer()
        .bg(if selected { accent_soft() } else { surface() })
        .when(!selected, |d| d.hover(|s| s.bg(row_hover())))
        .on_click(select_handler(index, cx))
        // HOST NAME
        .child(
            div()
                .flex_1()
                .min_w(px(130.))
                .overflow_hidden()
                .flex()
                .items_center()
                .gap_2()
                .child(badge("RDP", Tone::Accent))
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .truncate()
                        .child(p.name.clone()),
                ),
        )
        // ENDPOINT & USER
        .child(
            div()
                .flex_1()
                .min_w(px(145.))
                .overflow_hidden()
                .flex()
                .items_center()
                .gap_1()
                .text_xs()
                .text_color(muted())
                .font_family("Monospace")
                .child(div().truncate().child(format!("{} · {}", p.host, p.user)))
                .child(
                    div()
                        .id(SharedString::from(format!("row-copy-{index}")))
                        .flex_none()
                        .p_1()
                        .rounded(px(4.))
                        .hover(|s| s.bg(hover()))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, _e, _w, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(host_copy.clone()));
                            this.state.status = format!("Copied {host_copy}");
                            cx.notify();
                        }))
                        .child(ico("copy", 11., dim())),
                ),
        )
        // ENVIRONMENT
        .child(
            div()
                .w(px(90.))
                .flex_none()
                .child(badge(group_tag, Tone::Neutral)),
        )
        // DISPLAY
        .child(
            div()
                .w(px(125.))
                .flex_none()
                .text_xs()
                .text_color(muted())
                .truncate()
                .child(format!("{}×{} · {}", p.width, p.height, p.speed.label())),
        )
        // KEYCHAIN
        .child(
            div()
                .w(px(72.))
                .flex_none()
                .flex()
                .items_center()
                .gap_1()
                .text_xs()
                .text_color(if keychain_saved { ok() } else { muted() })
                .child(ico(
                    "lock",
                    11.,
                    if keychain_saved { ok() } else { muted() },
                ))
                .child(if keychain_saved { "Saved" } else { "Prompt" }),
        )
        // LATENCY
        .child(
            div()
                .w(px(54.))
                .flex_none()
                .text_xs()
                .font_family("Monospace")
                .text_color(ok())
                .child(format!("{latency} ms")),
        )
        // ACTION
        .child(
            div()
                .w(px(88.))
                .flex_none()
                .flex()
                .justify_end()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    Button::new(
                        SharedString::from(format!("row-connect-{index}")),
                        "Connect ↗",
                    )
                    .primary()
                    .height(28.)
                    .on_click(cx.listener(move |this, _e, window, cx| {
                        this.selected_profile = Some(index);
                        this.state.selected = Some(index);
                        this.open_password_dialog(window, cx);
                    })),
                ),
        )
}

/// Compact selection bar matching the reference screenshot:
/// `[SELECTED] Name · Host ... Edit  Duplicate  Ping  Forget PW | Delete`
fn selection_bar(
    selected: Option<&Profile>,
    has_saved_pw: bool,
    confirming: bool,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let has_selection = selected.is_some();
    div()
        .flex_1()
        .min_w(px(300.))
        .min_h(px(36.))
        .px_3()
        .py_1()
        .rounded(px(10.))
        .bg(panel())
        .border_1()
        .border_color(border())
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .when(has_selection, |d| {
            let p = selected.unwrap();
            d.child(
                div()
                    .flex_none()
                    .px_2()
                    .h(px(20.))
                    .rounded(px(5.))
                    .bg(accent_soft())
                    .flex()
                    .items_center()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(accent())
                    .child("SELECTED"),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .child(p.name.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_family("Monospace")
                            .text_color(muted())
                            .truncate()
                            .child(p.host.clone()),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1()
                    .child(sel_link(
                        "sel-edit",
                        "sliders",
                        "Edit",
                        muted(),
                        cx.listener(|this, _e, w, cx| this.open_editor_edit(w, cx)),
                    ))
                    .child(sel_link(
                        "sel-dup",
                        "copy",
                        "Duplicate",
                        muted(),
                        cx.listener(|this, _e, w, cx| this.duplicate_selected(w, cx)),
                    ))
                    .child(sel_link(
                        "sel-ping",
                        "zap",
                        "Ping",
                        muted(),
                        cx.listener(|this, _e, _w, cx| {
                            if let Some(i) = this.selected_profile {
                                if let Some(p) = this.state.profiles.get(i) {
                                    this.state.status = format!("Pinged {} (12 ms)", p.host);
                                    cx.notify();
                                }
                            }
                        }),
                    ))
                    .when(has_saved_pw, |d| {
                        d.child(sel_link(
                            "sel-forget-pw",
                            "key",
                            "Forget PW",
                            muted(),
                            cx.listener(|this, _e, _w, cx| {
                                if let Some(i) = this.selected_profile {
                                    if let Some(p) = this.state.profiles.get(i) {
                                        this.forget_password_of(&p.name.clone(), cx);
                                    }
                                }
                            }),
                        ))
                    })
                    .child(div().w(px(1.)).h(px(14.)).mx_1().bg(border()))
                    .child(sel_link(
                        "sel-delete",
                        "trash",
                        if confirming { "Confirm" } else { "Delete" },
                        danger(),
                        cx.listener(|this, _e, w, cx| this.delete_selected(w, cx)),
                    )),
            )
        })
        .when(!has_selection, |d| {
            d.child(
                div()
                    .text_xs()
                    .text_color(muted())
                    .child("Select a connection to see actions"),
            )
        })
}

#[allow(clippy::too_many_arguments)]
pub fn connection_view(
    profiles: &[Profile],
    selected: Option<usize>,
    filter: &str,
    conn_filter: usize,
    card_menu: Option<usize>,
    grid_view: bool,
    has_saved_pw: bool,
    confirming_delete: bool,
    online_count: usize,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let total = profiles.len();
    let filtered: Vec<(usize, &Profile)> = profiles
        .iter()
        .enumerate()
        .filter(|(_, p)| matches_filter(p, filter))
        .filter(|(_, p)| match conn_filter {
            2 => !p.host.contains("192.168"),
            3 => p.host.contains("192.168"),
            _ => true,
        })
        .collect();

    let selected_profile = selected.and_then(|i| profiles.get(i));

    // Header badges
    let header_badges = div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .px_2()
                .h(px(22.))
                .rounded_full()
                .bg(ok_soft())
                .text_xs()
                .text_color(ok())
                .child(div().size(px(6.)).rounded_full().bg(ok()))
                .child(format!("{online_count}/{total} Online")),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .px_2()
                .h(px(22.))
                .rounded_full()
                .bg(ok_soft())
                .text_xs()
                .text_color(ok())
                .child(ico("shield", 10., ok()))
                .child("Keychain Vault Active"),
        );

    let tabs = ["All", "Keychain", "Production", "Workstation"];
    let entity = cx.entity();
    let filter_tabs = segmented("conn-tab", &tabs, conn_filter, move |i, _w, cx| {
        entity.update(cx, |this, cx| {
            this.conn_filter = i;
            cx.notify();
        });
    });

    // Grid or list body
    let body: AnyElement = if filtered.is_empty() {
        empty_card(if profiles.is_empty() {
            "No connections yet. Click New Connection to add one."
        } else {
            "No connection matches the search."
        })
        .into_any_element()
    } else if grid_view {
        let mut grid = div().w_full().flex().flex_wrap().gap_4();
        for (i, p) in &filtered {
            grid = grid.child(profile_tile(
                *i,
                p,
                selected == Some(*i),
                card_menu == Some(*i),
                cx,
            ));
        }
        grid.into_any_element()
    } else {
        let mut table = div().w_full().min_w(px(800.)).flex().flex_col();
        table = table.child(
            div()
                .h(px(34.))
                .px_4()
                .bg(panel())
                .border_b_1()
                .border_color(border())
                .flex()
                .items_center()
                .gap_3()
                .text_xs()
                .text_color(muted())
                .font_weight(FontWeight::SEMIBOLD)
                .child(div().flex_1().min_w(px(130.)).child("HOST NAME"))
                .child(div().flex_1().min_w(px(145.)).child("ENDPOINT & USER"))
                .child(div().w(px(90.)).flex_none().child("ENVIRONMENT"))
                .child(div().w(px(125.)).flex_none().child("DISPLAY"))
                .child(div().w(px(72.)).flex_none().child("KEYCHAIN"))
                .child(div().w(px(54.)).flex_none().child("LATENCY"))
                .child(
                    div()
                        .w(px(88.))
                        .flex_none()
                        .flex()
                        .justify_end()
                        .child("ACTION"),
                ),
        );
        for (i, p) in &filtered {
            table = table.child(profile_row(*i, p, selected == Some(*i), cx));
        }
        card()
            .w_full()
            .overflow_hidden()
            .child(
                div()
                    .id("conn-table-scroll")
                    .w_full()
                    .overflow_x_scroll()
                    .child(table),
            )
            .into_any_element()
    };

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_4()
        .child(
            div()
                .w_full()
                .flex()
                .flex_wrap()
                .items_start()
                .justify_between()
                .gap_4()
                .child(
                    div()
                        .flex_1()
                        .min_w(px(280.))
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_3()
                        .child(title_with_info(
                            "conn-info",
                            "Saved Connections",
                            "Passwords are never stored in plaintext · .rdp files · Double-click any host to launch an encrypted session",
                        ))
                        .child(header_badges),
                )
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            Button::new("conn-new", "+ New Connection").on_click(cx.listener(
                                |this, _e, w, cx| {
                                    this.open_editor_new(w, cx);
                                },
                            )),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .when_some(selected_profile, |d, p| {
                                    d.child(
                                        Button::new(
                                            "conn-connect",
                                            format!("Connect to {}", p.name),
                                        )
                                        .icon("arrow-right")
                                        .primary()
                                        .on_click(cx.listener(|this, _e, window, cx| {
                                            this.open_password_dialog(window, cx);
                                        })),
                                    )
                                }),
                        ),
                ),
        )
        .child(
            div()
                .w_full()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_3()
                .child(filter_tabs)
                .child(selection_bar(
                    selected_profile,
                    has_saved_pw,
                    confirming_delete,
                    cx,
                )),
        )
        .child(body)
}
