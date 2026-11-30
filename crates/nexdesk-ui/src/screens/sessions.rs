//! Sessions screen: one card per running RDP session, with real state, timing and actions.

use std::time::Duration;

use std::{collections::HashMap, sync::Arc};

use gpui::{
    div, img, prelude::*, px, Context, FontWeight, ImageSource, IntoElement, ObjectFit,
    RenderImage, SharedString,
};

use crate::{
    app::NexDeskApp,
    components::{
        card, empty_card, ico,
        table::{MONO_FONT, UI_FONT},
        Button,
    },
    theme::*,
};
use nexdesk_core::live::LiveStats;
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

type LiveMap = HashMap<String, (LiveStats, Option<Arc<RenderImage>>)>;

/// Dark translucent chip drawn over the preview.
fn overlay_chip(content: impl IntoElement) -> gpui::Div {
    div()
        .flex_none()
        .h(px(24.))
        .px(px(9.))
        .flex()
        .items_center()
        .gap(px(6.))
        .rounded_full()
        .bg(gpui::rgba(0x0b1018d9))
        .border_1()
        .border_color(gpui::rgba(0xffffff1a))
        .text_size(px(11.5))
        .font_family(MONO_FONT)
        .child(content)
}

/// Session card: live preview of the remote screen with state, stats and actions.
fn session_card(
    info: &SessionInfo,
    live: Option<&(LiveStats, Option<Arc<RenderImage>>)>,
    hovered: bool,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let id = info.id;
    let profile = &info.profile;
    let disc_name = format!("#{id} · {}", profile.name);
    let running = is_live(info.state);
    let stats = live.map(|l| &l.0);
    let thumb = live.and_then(|l| l.1.clone());
    // Active while pictures arrive; Idle when the screen is still.
    let (state_text, state_col) = match (stats, running) {
        (Some(s), true) if s.fps > 0 => ("Active", ok()),
        (Some(_), true) => ("Idle", accent()),
        _ => (state_label(info), if running { warn() } else { muted() }),
    };
    let perf = stats.map(|s| match s.rtt_ms {
        Some(ms) => format!("{} FPS · {ms} ms", s.fps),
        None => format!("{} FPS", s.fps),
    });
    let mbps = stats.map(|s| format!("{:.1} Mbps", s.down_bps * 8.0 / 1_000_000.0));
    let secure = stats.is_some_and(|s| s.secure);
    let nla = stats.is_some_and(|s| s.security.contains("NLA"));

    let mut preview = div()
        .id(SharedString::from(format!("session-preview-{id}")))
        .relative()
        .w_full()
        .h(px(210.))
        .bg(gpui::rgb(0x0b1220))
        .overflow_hidden()
        .on_hover(cx.listener(move |this, h: &bool, _w, cx| {
            let next = if *h {
                Some(id)
            } else if this.session_hover == Some(id) {
                None
            } else {
                this.session_hover
            };
            if next != this.session_hover {
                this.session_hover = next;
                cx.notify();
            }
        }));
    preview = match thumb {
        Some(img_src) => preview.child(
            img(ImageSource::Render(img_src))
                .size_full()
                .object_fit(ObjectFit::Cover),
        ),
        None => preview.child(
            div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .child(ico("monitor", 34., dim()))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(muted())
                        .child(if running {
                            "Waiting for the first picture…"
                        } else {
                            "Session ended"
                        }),
                ),
        ),
    };
    preview = preview
        // top: state and stream stats
        .child(
            div()
                .absolute()
                .top(px(12.))
                .left(px(12.))
                .right(px(12.))
                .flex()
                .items_center()
                .justify_between()
                .child(overlay_chip(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(div().size(px(7.)).rounded_full().bg(state_col))
                        .child(div().text_color(state_col).child(state_text)),
                ))
                .when_some(perf, |d, p| {
                    d.child(overlay_chip(div().text_color(text()).child(p)))
                }),
        )
        // bottom strip: protocol, security and duration
        .child(
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .right_0()
                .h(px(30.))
                .px(px(12.))
                .bg(gpui::rgba(0x0b1018e6))
                .border_t_1()
                .border_color(gpui::rgba(0xffffff12))
                .flex()
                .items_center()
                .justify_between()
                .text_size(px(11.5))
                .font_family(MONO_FONT)
                .text_color(muted())
                .child(format!(
                    "RDP / {}{} · {}",
                    if secure { "TLS" } else { "TLS unverified" },
                    if nla { " · NLA" } else { "" },
                    clock(info.elapsed)
                ))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .text_color(if secure { ok() } else { warn() })
                        .child(ico("shield", 12., if secure { ok() } else { warn() }))
                        .child(if secure {
                            "Secure"
                        } else {
                            "Check certificate"
                        }),
                ),
        );
    if hovered && running {
        preview = preview.child(
            div()
                .absolute()
                .inset_0()
                .bg(gpui::rgba(0x0b101866))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .id(SharedString::from(format!("resume-{id}")))
                        .h(px(38.))
                        .px(px(16.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .rounded(px(10.))
                        .bg(accent())
                        .shadow_lg()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(on_accent())
                        .cursor_pointer()
                        .hover(|s| s.bg(accent_hover()))
                        .on_click(cx.listener(move |this, _e, _w, cx| this.focus_session(id, cx)))
                        .child(ico("maximize", 15., on_accent()))
                        .child("Resume Live Desktop"),
                ),
        );
    }

    let mut details = vec![profile.host.clone(), profile.user.clone()];
    details.extend(mbps);
    let footer = div()
        .px(px(18.))
        .py(px(14.))
        .flex()
        .items_center()
        .gap_3()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .text_size(px(16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(text())
                        .truncate()
                        .child(profile.name.clone()),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .font_family(MONO_FONT)
                        .text_color(muted())
                        .truncate()
                        .child(details.join(" · ")),
                ),
        )
        .when(running, |d| {
            d.child(
                div()
                    .id(SharedString::from(format!("focus-{id}")))
                    .h(px(32.))
                    .px(px(14.))
                    .flex()
                    .items_center()
                    .rounded(px(8.))
                    .bg(panel_2())
                    .border_1()
                    .border_color(border())
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(text())
                    .cursor_pointer()
                    .hover(|s| s.bg(hover()))
                    .on_click(cx.listener(move |this, _e, _w, cx| this.focus_session(id, cx)))
                    .child("Focus"),
            )
        })
        .when(can_disconnect(info.state), |d| {
            d.child(
                div()
                    .id(SharedString::from(format!("disconnect-{id}")))
                    .h(px(32.))
                    .px(px(14.))
                    .flex()
                    .items_center()
                    .rounded(px(8.))
                    .bg(danger_soft())
                    .border_1()
                    .border_color(danger().opacity(0.4))
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(danger())
                    .cursor_pointer()
                    .hover(|s| s.bg(danger().opacity(0.25)))
                    .on_click(cx.listener(move |this, _e, _w, cx| {
                        this.ask_disconnect_session(id, disc_name.clone(), cx)
                    }))
                    .child("Disconnect"),
            )
        });

    card()
        .flex_1()
        .min_w(px(380.))
        .max_w(px(620.))
        .rounded(px(16.))
        .flex()
        .flex_col()
        .overflow_hidden()
        .child(preview)
        .child(footer)
}

pub fn session_view(
    sessions: Vec<SessionInfo>,
    live: &LiveMap,
    hovered: Option<u64>,
    sort: Option<crate::components::table::TableSort>,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let mut sessions = sessions;
    if let Some(s) = sort {
        sessions.sort_by(|a, b| {
            s.apply(match s.col {
                "state" => format!("{:?}", a.state).cmp(&format!("{:?}", b.state)),
                "elapsed" => a.elapsed.cmp(&b.elapsed),
                _ => a
                    .profile
                    .name
                    .to_lowercase()
                    .cmp(&b.profile.name.to_lowercase()),
            })
        });
    }
    let header = div()
        .w_full()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_4()
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(
                    div()
                        .text_size(px(20.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(text())
                        .child("Active & Live Sessions"),
                )
                .child(div().text_size(px(12.)).text_color(muted()).child(
                    "Live preview, stream throughput and latency of your open remote desktops.",
                )),
        )
        .child(
            Button::new("launch-session", "Launch New Session")
                .icon("plus")
                .primary()
                .on_click(cx.listener(|this, _e, w, cx| this.launch_new_session(w, cx))),
        );

    let body = if sessions.is_empty() {
        empty_card("No active sessions. Launch one from a saved connection.").into_any_element()
    } else {
        let mut grid = div().flex().flex_wrap().gap_5();
        for info in &sessions {
            grid = grid.child(session_card(
                info,
                live.get(&info.profile.name),
                hovered == Some(info.id),
                cx,
            ));
        }
        grid.into_any_element()
    };

    div()
        .font_family(UI_FONT)
        .flex()
        .flex_col()
        .gap_5()
        .child(header)
        .child(body)
}
