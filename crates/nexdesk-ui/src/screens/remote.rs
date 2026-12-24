//! Remote Control screen: address input, agent status, relay config, chat, and sharing options.

use gpui::{
    div, px, App, ClickEvent, Context, CursorStyle, Entity, FontWeight, IntoElement, MouseButton,
    SharedString, Window,
};

use crate::{
    app::{HostProbes, NexDeskApp, TextInput},
    components::{badge, ico, icon_tile, modal_card, modal_overlay, Button, Tone, Variant},
    theme::*,
};
use gpui::prelude::*;
use nexdesk_core::profiles::Profile;

/// Styled text input field wrapper with focus handling.
pub fn field(input: Entity<TextInput>, cx: &mut Context<NexDeskApp>) -> impl IntoElement {
    let handle = input.read(cx).focus_handle.clone();
    div()
        .flex_1()
        .h(px(42.))
        .px_3()
        .rounded(px(10.))
        .bg(panel_2())
        .border_1()
        .border_color(border())
        .flex()
        .items_center()
        .cursor(CursorStyle::IBeam)
        .on_mouse_down(MouseButton::Left, move |_e, window, cx| {
            window.focus(&handle, cx)
        })
        .child(div().w_full().child(input))
}

/// Quick-connect chip for one saved connection: live latency, click to connect.
fn quick_chip(
    index: usize,
    name: &str,
    host: &str,
    latency: Option<Option<u32>>,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let (status, color) = match latency {
        Some(Some(ms)) => (format!("{ms} ms"), ok()),
        Some(None) => ("offline".to_string(), danger()),
        None => ("checking".to_string(), muted()),
    };
    div()
        .id(SharedString::from(format!("quick-{index}")))
        .flex_1()
        .min_w(px(180.))
        .p_3()
        .rounded(px(10.))
        .bg(panel())
        .border_1()
        .border_color(border())
        .flex()
        .items_center()
        .justify_between()
        .cursor_pointer()
        .hover(|s| s.bg(hover()))
        .on_click(cx.listener(move |this, _e, window, cx| {
            this.selected_profile = Some(index);
            this.state.selected = Some(index);
            this.open_password_dialog(window, cx);
        }))
        .child(
            div()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .truncate()
                        .child(name.to_string()),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_xs()
                        .font_family("Monospace")
                        .child(div().text_color(muted()).truncate().child(host.to_string()))
                        .child(div().text_color(dim()).child("·"))
                        .child(div().text_color(color).child(status)),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .text_sm()
                .text_color(accent())
                .child("Connect")
                .child(ico("arrow-right", 12., accent())),
        )
}

/// Connection types of "Establish Session": (label, hint under the address).
pub const MODES: [(&str, &str); 3] = [
    (
        "NexDesk Direct (P2P · ID or address)",
        "e.g. 842 910 334 (through the relay) or 172.31.203.37 (direct)",
    ),
    (
        "RDP · Windows Remote Desktop",
        "e.g. 172.31.203.37 or pc.corp.local:3390",
    ),
    (
        "RDP · Low bandwidth (16-bit, 30 FPS)",
        "For VPN, mobile or slow links: fewer colours and frames",
    ),
];

/// The connection-type dropdown and its menu.
fn mode_select(mode: usize, open: bool, cx: &mut Context<NexDeskApp>) -> impl IntoElement {
    let mode = mode.min(MODES.len() - 1);
    let mut d = div().flex_1().min_w(px(200.)).relative().child(
        div()
            .id("remote-mode")
            .h(px(36.))
            .px_3()
            .rounded(px(8.))
            .bg(panel_2())
            .border_1()
            .border_color(if open { accent() } else { border() })
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .text_sm()
            .text_color(text())
            .cursor_pointer()
            .hover(|s| s.border_color(accent()))
            .on_click(cx.listener(|this, _e, _w, cx| {
                this.remote_mode_open = !this.remote_mode_open;
                cx.notify();
            }))
            .child(div().truncate().child(MODES[mode].0))
            .child(ico(
                if open { "chevron-up" } else { "chevron-down" },
                14.,
                muted(),
            )),
    );
    if open {
        let mut menu = div()
            .id("remote-mode-menu")
            .absolute()
            .top(px(40.))
            .left_0()
            .right_0()
            .p_1()
            .rounded(px(8.))
            .bg(popover())
            .border_1()
            .border_color(border())
            .shadow_lg()
            .flex()
            .flex_col()
            .on_mouse_down_out(cx.listener(|this, _e, _w, cx| {
                this.remote_mode_open = false;
                cx.notify();
            }));
        for (i, (label, _)) in MODES.iter().enumerate() {
            let on = i == mode;
            menu = menu.child(
                div()
                    .id(SharedString::from(format!("remote-mode-{i}")))
                    .h(px(32.))
                    .px_3()
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_sm()
                    .text_color(if on { accent_hover() } else { text() })
                    .when(on, |d| d.bg(row_hover()))
                    .cursor_pointer()
                    .hover(|s| s.bg(row_hover()))
                    .on_click(cx.listener(move |this, _e, _w, cx| {
                        this.remote_mode = i;
                        this.remote_mode_open = false;
                        cx.notify();
                    }))
                    .child(*label)
                    .when(on, |d| d.child(ico("check", 14., accent_hover()))),
            );
        }
        d = d.child(gpui::deferred(menu).with_priority(5));
    }
    d
}

#[allow(clippy::too_many_arguments)]
pub fn remote_view(
    addr: Entity<TextInput>,
    msg: &str,
    probing: bool,
    sharing: bool,
    fingerprint: Option<String>,
    _relay_input: Entity<TextInput>,
    agent_id: Option<String>,
    _relay_status: String,
    _view_only: bool,
    _clipboard: bool,
    _open_windows: usize,
    _advanced: bool,
    _chat: Vec<(bool, String)>,
    _chat_input: Entity<TextInput>,
    profiles: &[Profile],
    probes: &HostProbes,
    mode: usize,
    mode_open: bool,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let mode = mode.min(MODES.len() - 1);
    // ---- Left card: Connect to remote machine
    let left = div()
        .flex_1()
        .min_w(px(320.))
        .p_5()
        .rounded(px(14.))
        .bg(panel())
        .border_1()
        .border_color(border())
        .flex()
        .flex_col()
        .gap_4()
        // Card heading
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(icon_tile("zap", accent()))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_base()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("Control Remote Machine"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted())
                                .child("Enter a 9-digit Peer ID or remote IPv4 address"),
                        ),
                )
                .child(div().flex_1())
                .child(
                    div()
                        .id("remote-fill")
                        .text_xs()
                        .text_color(accent())
                        .cursor_pointer()
                        .hover(|s| s.text_color(accent_hover()))
                        .on_click(cx.listener(|this, _e, _w, cx| this.fill_remote_from_saved(cx)))
                        .child("Fill from saved"),
                ),
        )
        // Address input
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(field(addr.clone(), cx))
                .child(div().text_xs().text_color(dim()).child(MODES[mode].1)),
        )
        // Protocol selector row + connect button
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(mode_select(mode, mode_open, cx))
                .child(
                    Button::new(
                        "remote-connect",
                        if probing {
                            "Connecting…"
                        } else {
                            "Establish Session →"
                        },
                    )
                    .primary()
                    .enabled(!probing)
                    .on_click(cx.listener(|this, _e, w, cx| {
                        this.establish_session(w, cx);
                    })),
                ),
        )
        .when(!msg.is_empty(), |d| {
            d.child(
                div()
                    .text_xs()
                    .text_color(if msg.starts_with("Error") || msg.starts_with("Failed") {
                        danger()
                    } else {
                        muted()
                    })
                    .child(msg.to_string()),
            )
        });

    // ---- Right card: This workstation (share)
    let peer_id_display = agent_id.as_deref().unwrap_or("— — —").to_string();

    let right =
        div()
            .flex_1()
            .min_w(px(280.))
            .p_5()
            .rounded(px(14.))
            .bg(panel())
            .border_1()
            .border_color(border())
            .flex()
            .flex_col()
            .gap_4()
            // Card heading
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(icon_tile("monitor", muted()))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .text_base()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child("This Workstation"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(muted())
                                            .child("Unattended & one-time support ID"),
                                    ),
                            ),
                    )
                    .child(badge(if sharing { "Sharing" } else { "Ready" }, Tone::Ok)),
            )
            // Peer ID
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted())
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("NEXDESK PEER ID"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_2xl()
                                    .font_weight(FontWeight::BOLD)
                                    .font_family("Monospace")
                                    .child(peer_id_display),
                            )
                            .child(Button::new("copy-id", "Copy").icon("copy").on_click(
                                cx.listener(|this, _e, _w, cx| {
                                    this.copy_id(cx);
                                }),
                            )),
                    ),
            )
            // This computer's fingerprint: what the other person compares before they are let in
            // (there is no PIN; every viewer is approved in the consent question)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_sm().text_color(muted()).child(
                        match fingerprint.as_deref() {
                            Some(fp) => format!(
                                    "Fingerprint: {}…",
                                    fp.trim_start_matches("SHA256:")
                                        .chars()
                                        .take(17)
                                        .collect::<String>()
                                ),
                            None => "Start sharing to get an ID".to_string(),
                        },
                    ))
                    .child(
                        div()
                            .id("new-id")
                            .flex()
                            .items_center()
                            .gap_1()
                            .text_xs()
                            .text_color(accent())
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _e, _w, cx| {
                                this.new_id(cx);
                            }))
                            .child(ico("refresh-cw", 11., accent()))
                            .child("New ID"),
                    ),
            )
            // Start/stop sharing
            .child(
                Button::new(
                    "remote-share",
                    if sharing {
                        "Stop Sharing"
                    } else {
                        "Start Sharing"
                    },
                )
                .variant(if sharing {
                    Variant::Danger
                } else {
                    Variant::Primary
                })
                .on_click(cx.listener(|this, _e, _w, cx| {
                    this.toggle_agent(cx);
                })),
            )
            // one button for someone who just wants help: starts sharing and shows what to read out
            .child(
                Button::new("remote-help", "Help me: show my code")
                    .variant(Variant::Warn)
                    .on_click(cx.listener(|this, _e, _w, cx| {
                        this.help_me(cx);
                    })),
            );

    // ---- Quick connect endpoints
    let quick_connects = div()
        .p_4()
        .rounded(px(14.))
        .bg(panel())
        .border_1()
        .border_color(border())
        .flex()
        .flex_col()
        .gap_3()
        .child(
            div()
                .text_xs()
                .text_color(muted())
                .font_weight(FontWeight::SEMIBOLD)
                .child("QUICK-CONNECT SAVED ENDPOINTS"),
        )
        .child({
            let mut chips = div().flex().flex_wrap().gap_3();
            for (i, p) in profiles.iter().enumerate().take(9) {
                chips = chips.child(quick_chip(
                    i,
                    &p.name,
                    &p.host,
                    probes.latency_of(&p.host),
                    cx,
                ));
            }
            if profiles.is_empty() {
                chips = chips.child(
                    div()
                        .text_xs()
                        .text_color(muted())
                        .child("No saved connections yet. Add one on the Connections page."),
                );
            }
            chips
        });

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_4()
        .child(div().flex().flex_wrap().gap_4().child(left).child(right))
        .child(quick_connects)
}

/// Badge at the right of the page title (same line as "Instant Remote Control").
pub fn tunnel_badge() -> gpui::AnyElement {
    div()
        .flex()
        .items_center()
        .gap_2()
        .px_3()
        .h(px(28.))
        .rounded_full()
        .bg(ok_soft())
        .text_xs()
        .text_color(ok())
        .child(ico("shield", 12., ok()))
        .child("Direct TLS 1.3 Tunnel")
        .into_any_element()
}

/// Modal dialog for trusting a remote fingerprint or accepting incoming files / control requests.
pub fn remote_dialog(
    title: &'static str,
    lines: Vec<String>,
    accept_label: &'static str,
    cancel_label: &'static str,
    on_accept: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_cancel: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let mut body = div().flex().flex_col().gap_2();
    for line in lines {
        body = body.child(div().text_sm().text_color(muted()).child(line));
    }
    modal_overlay(
        modal_card(480., elevated(), 16.)
            .child(
                div()
                    .text_base()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(body)
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(Button::new("rd-cancel", cancel_label).on_click(on_cancel))
                    .child(
                        Button::new("rd-accept", accept_label)
                            .primary()
                            .on_click(on_accept),
                    ),
            ),
    )
}

/// "Allow remote control?" with the scam shield: warnings first (in warning colour), then the
/// fingerprint. `allow_in` > 0 keeps Allow disabled and counts down, so a stranger is never let in
/// on reflex. Deny is always available.
pub fn consent_dialog(
    warnings: Vec<String>,
    lines: Vec<String>,
    allow_in: u64,
    on_allow: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_deny: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let mut notes = div()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded(px(10.))
        .bg(warn_soft());
    for w in warnings {
        notes = notes.child(
            div()
                .flex()
                .gap_2()
                .text_sm()
                .text_color(warn())
                .child(div().flex_none().child(ico("shield", 14., warn())))
                .child(div().flex_1().min_w(px(0.)).child(w)),
        );
    }
    let mut body = div().flex().flex_col().gap_2();
    for line in lines {
        body = body.child(div().text_sm().text_color(muted()).child(line));
    }
    let allow_label: SharedString = if allow_in > 0 {
        format!("Allow ({allow_in})").into()
    } else {
        "Allow".into()
    };
    modal_overlay(
        modal_card(520., elevated(), 16.)
            .child(
                div()
                    .text_base()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Allow remote control?"),
            )
            .child(notes)
            .child(body)
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("rd-accept", allow_label)
                            .enabled(allow_in == 0)
                            .on_click(on_allow),
                    )
                    .child(Button::new("rd-cancel", "Deny").primary().on_click(on_deny)),
            ),
    )
}

/// Red bar across the top while a viewer controls this computer, with a way out that is always one
/// click away: end the session, or end it and never let that computer in again. A viewer that is
/// not a saved helper yet can be saved as one under a name ("Dad"), for the next consent question.
pub fn controlled_banner(
    fingerprint: &str,
    helper: Option<&str>,
    helper_name: Entity<TextInput>,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let short: String = fingerprint
        .trim_start_matches("SHA256:")
        .chars()
        .take(8)
        .collect();
    let who = match helper {
        Some(name) => format!("{name} is controlling this computer."),
        None => format!(
            "Another computer ({short}…) is controlling this one. If you did not expect this, press Stop and block."
        ),
    };
    let mut bar = div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_3()
        .px_4()
        .py_2()
        .bg(danger_soft())
        .border_b_1()
        .border_color(danger())
        .child(div().flex_none().child(ico("shield", 14., danger())))
        .child(
            div()
                .flex_1()
                .min_w(px(240.))
                .text_sm()
                .text_color(danger())
                .child(who),
        );
    if helper.is_none() {
        bar = bar.child(
            div()
                .flex_none()
                .w(px(300.))
                .flex()
                .gap_2()
                .child(field(helper_name, cx))
                .child(
                    Button::new("ctl-helper", "Save as helper").on_click(cx.listener(
                        |this, _e, _w, cx| {
                            this.save_helper(cx);
                        },
                    )),
                ),
        );
    }
    bar.child(
        Button::new("ctl-end", "End session").on_click(cx.listener(|this, _e, _w, cx| {
            this.end_agent_session(false);
            cx.notify();
        })),
    )
    .child(
        Button::new("ctl-block", "Stop and block")
            .variant(Variant::Danger)
            .on_click(cx.listener(|this, _e, _w, cx| {
                this.end_agent_session(true);
                cx.notify();
            })),
    )
}

/// "Help me": what to read out to the helper over the phone. `code` is the ID grouped in threes, or
/// this computer's address on the local network; `None` while it is not known yet.
pub fn help_dialog(
    code: Option<String>,
    note: String,
    fingerprint: Option<String>,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let mut card = modal_card(520., elevated(), 16.)
        .child(
            div()
                .text_base()
                .font_weight(FontWeight::SEMIBOLD)
                .child("Get help from someone you trust"),
        )
        .child(
            div()
                .text_sm()
                .text_color(muted())
                .child("Call your helper and read them this:"),
        )
        .child(
            div()
                .py_3()
                .flex()
                .justify_center()
                .text_3xl()
                .font_weight(FontWeight::BOLD)
                .font_family("Monospace")
                .text_color(text())
                .child(code.unwrap_or_else(|| "…".into())),
        )
        .child(div().text_sm().text_color(muted()).child(note));
    if let Some(fp) = fingerprint {
        card = card.child(div().text_xs().text_color(muted()).child(format!(
            "If they ask for the fingerprint, it starts with {}.",
            fp.trim_start_matches("SHA256:").chars().take(8).collect::<String>()
        )));
    }
    card = card
        .child(
            div()
                .flex()
                .gap_2()
                .p_3()
                .rounded(px(10.))
                .bg(warn_soft())
                .text_sm()
                .text_color(warn())
                .child(div().flex_none().child(ico("shield", 14., warn())))
                .child(div().flex_1().min_w(px(0.)).child(
                    "You will be asked before anyone can see your screen. Only allow people you called yourself.",
                )),
        )
        .child(
            div()
                .flex()
                .justify_end()
                .gap_2()
                .child(
                    Button::new("help-stop", "Stop sharing").on_click(cx.listener(
                        |this, _e, _w, cx| {
                            this.stop_help(cx);
                        },
                    )),
                )
                .child(Button::new("help-done", "Done").primary().on_click(cx.listener(
                    |this, _e, _w, cx| {
                        this.help_open = false;
                        cx.notify();
                    },
                ))),
        );
    modal_overlay(card)
}
