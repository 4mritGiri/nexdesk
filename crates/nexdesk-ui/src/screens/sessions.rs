//! Sessions screen: one card per live or recent session with state badge and disconnect.

use gpui::{div, prelude::*, px, Context, FontWeight, IntoElement};

use crate::{
    app::NexDeskApp,
    components::{badge, card, empty_card, icon_tile, page_header, Button, Tone, Variant},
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

fn session_card(
    id: u64,
    profile: &Profile,
    state: SessionState,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    card()
        .w_full()
        .p_4()
        .flex()
        .items_center()
        .gap_3()
        .child(icon_tile("monitor", state_tone(state).fg()))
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
                        .child(format!("{} \u{b7} {}", profile.host, profile.user)),
                ),
        )
        .child(badge(format!("#{id}"), Tone::Neutral))
        .child(badge(format!("{state:?}"), state_tone(state)))
        .when(can_disconnect(state), |d| {
            d.child(
                Button::new(format!("disconnect-{id}"), "Disconnect")
                    .variant(Variant::Danger)
                    .on_click(cx.listener(move |this, _e, _w, cx| this.disconnect_session(id, cx))),
            )
        })
}

pub fn session_view(
    sessions: Vec<(u64, Profile, SessionState)>,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let mut list = div().flex().flex_col().gap_3();
    if sessions.is_empty() {
        list = list.child(empty_card("No active sessions."));
    }
    for (id, profile, state) in sessions {
        list = list.child(session_card(id, &profile, state, cx));
    }
    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(page_header(
            "Active Sessions",
            "Live remote sessions started from this window.",
            Vec::new(),
        ))
        .child(list)
        .px(px(0.))
}
