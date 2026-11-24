//! Sessions screen: active sessions list with status and disconnect buttons.

use gpui::{div, px, Context, FontWeight, IntoElement, SharedString};

use crate::{app::NexDeskApp, theme::*};
use gpui::prelude::*;
use nexdesk_core::profiles::Profile;
use nexdesk_session::SessionState;

pub fn session_view(
    sessions: Vec<(u64, Profile, SessionState)>,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    if sessions.is_empty() {
        return div().flex().flex_col().gap_2().child(
            div()
                .p_5()
                .rounded(px(12.))
                .bg(panel())
                .text_color(muted())
                .child("No active sessions."),
        );
    }

    let mut list = div().flex().flex_col().gap_2();

    for (id, profile, state) in sessions {
        let can_disconnect = matches!(
            state,
            SessionState::Created
                | SessionState::Starting
                | SessionState::Connecting
                | SessionState::Connected
                | SessionState::Reconnecting
        );

        let card = div()
            .p_4()
            .rounded(px(12.))
            .bg(panel())
            .flex()
            .items_center()
            .child(
                div()
                    .flex_1()
                    .child(
                        div()
                            .font_weight(FontWeight::BOLD)
                            .child(profile.name.clone()),
                    )
                    .child(
                        div()
                            .mt_1()
                            .text_sm()
                            .text_color(muted())
                            .child(format!("{}  •  {}", profile.host, profile.user)),
                    )
                    .child(
                        div()
                            .mt_1()
                            .text_xs()
                            .text_color(muted())
                            .child(format!("Session #{id}  •  {:?}", state)),
                    ),
            );

        if can_disconnect {
            list = list.child(
                card.child(
                    div()
                        .id(SharedString::from(format!("disconnect-{id}")))
                        .px_3()
                        .py_2()
                        .rounded(px(8.))
                        .bg(panel_2())
                        .hover(|s| s.bg(hover()))
                        .text_color(text())
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _event, _window, cx| {
                            this.disconnect_session(id, cx);
                        }))
                        .child("Disconnect"),
                ),
            );
        } else {
            list = list.child(card);
        }
    }

    list
}
