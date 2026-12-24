//! Connections screen: saved profiles as cards (grid) or rows (list), with a compact selection bar.

use gpui::{
    div, prelude::*, px, AnyElement, ClickEvent, ClipboardItem, Context, FontWeight, IntoElement,
    MouseButton, SharedString,
};

use std::collections::HashSet;

use crate::{
    app::{HostProbes, NexDeskApp},
    components::{
        badge, empty_card, ico, segmented_labels,
        table::{
            bulk_action, cell_actions, cell_text, data_table, picked, row_action, tint_pill,
            ActionKind, Column, Row, Table, Tables, MONO_FONT,
        },
        title_with_info, Button, Tone,
    },
    theme::*,
};
use nexdesk_core::{books::AddressBooks, logs, profiles::Profile};

/// Live data shown on the cards and rows (everything comes from real state, nothing is made up).
pub struct ConnExtras<'a> {
    pub books: &'a AddressBooks,
    /// Names of connections that have a password in the unlocked vault.
    pub saved: &'a HashSet<String>,
    pub vault_unlocked: bool,
    /// Passwords are saved in the desktop keyring instead of the vault.
    pub pw_keyring: bool,
    pub probes: &'a HostProbes,
    pub log: &'a [logs::Entry],
    pub tables: &'a Tables,
    /// Card under the pointer (its Connect button shows).
    pub card_hover: Option<usize>,
    /// Pointer position of a right click that opened the card menu.
    pub card_menu_at: Option<gpui::Point<gpui::Pixels>>,
}

impl ConnExtras<'_> {
    /// First address book that holds the connection.
    fn group_of(&self, name: &str) -> Option<&str> {
        self.books
            .books
            .iter()
            .find(|b| b.members.iter().any(|m| m == name))
            .map(|b| b.name.as_str())
    }

    /// Text for the corner of a card: when the computer was last used from here.
    fn last_used(&self, p: &Profile) -> String {
        let st = logs::device_stats(self.log, p.host.trim());
        if st.last_ts_ms == 0 {
            return "No sessions yet".into();
        }
        let ago = relative_age(st.last_ts_ms);
        if st.last_event == "Failed" {
            format!("Failed {ago}")
        } else {
            format!("Used {ago}")
        }
    }
}

/// "5m ago", "3h ago", "2d ago" for a timestamp in milliseconds since the Unix epoch.
pub fn relative_age(ts_ms: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(ts_ms);
    let secs = now.saturating_sub(ts_ms) / 1000;
    match secs {
        0..=59 => "just now".into(),
        60..=3599 => format!("{}m ago", secs / 60),
        3600..=86_399 => format!("{}h ago", secs / 3600),
        _ => format!("{}d ago", secs / 86_400),
    }
}

/// Online pill and latency badge text/tones for the last probe of `host`.
fn reach_view(
    probes: &HostProbes,
    host: &str,
) -> (&'static str, gpui::Rgba, gpui::Rgba, String, Tone) {
    match probes.latency_of(host) {
        Some(Some(ms)) => ("Online", ok(), ok_soft(), format!("{ms} ms"), Tone::Ok),
        Some(None) => (
            "Offline",
            danger(),
            danger_soft(),
            "no reply".into(),
            Tone::Danger,
        ),
        None => ("Checking", muted(), panel_2(), "...".into(), Tone::Neutral),
    }
}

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

/// Colour for an address-book (group) chip, stable per name.
fn group_tint(name: &str) -> gpui::Rgba {
    const PALETTE: [u32; 6] = [0x818cf8, 0xc084fc, 0x2dd4bf, 0xfbbf24, 0xf472b6, 0x38bdf8];
    let h = name
        .bytes()
        .fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(b.into()));
    gpui::rgb(PALETTE[(h as usize) % PALETTE.len()])
}

/// Small outlined chip used along the card's bottom row (resolution, speed).
fn card_chip(label: impl Into<SharedString>, mono: bool) -> AnyElement {
    div()
        .flex_none()
        .h(px(26.))
        .px(px(9.))
        .flex()
        .items_center()
        .rounded(px(6.))
        .bg(panel_2())
        .border_1()
        .border_color(border())
        .text_size(px(12.))
        .text_color(text())
        .when(mono, |d| d.font_family(MONO_FONT))
        .child(label.into())
        .into_any_element()
}

/// Square icon button in the card's top row (star, lock, ⋮).
fn card_icon_btn(
    id: SharedString,
    icon: &'static str,
    color: gpui::Rgba,
    bg: gpui::Rgba,
    outline: gpui::Rgba,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex_none()
        .size(px(30.))
        .rounded(px(8.))
        .bg(bg)
        .border_1()
        .border_color(outline)
        .flex()
        .items_center()
        .justify_center()
        .child(ico(icon, 15., color))
}

/// Connection card in grid view.
fn profile_tile(
    index: usize,
    p: &Profile,
    selected: bool,
    menu_open: bool,
    x: &ConnExtras,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let group_tag = x.group_of(&p.name).map(str::to_string);
    let last_used = x.last_used(p);
    let (reach_label, reach_fg, _, latency_text, _) = reach_view(x.probes, &p.host);
    let keychain_saved = x.saved.contains(&p.name);
    let host_copy = p.host.clone();
    let name_copy = p.name.clone();
    let host_ping = p.host.clone();
    let host_wol = p.host.clone();
    let star = gpui::rgb(0xfbbf24);
    let rdp_chip = div()
        .flex_none()
        .h(px(26.))
        .px(px(9.))
        .flex()
        .items_center()
        .gap(px(6.))
        .rounded(px(7.))
        .bg(if selected { accent_soft() } else { panel_2() })
        .border_1()
        .border_color(if selected { accent() } else { border() })
        .child(ico("monitor", 13., accent()))
        .child(
            div()
                .text_size(px(12.))
                .font_family(MONO_FONT)
                .text_color(accent())
                .child("RDP"),
        );
    let status_chip = div()
        .flex_none()
        .h(px(24.))
        .px(px(8.))
        .flex()
        .items_center()
        .gap(px(6.))
        .rounded_full()
        .bg(reach_fg.opacity(0.12))
        .border_1()
        .border_color(reach_fg.opacity(0.35))
        .child(div().size(px(6.)).rounded_full().bg(reach_fg))
        .child(
            div()
                .text_size(px(12.))
                .text_color(reach_fg)
                .child(reach_label),
        );
    let latency_chip = div()
        .flex_none()
        .h(px(26.))
        .px(px(9.))
        .flex()
        .items_center()
        .rounded(px(6.))
        .bg(reach_fg.opacity(0.10))
        .border_1()
        .border_color(reach_fg.opacity(0.30))
        .text_size(px(12.))
        .font_family(MONO_FONT)
        .text_color(reach_fg)
        .child(latency_text);

    div()
        .id(SharedString::from(format!("profile-{index}")))
        .relative()
        .flex_1()
        .min_w(px(300.))
        .max_w(px(420.))
        .p(px(20.))
        .rounded(px(16.))
        .border_1()
        .border_color(if selected { accent() } else { border() })
        .bg(if selected {
            gpui::rgb(0x1a2234)
        } else {
            surface()
        })
        .when(selected, |d| {
            d.shadow(vec![gpui::BoxShadow {
                color: gpui::Hsla::from(accent()).opacity(0.35),
                offset: gpui::point(px(0.), px(8.)),
                blur_radius: px(28.),
                spread_radius: px(0.),
                inset: false,
            }])
        })
        .when(!selected, |d| d.hover(|s| s.border_color(border_strong())))
        .cursor_pointer()
        .font_family(crate::components::table::UI_FONT)
        .flex()
        .flex_col()
        .gap(px(14.))
        .on_click(select_handler(index, cx))
        .on_hover(cx.listener(move |this, h: &bool, _w, cx| {
            let next = if *h {
                Some(index)
            } else if this.card_hover == Some(index) {
                None
            } else {
                this.card_hover
            };
            if next != this.card_hover {
                this.card_hover = next;
                cx.notify();
            }
        }))
        // Right click: select the card and open its actions at the pointer.
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, e: &gpui::MouseDownEvent, _w, cx| {
                cx.stop_propagation();
                this.selected_profile = Some(index);
                this.state.selected = Some(index);
                this.card_menu = Some(index);
                this.card_menu_at = Some(e.position);
                cx.notify();
            }),
        )
        // Top row: protocol, group, status; star, password lock, ⋮
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(rdp_chip)
                .when_some(group_tag, |d, tag| {
                    let tint = group_tint(&tag);
                    d.child(tint_pill(tag, tint))
                })
                .child(status_chip)
                .child(div().flex_1())
                .child(
                    card_icon_btn(
                        SharedString::from(format!("profile-star-{index}")),
                        if p.favorite { "star-fill" } else { "star" },
                        if p.favorite { star } else { dim() },
                        gpui::transparent_black().into(),
                        gpui::transparent_black().into(),
                    )
                    .hover(|s| s.bg(hover()))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _e, _w, cx| {
                        cx.stop_propagation();
                        this.toggle_favorite(index, cx);
                    }))
                    .tooltip({
                        let fav = p.favorite;
                        move |_w, cx| {
                            crate::components::dot_tooltip(
                                if fav {
                                    "Remove star"
                                } else {
                                    "Star this connection"
                                },
                                star,
                                cx,
                            )
                        }
                    }),
                )
                .child(
                    card_icon_btn(
                        SharedString::from(format!("profile-lock-{index}")),
                        if keychain_saved { "lock" } else { "lock-open" },
                        if keychain_saved { ok() } else { dim() },
                        if keychain_saved {
                            ok().opacity(0.12)
                        } else {
                            panel_2()
                        },
                        if keychain_saved {
                            ok().opacity(0.4)
                        } else {
                            border()
                        },
                    )
                    .tooltip(move |_w, cx| {
                        crate::components::dot_tooltip(
                            if keychain_saved {
                                "Password saved in the vault"
                            } else {
                                "Password asked when connecting"
                            },
                            if keychain_saved { ok() } else { muted() },
                            cx,
                        )
                    }),
                )
                .child(
                    card_icon_btn(
                        SharedString::from(format!("profile-more-{index}")),
                        "more-vertical",
                        muted(),
                        if menu_open {
                            panel_2()
                        } else {
                            gpui::transparent_black().into()
                        },
                        if menu_open {
                            border_strong()
                        } else {
                            gpui::transparent_black().into()
                        },
                    )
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
                        this.card_menu_at = None;
                        cx.notify();
                    })),
                ),
        )
        // Middle: name and last use, then address · user with copy
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            div()
                                .min_w_0()
                                .text_size(px(18.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(text())
                                .truncate()
                                .child(p.name.clone()),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_size(px(12.))
                                .font_family(MONO_FONT)
                                .text_color(dim())
                                .child(last_used),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .min_w_0()
                                .text_size(px(13.))
                                .font_family(MONO_FONT)
                                .text_color(muted())
                                .truncate()
                                .child(format!("{} · {}", p.host, p.user)),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("profile-copy-{index}")))
                                .flex_none()
                                .size(px(24.))
                                .rounded(px(6.))
                                .bg(panel_2())
                                .border_1()
                                .border_color(border())
                                .flex()
                                .items_center()
                                .justify_center()
                                .hover(|s| s.bg(hover()))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(cx.listener(move |this, _e, _w, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        host_copy.clone(),
                                    ));
                                    this.state.status = format!("Copied {host_copy}");
                                    cx.notify();
                                }))
                                .child(ico("copy", 12., dim())),
                        ),
                ),
        )
        .child(div().h(px(1.)).bg(border()))
        // Bottom: display, speed, latency; Connect on the selected card
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(card_chip(format!("{}×{}", p.width, p.height), false))
                .child(card_chip(p.speed.label(), false))
                .child(latency_chip)
                .child(div().flex_1())
                .when(x.card_hover == Some(index), |d| {
                    d.child(
                        div()
                            .id(SharedString::from(format!("profile-connect-{index}")))
                            .flex_none()
                            .h(px(26.))
                            .px(px(10.))
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .rounded(px(6.))
                            .bg(accent())
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(on_accent())
                            .cursor_pointer()
                            .hover(|s| s.bg(accent_hover()))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |this, _e, window, cx| {
                                this.selected_profile = Some(index);
                                this.state.selected = Some(index);
                                this.open_password_dialog(window, cx);
                            }))
                            .child("Connect")
                            .child(ico("arrow-up-right", 12., on_accent())),
                    )
                }),
        )
        // Card actions menu: under the ⋮ button, or at the pointer after a right click.
        .when(menu_open, |d| {
            let menu = card_menu(
                index,
                name_copy.clone(),
                host_ping.clone(),
                host_wol.clone(),
                cx,
            );
            // Deferred so the menu paints above the neighbouring cards instead of under them.
            match x.card_menu_at {
                Some(pos) => d.child(
                    gpui::deferred(gpui::anchored().position(pos).snap_to_window().child(menu))
                        .with_priority(10),
                ),
                None => d.child(
                    gpui::deferred(div().absolute().top(px(56.)).right(px(16.)).child(menu))
                        .with_priority(10),
                ),
            }
        })
}

/// The card's actions (⋮ button or right click).
fn card_menu(
    index: usize,
    name_copy: String,
    host_ping: String,
    host_wol: String,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let name_forget = name_copy.clone();
    let host_check = host_ping.clone();
    div()
        .id(SharedString::from(format!("card-menu-{index}")))
        .w(px(180.))
        .p_1()
        .rounded(px(10.))
        .bg(popover())
        .border_1()
        .border_color(border_strong())
        .shadow_lg()
        .occlude()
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
                this.ping_host(&host_ping, cx);
            }),
        ))
        .child({
            let (n, h) = (name_copy.clone(), host_check.clone());
            card_menu_row(
                format!("cm-sec-{index}"),
                "shield",
                "Check Security",
                accent_hover(),
                "",
                cx.listener(move |this, _e, _w, cx| {
                    this.card_menu = None;
                    this.check_security(n.clone(), h.clone(), cx);
                }),
            )
        })
        .child(card_menu_row(
            format!("cm-wol-{index}"),
            "power",
            "Wake-on-LAN",
            warn(),
            "",
            cx.listener(move |this, _e, _w, cx| {
                this.card_menu = None;
                this.wake_host(&host_wol, cx);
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
                this.ask_forget_passwords(vec![name_forget.clone()], cx);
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
        ))
        .on_mouse_down_out(cx.listener(|this, _e, _w, cx| {
            if this.card_menu.is_some() {
                this.card_menu = None;
                this.card_menu_at = None;
                cx.notify();
            }
        }))
}

const TABLE: &str = "connections";

static COLS: [Column; 7] = [
    Column::flex("name", "HOST NAME", 170.).grow(1.5),
    Column::flex("endpoint", "ENDPOINT & USER", 180.).grow(1.5),
    Column::flex("group", "ENVIRONMENT", 100.),
    Column::flex("display", "DISPLAY", 120.),
    Column::fixed("keychain", "KEYCHAIN", 84.),
    Column::fixed("latency", "LATENCY", 76.),
    Column::fixed("actions", "ACTIONS", 168.).unsorted().end(),
];

/// Ascending comparison of two profiles by table column `col`, ties by name.
fn cmp_profiles(a: &Profile, b: &Profile, col: &str, x: &ConnExtras) -> std::cmp::Ordering {
    let lc = |s: &str| s.to_lowercase();
    let primary = match col {
        "endpoint" => lc(&a.host).cmp(&lc(&b.host)),
        "group" => {
            let g = |p: &Profile| x.group_of(&p.name).map(lc);
            // Ungrouped connections go last.
            match (g(a), g(b)) {
                (Some(a), Some(b)) => a.cmp(&b),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => std::cmp::Ordering::Equal,
            }
        }
        "display" => (b.width as u32 * b.height as u32).cmp(&(a.width as u32 * a.height as u32)),
        "keychain" => x.saved.contains(&b.name).cmp(&x.saved.contains(&a.name)),
        "latency" => {
            let ms = |p: &Profile| x.probes.latency_of(&p.host).flatten().unwrap_or(u32::MAX);
            ms(a).cmp(&ms(b))
        }
        _ => std::cmp::Ordering::Equal,
    };
    primary.then_with(|| lc(&a.name).cmp(&lc(&b.name)))
}

/// Keys of the listed connections matching `f`, for the "Select only" menu.
fn conn_keys(list: &[(usize, &Profile)], f: impl Fn(&Profile) -> bool) -> Vec<SharedString> {
    list.iter()
        .filter(|(_, p)| f(p))
        .map(|(_, p)| SharedString::from(p.name.clone()))
        .collect()
}

/// Connection row in list view.
fn profile_row(
    index: usize,
    p: &Profile,
    selected: bool,
    x: &ConnExtras,
    cx: &mut Context<NexDeskApp>,
) -> Row {
    let group_tag = x.group_of(&p.name).map(str::to_string);
    let (_, latency_fg, _, latency_text, _) = reach_view(x.probes, &p.host);
    let host_copy = p.host.clone();
    let host_ping = p.host.clone();
    let keychain_saved = x.saved.contains(&p.name);

    let name = div()
        .min_w_0()
        .flex()
        .items_center()
        .gap_2()
        .child(badge("RDP", Tone::Accent))
        .child(
            div()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(text())
                .truncate()
                .child(p.name.clone()),
        )
        .into_any_element();
    let endpoint = div()
        .min_w_0()
        .flex()
        .items_center()
        .gap_1()
        .child(
            div()
                .min_w_0()
                .text_size(px(12.))
                .text_color(muted())
                .font_family(MONO_FONT)
                .truncate()
                .child(format!("{} · {}", p.host, p.user)),
        )
        .child(
            div()
                .id(SharedString::from(format!("row-copy-{index}")))
                .flex_none()
                .p_1()
                .rounded(px(4.))
                .hover(|s| s.bg(hover()))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _e, _w, cx| {
                    cx.stop_propagation();
                    cx.write_to_clipboard(ClipboardItem::new_string(host_copy.clone()));
                    this.state.status = format!("Copied {host_copy}");
                    cx.notify();
                }))
                .child(ico("copy", 11., dim())),
        )
        .into_any_element();
    let group = match group_tag {
        Some(g) => tint_pill(g, accent()),
        None => cell_text("—", dim(), false),
    };
    let keychain = div()
        .flex()
        .items_center()
        .gap_1()
        .text_size(px(12.))
        .text_color(if keychain_saved { ok() } else { muted() })
        .child(ico(
            "lock",
            12.,
            if keychain_saved { ok() } else { muted() },
        ))
        .child(if keychain_saved { "Saved" } else { "Prompt" })
        .into_any_element();

    let actions = cell_actions(vec![
        row_action(
            format!("row-connect-{index}"),
            "monitor",
            Some("Connect"),
            ActionKind::Primary,
            false,
            cx.listener(move |this, _e, window, cx| {
                this.selected_profile = Some(index);
                this.state.selected = Some(index);
                this.open_password_dialog(window, cx);
            }),
        )
        .into_any_element(),
        row_action(
            format!("row-ping-{index}"),
            "wifi",
            Some("Ping"),
            ActionKind::Quiet,
            false,
            cx.listener(move |this, _e, _w, cx| this.ping_host(&host_ping, cx)),
        )
        .into_any_element(),
    ]);

    let on_select = select_handler(index, cx);
    Row::new(
        SharedString::from(p.name.clone()),
        vec![
            name,
            endpoint,
            group,
            cell_text(
                format!("{}×{} · {}", p.width, p.height, p.speed.label()),
                muted(),
                false,
            ),
            keychain,
            cell_text(latency_text, latency_fg, true),
            actions,
        ],
    )
    .active(selected)
    .on_click(move |e, w, cx| on_select(e, w, cx))
}

/// Bulk actions for the ticked connections: ping, forget passwords, delete (two clicks).
fn bulk_actions(
    names: Vec<String>,
    hosts: Vec<String>,
    x: &ConnExtras,
    cx: &mut Context<NexDeskApp>,
) -> Vec<crate::components::table::BulkAction> {
    let with_pw: Vec<String> = names
        .iter()
        .filter(|n| x.saved.contains(*n))
        .cloned()
        .collect();
    let mut out = vec![bulk_action(
        "conn-bulk-ping",
        "Ping Selected",
        "wifi",
        false,
        cx.listener(move |this, _e, _w, cx| {
            for h in &hosts {
                this.probes.ping(h);
            }
            this.state.status = format!("Pinging {} connection(s)...", hosts.len());
            cx.notify();
        }),
    )];
    if !with_pw.is_empty() {
        out.push(bulk_action(
            "conn-bulk-forget",
            format!("Forget {} password(s)", with_pw.len()),
            "key",
            false,
            cx.listener(move |this, _e, _w, cx| this.ask_forget_passwords(with_pw.clone(), cx)),
        ));
    }
    out.push(bulk_action(
        "conn-bulk-delete",
        "Delete Selected",
        "trash",
        true,
        cx.listener(move |this, _e, _w, cx| this.ask_delete_profiles(names.clone(), cx)),
    ));
    out
}

/// Compact selection bar matching the reference screenshot:
/// `[SELECTED] Name · Host ... Edit  Duplicate  Ping  Forget PW | Delete`
fn selection_bar(
    selected: Option<&Profile>,
    has_saved_pw: bool,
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
                                if let Some(host) =
                                    this.state.profiles.get(i).map(|p| p.host.clone())
                                {
                                    this.ping_host(&host, cx);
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
                                        let name = p.name.clone();
                                        this.ask_forget_passwords(vec![name], cx);
                                    }
                                }
                            }),
                        ))
                    })
                    .child(div().w(px(1.)).h(px(14.)).mx_1().bg(border()))
                    .child(sel_link(
                        "sel-delete",
                        "trash",
                        "Delete",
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
    online_count: usize,
    x: &ConnExtras,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let total = profiles.len();
    let filtered: Vec<(usize, &Profile)> = profiles
        .iter()
        .enumerate()
        .filter(|(_, p)| matches_filter(p, filter))
        .filter(|(_, p)| match conn_filter {
            0 => true,
            1 => x.saved.contains(&p.name),
            n => x
                .books
                .books
                .get(n - 2)
                .map_or(true, |b| b.members.iter().any(|m| m == &p.name)),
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
                .child(ico(
                    "shield",
                    10.,
                    if x.vault_unlocked { ok() } else { muted() },
                ))
                .child(match (x.pw_keyring, x.vault_unlocked) {
                    (true, true) => "Desktop Keyring Active",
                    (true, false) => "Desktop Keyring Unavailable",
                    (false, true) => "Keychain Vault Active",
                    (false, false) => "Keychain Vault Locked",
                }),
        );

    let mut tabs: Vec<SharedString> = vec!["All".into(), "Keychain".into()];
    tabs.extend(
        x.books
            .books
            .iter()
            .map(|b| SharedString::from(b.name.clone())),
    );
    let conn_filter = conn_filter.min(tabs.len() - 1);
    let entity = cx.entity();
    let filter_tabs = segmented_labels("conn-tab", tabs, conn_filter, move |i, _w, cx| {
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
        // The header's sort menu orders the cards the same way as the table.
        let mut ordered = filtered.clone();
        if let Some(s) = x.tables.sort(TABLE, None) {
            ordered.sort_by(|(_, a), (_, b)| s.apply(cmp_profiles(a, b, s.col, x)));
        }
        for (i, p) in &ordered {
            grid = grid.child(profile_tile(
                *i,
                p,
                selected == Some(*i),
                card_menu == Some(*i),
                x,
                cx,
            ));
        }
        grid.into_any_element()
    } else {
        let sort = x.tables.sort(TABLE, None);
        let mut ordered = filtered.clone();
        if let Some(s) = sort {
            ordered.sort_by(|(_, a), (_, b)| s.apply(cmp_profiles(a, b, s.col, x)));
        }
        let keys: Vec<SharedString> = ordered
            .iter()
            .map(|(_, p)| SharedString::from(p.name.clone()))
            .collect();
        let picked_keys = picked(x.tables, TABLE, &keys);
        let (names, hosts): (Vec<String>, Vec<String>) = ordered
            .iter()
            .filter(|(_, p)| picked_keys.iter().any(|k| k.as_ref() == p.name))
            .map(|(_, p)| (p.name.clone(), p.host.clone()))
            .unzip();
        let bulk = bulk_actions(names, hosts, x, cx);
        let rows: Vec<Row> = ordered
            .iter()
            .map(|(i, p)| profile_row(*i, p, selected == Some(*i), x, cx))
            .collect();
        data_table(
            Table::new(TABLE, &COLS)
                .rows(rows)
                .sort(sort)
                .selectable(bulk)
                .quick_select(
                    "Password saved",
                    conn_keys(&ordered, |p| x.saved.contains(&p.name)),
                )
                .quick_select(
                    "No saved password",
                    conn_keys(&ordered, |p| !x.saved.contains(&p.name)),
                )
                .quick_select(
                    "Online",
                    conn_keys(&ordered, |p| {
                        matches!(x.probes.latency_of(&p.host), Some(Some(_)))
                    }),
                )
                .quick_select(
                    "Offline",
                    conn_keys(&ordered, |p| {
                        matches!(x.probes.latency_of(&p.host), Some(None))
                    }),
                )
                .row_height(56.),
            x.tables,
            cx,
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
                    cx,
                )),
        )
        .child(body)
}

/// "Pick up where you left off": the connections that were open when NexDesk was cut off by a
/// reboot, logout or crash. Nothing is drawn when there are none.
pub fn resume_banner(names: &[String], cx: &mut Context<NexDeskApp>) -> AnyElement {
    if names.is_empty() {
        return div().into_any_element();
    }
    let list = match names.len() {
        1 => format!("\"{}\" was", names[0]),
        n if n <= 3 => format!("{} were", names.join(", ")),
        n => format!("{}, and {} more were", names[..2].join(", "), n - 2),
    };
    div()
        .flex()
        .items_center()
        .gap_3()
        .px_4()
        .py_3()
        .rounded(px(12.))
        .bg(accent_soft())
        .border_1()
        .border_color(border())
        .child(div().flex_none().child(ico("refresh-cw", 14., accent())))
        // the text wraps; the buttons keep their size and stay inside the window
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .text_sm()
                .text_color(text())
                .child(format!(
                    "Pick up where you left off? {list} open when NexDesk closed unexpectedly."
                )),
        )
        .child(
            div()
                .flex_none()
                .flex()
                .gap_2()
                .child(Button::new("resume-no", "Not now").on_click(cx.listener(
                    |this, _e, _w, cx| {
                        this.resume_offer.clear();
                        cx.notify();
                    },
                )))
                .child(
                    Button::new("resume-yes", "Reopen")
                        .primary()
                        .on_click(cx.listener(|this, _e, w, cx| this.resume_sessions(w, cx))),
                ),
        )
        .into_any_element()
}
