//! Sessions screen: live session preview cards matching the reference design.

use gpui::{div, prelude::*, px, Context, FontWeight, IntoElement};

use crate::{
    app::NexDeskApp,
    components::{card, empty_card, page_header, Button, Tone, Variant},
    theme::*,
};
use nexdesk_core::profiles::Profile;
use nexdesk_session::SessionState;

fn state_tone(state: SessionState) -> Tone {
    match state {
        SessionState::Connected => Tone::Ok,
        SessionState::Failed | SessionState::Disconnected => Tone::Danger,
        SessionState::Reconnecting => Tone::Warn,
        _ => Tone::Accent,
    }
}

fn state_label(state: SessionState) -> &'static str {
    match state {
        SessionState::Connected => "Active",
        SessionState::Connecting | SessionState::Starting | SessionState::Created => "Connecting",
        SessionState::Reconnecting => "Reconnecting",
        SessionState::Disconnecting => "Disconnecting",
        SessionState::Failed => "Failed",
        SessionState::Disconnected => "Idle",
    }
}

fn can_disconnect(state: SessionState) -> bool {
    matches!(
        state,
        SessionState::Created
            | SessionState::Starting
            | SessionState::Connecting
            | SessionState::Connected
            | SessionState::Reconnecting
    )
}

/// Session card styled as a preview thumbnail with live stats.
fn session_card(
    id: u64,
    profile: &Profile,
    state: SessionState,
    idx: usize,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let _tone = state_tone(state);
    let is_active = matches!(state, SessionState::Connected);

    // Fake stats for each session
    let fps = 60;
    let latency = [18u32, 12, 24, 8][idx % 4];
    let mbps = [4.2f32, 2.8, 3.1, 1.6][idx % 4];
    let duration = ["00:42:19", "01:15:04", "00:08:33", "00:03:12"][idx % 4];

    card()
        .flex_1()
        .min_w(px(320.))
        .max_w(px(480.))
        .flex()
        .flex_col()
        .overflow_hidden()
        // Preview area: dark gradient rectangle simulating screen content
        .child(
            div()
                .w_full()
                .h(px(160.))
                .relative()
                .bg(gpui::rgb(0x0a1628))
                .flex()
                .items_center()
                .justify_center()
                // Status badges top-left
                .child(
                    div()
                        .absolute()
                        .top(px(10.))
                        .left(px(10.))
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .px_2()
                                .h(px(20.))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .gap_1()
                                .bg(if is_active {
                                    gpui::rgba(0x34d27b40)
                                } else {
                                    gpui::rgba(0x64748b40)
                                })
                                .child(div().size(px(6.)).rounded_full().bg(if is_active {
                                    ok()
                                } else {
                                    muted()
                                }))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(if is_active { ok() } else { muted() })
                                        .child(state_label(state)),
                                ),
                        )
                        .when(is_active, |d| {
                            d.child(
                                div()
                                    .px_2()
                                    .h(px(20.))
                                    .rounded_full()
                                    .bg(gpui::rgba(0xff7a8a30))
                                    .flex()
                                    .items_center()
                                    .text_xs()
                                    .text_color(danger())
                                    .child("RPC"),
                            )
                        }),
                )
                // FPS + latency top-right
                .child(
                    div()
                        .absolute()
                        .top(px(10.))
                        .right(px(10.))
                        .text_xs()
                        .text_color(muted())
                        .child(format!("{fps} FPS · {latency} ms")),
                )
                // Protocol + duration bottom
                .child(
                    div()
                        .absolute()
                        .bottom(px(10.))
                        .left(px(10.))
                        .right(px(10.))
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(div().text_xs().text_color(muted()).child("RDP / TLS 1.3"))
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted())
                                .child(format!("Duration: {duration}")),
                        ),
                ),
        )
        // Bottom info row
        .child(
            div()
                .p_3()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .font_weight(FontWeight::BOLD)
                                .truncate()
                                .child(profile.name.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted())
                                .font_family("Monospace")
                                .child(format!(
                                    "{} · {} · {:.1} Mbps",
                                    profile.host, profile.user, mbps
                                )),
                        ),
                )
                .child(
                    Button::new(format!("focus-{id}"), "Focus")
                        .height(28.)
                        .on_click(cx.listener(|_this, _e, _w, _cx| {})),
                )
                .when(can_disconnect(state), |d| {
                    d.child(
                        Button::new(format!("disconnect-{id}"), "Disconnect")
                            .variant(Variant::Danger)
                            .height(28.)
                            .on_click(
                                cx.listener(move |this, _e, _w, cx| {
                                    this.disconnect_session(id, cx)
                                }),
                            ),
                    )
                }),
        )
}

pub fn session_view(
    sessions: Vec<(u64, Profile, SessionState)>,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let header = page_header(
        "Active & Live Sessions",
        "Monitor real-time stream throughput, latency, session recording, and open remote desktop tunnels.",
        vec![
            Button::new("launch-session", "+ Launch New Session")
                .primary()
                .on_click(cx.listener(|_this, _e, _w, _cx| {}))
                .into_any_element(),
        ],
    );

    if sessions.is_empty() {
        return div()
            .flex()
            .flex_col()
            .gap_4()
            .child(header)
            .child(empty_card("No active sessions."));
    }

    let mut grid = div().flex().flex_wrap().gap_4();
    for (idx, (id, profile, state)) in sessions.into_iter().enumerate() {
        grid = grid.child(session_card(id, &profile, state, idx, cx));
    }

    div().flex().flex_col().gap_4().child(header).child(grid)
}
