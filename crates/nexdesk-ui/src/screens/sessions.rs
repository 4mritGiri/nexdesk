//! Sessions screen: one card per running RDP session, with real state, timing and actions.

use std::time::Duration;

use gpui::{div, prelude::*, px, Context, FontWeight, IntoElement};

use crate::{
    app::{HostProbes, NexDeskApp},
    components::{card, empty_card, ico, page_header, Button, Variant},
    theme::*,
};
use nexdesk_session::{SessionInfo, SessionState};

/// The engine reports no handshake progress to the manager, so an engine that is still alive
/// after this long is shown as running instead of connecting.
const CONNECTING_WINDOW: Duration = Duration::from_secs(5);

fn state_label(info: &SessionInfo) -> &'static str {
    match info.state {
        SessionState::Connected => "Active",
        SessionState::Connecting | SessionState::Starting | SessionState::Created => {
            if info.elapsed < CONNECTING_WINDOW {
                "Connecting"
            } else {
                "Running"
            }
        }
        SessionState::Reconnecting => "Reconnecting",
        SessionState::Disconnecting => "Disconnecting",
        SessionState::Failed => "Failed",
        SessionState::Disconnected => "Ended",
    }
}

fn is_live(state: SessionState) -> bool {
    matches!(
        state,
        SessionState::Connected
            | SessionState::Connecting
            | SessionState::Starting
            | SessionState::Created
    )
}

fn can_disconnect(state: SessionState) -> bool {
    is_live(state) || state == SessionState::Reconnecting
}

fn clock(d: Duration) -> String {
    let s = d.as_secs();
    format!("{:02}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
}

/// Session card: a preview panel with the real state and timing, and the actions.
fn session_card(
    info: &SessionInfo,
    probes: &HostProbes,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let id = info.id;
    let profile = &info.profile;
    let disc_name = format!("#{id} · {}", profile.name);
    let live = is_live(info.state);
    let label = state_label(info);
    let latency = match probes.latency_of(&profile.host) {
        Some(Some(ms)) => format!("{ms} ms"),
        Some(None) => "no reply".to_string(),
        None => "measuring".to_string(),
    };

    card()
        .flex_1()
        .min_w(px(320.))
        .max_w(px(480.))
        .flex()
        .flex_col()
        .overflow_hidden()
        .child(
            div()
                .w_full()
                .h(px(160.))
                .relative()
                .bg(gpui::rgb(0x0a1628))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .absolute()
                        .top(px(10.))
                        .left(px(10.))
                        .px_2()
                        .h(px(20.))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .gap_1()
                        .bg(if live {
                            gpui::rgba(0x34d27b40)
                        } else {
                            gpui::rgba(0x64748b40)
                        })
                        .child(div().size(px(6.)).rounded_full().bg(if live {
                            ok()
                        } else {
                            muted()
                        }))
                        .child(
                            div()
                                .text_xs()
                                .text_color(if live { ok() } else { muted() })
                                .child(label),
                        ),
                )
                .child(
                    div()
                        .absolute()
                        .top(px(10.))
                        .right(px(10.))
                        .text_xs()
                        .text_color(muted())
                        .child(format!("Latency: {latency}")),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_2()
                        .child(ico("monitor", 34., dim()))
                        .child(
                            div()
                                .text_xs()
                                .font_family("Monospace")
                                .text_color(muted())
                                .child(format!("{}×{}", profile.width, profile.height)),
                        ),
                )
                .child(
                    div()
                        .absolute()
                        .bottom(px(10.))
                        .left(px(10.))
                        .right(px(10.))
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(div().text_xs().text_color(muted()).child("RDP"))
                        .child(
                            div()
                                .text_xs()
                                .font_family("Monospace")
                                .text_color(muted())
                                .child(format!("Duration: {}", clock(info.elapsed))),
                        ),
                ),
        )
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
                                .truncate()
                                .child(format!(
                                    "{} · {} · {}",
                                    profile.host,
                                    profile.user,
                                    profile.speed.label()
                                )),
                        ),
                )
                .when(live, |d| {
                    d.child(
                        Button::new(format!("focus-{id}"), "Focus")
                            .height(28.)
                            .on_click(
                                cx.listener(move |this, _e, _w, cx| this.focus_session(id, cx)),
                            ),
                    )
                })
                .when(can_disconnect(info.state), |d| {
                    d.child(
                        Button::new(format!("disconnect-{id}"), "Disconnect")
                            .variant(Variant::Danger)
                            .height(28.)
                            .on_click(cx.listener(move |this, _e, _w, cx| {
                                this.ask_disconnect_session(id, disc_name.clone(), cx)
                            })),
                    )
                }),
        )
}

pub fn session_view(
    sessions: Vec<SessionInfo>,
    probes: &HostProbes,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let header = page_header(
        "Active & Live Sessions",
        "Running remote desktop sessions. Focus brings a session window to the front; Disconnect closes it.",
        vec![Button::new("launch-session", "+ Launch New Session")
            .primary()
            .on_click(cx.listener(|this, _e, w, cx| this.launch_new_session(w, cx)))
            .into_any_element()],
    );

    if sessions.is_empty() {
        return div()
            .flex()
            .flex_col()
            .gap_4()
            .child(header)
            .child(empty_card(
                "No active sessions. Choose a saved connection and press Connect to start one.",
            ));
    }

    let mut grid = div().flex().flex_wrap().gap_4();
    for info in &sessions {
        grid = grid.child(session_card(info, probes, cx));
    }

    div().flex().flex_col().gap_4().child(header).child(grid)
}
