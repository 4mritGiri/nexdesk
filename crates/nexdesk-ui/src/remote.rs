//! Remote Control screen: address input, agent status, relay config, chat, and sharing options.

use gpui::{
    div, px, relative, App, Context, CursorStyle, Entity, FontWeight, IntoElement, MouseButton,
    SharedString, Window,
};

use crate::{
    app::{NexDeskApp, TextInput},
    primitives::{ico, icon_button, icon_tile, status_pill, toolbar_button_dyn},
    theme::*,
};
use gpui::prelude::*;

/// Styled text input field wrapper with focus handling.
pub fn field(input: Entity<TextInput>, cx: &mut Context<NexDeskApp>) -> impl IntoElement {
    let handle = input.read(cx).focus_handle.clone();
    div()
        .flex_1()
        .h(px(36.))
        .px_3()
        .rounded(px(8.))
        .bg(panel_2())
        .flex()
        .items_center()
        .cursor(CursorStyle::IBeam)
        .on_mouse_down(MouseButton::Left, move |_e, window, cx| {
            window.focus(&handle, cx)
        })
        .child(div().w_full().child(input))
}

#[allow(clippy::too_many_arguments)]
pub fn remote_view(
    addr: Entity<TextInput>,
    msg: &str,
    probing: bool,
    sharing: bool,
    fingerprint: Option<String>,
    relay_input: Entity<TextInput>,
    agent_id: Option<String>,
    relay_status: String,
    view_only: bool,
    clipboard: bool,
    open_windows: usize,
    advanced: bool,
    chat: Vec<(bool, String)>,
    chat_input: Entity<TextInput>,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let card = || {
        div()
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
    };
    let heading = |icon: &'static str, title: &'static str, sub: &'static str| {
        div()
            .flex()
            .items_center()
            .gap_3()
            .child(icon_tile(icon, accent_hover()))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_base()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(div().text_xs().text_color(muted()).child(sub)),
            )
    };
    let hint = |t: String| div().text_xs().text_color(muted()).child(t);
    let has_relay = !relay_input.read(cx).value().trim().is_empty();

    // ---- left: this computer
    let mut mine = card().child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(heading(
                "monitor",
                "This computer",
                "Let someone connect to you",
            ))
            .child(status_pill(sharing, "Sharing", "Not sharing")),
    );
    // the ID, big, in a quiet box
    let id_text = match &agent_id {
        Some(id) => format!("{} {} {}", &id[0..3], &id[3..6], &id[6..9]),
        None => "--- --- ---".to_string(),
    };
    mine = mine.child(
        div()
            .p_4()
            .rounded(px(12.))
            .bg(input_bg())
            .flex()
            .flex_col()
            .gap_1()
            .child(div().text_xs().text_color(muted()).child("Your ID"))
            .child(
                div()
                    .text_3xl()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if agent_id.is_some() { text() } else { dim() })
                    .child(id_text),
            )
            .child(hint(match (&agent_id, sharing) {
                (Some(_), _) => "Tell this number to the person who will connect.".into(),
                (None, true) if has_relay => "Getting your ID...".into(),
                (None, true) => {
                    "No ID yet: add a relay server under Settings, then turn sharing off and on."
                        .into()
                }
                (None, false) => "Start sharing to get an ID.".into(),
            })),
    );
    if agent_id.is_some() {
        mine = mine.child(
            div()
                .flex()
                .gap_2()
                .child(icon_button(
                    "id-copy",
                    "copy",
                    "Copy ID",
                    false,
                    true,
                    cx.listener(|this, _e, _w, cx| {
                        this.copy_id(cx);
                        cx.notify();
                    }),
                ))
                .child(icon_button(
                    "id-new",
                    "refresh-cw",
                    "New ID",
                    false,
                    true,
                    cx.listener(|this, _e, _w, cx| {
                        this.new_id(cx);
                        cx.notify();
                    }),
                )),
        );
    }
    if sharing && !relay_status.is_empty() {
        mine = mine.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .text_xs()
                .text_color(muted())
                .child(ico("wifi", 14., muted()))
                .child(format!("Server: {relay_status}")),
        );
    }
    if sharing {
        if let Some(fp) = fingerprint {
            mine = mine.child(
                div()
                    .p_3()
                    .rounded(px(10.))
                    .bg(input_bg())
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_xs()
                            .text_color(muted())
                            .child(ico("fingerprint", 14., muted()))
                            .child("Fingerprint: the other person checks it once"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_family("Monospace")
                            .text_color(text())
                            .child(fp),
                    ),
            );
        }
    }
    mine = mine
        .child(div().flex().child(icon_button(
            "share-toggle",
            "power",
            if sharing {
                "Stop sharing"
            } else {
                "Start sharing"
            },
            !sharing,
            true,
            cx.listener(|this, _e, _w, cx| {
                this.toggle_agent(cx);
                cx.notify();
            }),
        )))
        .child(hint("You are asked to allow every connection.".into()));

    // ---- right: connect to another computer
    let theirs = card()
        .child(heading(
            "link",
            "Connect to another computer",
            "Control or help someone else",
        ))
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .text_xs()
                        .text_color(muted())
                        .child("ID (9 digits) or address"),
                )
                .child(div().flex().child(field(addr, cx))),
        )
        .child(div().flex().child(icon_button(
            "remote-connect",
            "arrow-right",
            if probing { "Connecting..." } else { "Connect" },
            true,
            !probing,
            cx.listener(|this, _e, _w, cx| {
                this.remote_connect(cx);
                cx.notify();
            }),
        )))
        .when(open_windows > 0, |d| {
            d.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_xs()
                    .text_color(muted())
                    .child(div().size(px(7.)).rounded(px(4.)).bg(ok()))
                    .child(format!("{open_windows} remote window(s) open")),
            )
        })
        .child(hint(
            "The first time, compare the fingerprint to be sure it is the right computer.".into(),
        ));

    // ---- chat (only while sharing)
    let chat_card = sharing.then(|| {
        let mut list = div()
            .id("chat-scroll")
            .max_h(px(260.))
            .min_h(px(120.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded(px(12.))
            .bg(input_bg());
        if chat.is_empty() {
            list = list.child(
                div()
                    .py_6()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .child(ico("message", 28., dim()))
                    .child(hint(
                        "No messages yet. Say hello to the person connected.".into(),
                    )),
            );
        }
        for (i, (mine_msg, t)) in chat.iter().rev().take(40).rev().enumerate() {
            let bubble = div()
                .max_w(relative(0.75))
                .px_3()
                .py_2()
                .rounded(px(12.))
                .text_sm()
                .when(*mine_msg, |d| d.bg(accent()).text_color(on_accent()))
                .when(!*mine_msg, |d| d.bg(panel_2()).text_color(text()))
                .child(t.clone());
            list = list.child(
                div()
                    .id(SharedString::from(format!("chat-{i}")))
                    .w_full()
                    .flex()
                    .when(*mine_msg, |d| d.justify_end())
                    .child(bubble),
            );
        }
        div()
            .w_full()
            .p_5()
            .rounded(px(14.))
            .bg(panel())
            .border_1()
            .border_color(border())
            .flex()
            .flex_col()
            .gap_3()
            .child(heading(
                "message",
                "Chat",
                "With whoever is connected to this computer",
            ))
            .child(list)
            .child(
                div()
                    .flex()
                    .gap_2()
                    .items_center()
                    .child(div().flex_1().child(field(chat_input, cx)))
                    .child(icon_button(
                        "chat-send",
                        "send",
                        "Send",
                        true,
                        true,
                        cx.listener(|this, _e, _w, cx| {
                            this.send_chat(cx);
                            cx.notify();
                        }),
                    )),
            )
            .child(hint(
                "Files sent to you are saved in Downloads/NexDesk after you accept them.".into(),
            ))
    });

    // ---- settings, collapsed by default
    let mut options = div()
        .w_full()
        .p_5()
        .rounded(px(14.))
        .bg(panel())
        .border_1()
        .border_color(border())
        .flex()
        .flex_col()
        .gap_4()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(heading(
                    "sliders",
                    "Settings",
                    "Relay server and sharing rules",
                ))
                .child(icon_button(
                    "remote-adv",
                    if advanced {
                        "chevron-down"
                    } else {
                        "chevron-right"
                    },
                    if advanced { "Hide" } else { "Show" },
                    false,
                    true,
                    cx.listener(|this, _e, _w, cx| {
                        this.remote_adv = !this.remote_adv;
                        cx.notify();
                    }),
                )),
        );
    if advanced {
        options = options
            .child(hint("Relay server: lets people reach you by ID over the internet. Leave empty to use only your local network. Set it before turning sharing on.".into()))
            .child(div().flex().child(field(relay_input, cx)))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(icon_button(
                        "share-viewonly",
                        if view_only { "eye" } else { "users" },
                        if view_only { "Others can only watch" } else { "Others can control" },
                        false,
                        !sharing,
                        cx.listener(|this, _e, _w, cx| {
                            this.share_view_only = !this.share_view_only;
                            cx.notify();
                        }),
                    ))
                    .child(icon_button(
                        "share-clip",
                        "clipboard",
                        if clipboard { "Clipboard shared" } else { "Clipboard private" },
                        false,
                        !sharing,
                        cx.listener(|this, _e, _w, cx| {
                            this.share_clipboard = !this.share_clipboard;
                            cx.notify();
                        }),
                    )),
            )
            .child(hint("Works with Linux X11 / XWayland screens. Encryption is a prototype, not independently reviewed.".into()));
    }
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
                .gap_4()
                .child(mine)
                .child(theirs),
        )
        .when(!msg.is_empty(), |d| {
            d.child(
                div()
                    .px_4()
                    .py_3()
                    .rounded(px(10.))
                    .bg(accent_soft())
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_sm()
                    .child(ico("info", 16., accent_hover()))
                    .child(msg.to_string()),
            )
        })
        .children(chat_card)
        .child(options)
}

/// A modal question with two buttons, drawn like the other popups.
#[allow(clippy::too_many_arguments)]
pub fn remote_dialog(
    title: &'static str,
    lines: Vec<String>,
    yes: &'static str,
    no: &'static str,
    on_yes: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
    on_no: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let mut body = div().flex().flex_col().gap_2();
    for l in lines {
        body = body.child(div().text_sm().child(l));
    }
    div()
        .absolute()
        .inset_0()
        .occlude()
        .bg(scrim())
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .w(px(520.))
                .p_6()
                .rounded(px(16.))
                .bg(popover())
                .border_1()
                .border_color(border())
                .shadow_lg()
                .flex()
                .flex_col()
                .gap_4()
                .child(
                    div()
                        .text_lg()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .child(body)
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap_3()
                        .child(toolbar_button_dyn("rd-no".into(), no, true, on_no))
                        .child(toolbar_button_dyn("rd-yes".into(), yes, true, on_yes)),
                ),
        )
}
