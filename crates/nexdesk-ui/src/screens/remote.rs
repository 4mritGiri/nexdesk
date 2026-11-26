//! Remote Control screen: address input, agent status, relay config, chat, and sharing options.

use gpui::{
    div, px, App, ClickEvent, Context, CursorStyle, Entity, FontWeight, IntoElement, MouseButton,
    Window,
};

use crate::{
    app::{NexDeskApp, TextInput},
    components::{badge, ico, icon_tile, modal_card, modal_overlay, Button, Tone, Variant},
    theme::*,
};
use gpui::prelude::*;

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

/// Quick-connect endpoint chip.
fn quick_chip(name: &str, host: &str, latency: u32) -> impl IntoElement {
    div()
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
        .child(
            div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(name.to_string()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(muted())
                        .font_family("Monospace")
                        .child(format!("{host} · {latency} ms")),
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

#[allow(clippy::too_many_arguments)]
pub fn remote_view(
    addr: Entity<TextInput>,
    msg: &str,
    probing: bool,
    sharing: bool,
    _fingerprint: Option<String>,
    _relay_input: Entity<TextInput>,
    agent_id: Option<String>,
    _relay_status: String,
    _view_only: bool,
    _clipboard: bool,
    _open_windows: usize,
    _advanced: bool,
    _chat: Vec<(bool, String)>,
    _chat_input: Entity<TextInput>,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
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
                        .text_xs()
                        .text_color(accent())
                        .cursor_pointer()
                        .child("Fill Sample IP"),
                ),
        )
        // Address input
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(field(addr.clone(), cx))
                .child(
                    div()
                        .text_xs()
                        .text_color(dim())
                        .child("e.g. 842 910 334 or 172.31.203.37"),
                ),
        )
        // Protocol selector row + connect button
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .h(px(36.))
                        .px_3()
                        .rounded(px(8.))
                        .bg(panel_2())
                        .border_1()
                        .border_color(border())
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_sm()
                        .text_color(text())
                        .child("RDP - Hardware Accel (60 FPS)")
                        .child(ico("chevron-down", 14., muted())),
                )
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
                    .on_click(cx.listener(|this, _e, _w, cx| {
                        this.remote_connect(cx);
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
            // One-time PIN
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_sm().text_color(muted()).child(format!(
                        "One-Time PIN: {}",
                        if sharing { "948210" } else { "——" }
                    )))
                    .child(
                        div()
                            .id("rotate-pin")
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
                            .child("Rotate PIN"),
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
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_3()
                .child(quick_chip("MBL Desktop", "10.1.30.7", 12))
                .child(quick_chip("SBL Desktop", "172.31.203.37", 18))
                .child(quick_chip("Yaman Desktop", "192.168.1.149", 4)),
        );

    // Top badge
    let tunnel_badge = div().flex().justify_end().child(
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
            .child("Direct TLS 1.3 Tunnel"),
    );

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_4()
        .child(tunnel_badge)
        .child(div().flex().flex_wrap().gap_4().child(left).child(right))
        .child(quick_connects)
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
