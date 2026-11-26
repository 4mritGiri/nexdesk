//! Connections screen: saved profiles as cards (grid) or rows (list), with a selection bar.

use gpui::{
    div, prelude::*, px, AnyElement, ClickEvent, Context, FontWeight, IntoElement, SharedString,
};

use crate::{
    app::NexDeskApp,
    components::{
        action_button, badge, card, empty_card, icon_tile, page_header, toolbar_button, Tone,
    },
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

/// Click on a profile: select it, a double click opens the password prompt.
fn select_handler(
    index: usize,
    cx: &mut Context<NexDeskApp>,
) -> Box<dyn Fn(&ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static> {
    Box::new(cx.listener(move |this, event: &ClickEvent, window, cx| {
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

fn profile_tile(
    index: usize,
    p: &Profile,
    selected: bool,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    card()
        .id(SharedString::from(format!("profile-{index}")))
        .w(px(300.))
        .flex_none()
        .p_4()
        .flex()
        .flex_col()
        .gap_3()
        .cursor_pointer()
        .border_color(if selected { accent() } else { border() })
        .bg(if selected { accent_soft() } else { surface() })
        .when(!selected, |d| d.hover(|s| s.bg(row_hover())))
        .on_click(select_handler(index, cx))
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(icon_tile("monitor", accent()))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .truncate()
                                .child(p.name.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted())
                                .font_family("Monospace")
                                .truncate()
                                .child(format!("{} · {}", p.host, p.user)),
                        ),
                )
                .child(badge("RDP", Tone::Accent)),
        )
        .child(
            div()
                .flex()
                .gap_2()
                .child(badge(
                    format!("{}\u{d7}{}", p.width, p.height),
                    Tone::Neutral,
                ))
                .child(badge(p.speed.label(), Tone::Neutral)),
        )
}

fn profile_row(
    index: usize,
    p: &Profile,
    selected: bool,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let cell = |w: f32, s: String| {
        div()
            .w(px(w))
            .text_sm()
            .text_color(muted())
            .truncate()
            .child(s)
    };
    div()
        .id(SharedString::from(format!("profile-{index}")))
        .w_full()
        .h(px(52.))
        .px_3()
        .rounded(px(10.))
        .flex()
        .items_center()
        .gap_3()
        .cursor_pointer()
        .bg(if selected { accent_soft() } else { bg() })
        .when(!selected, |d| d.hover(|s| s.bg(row_hover())))
        .on_click(select_handler(index, cx))
        .child(icon_tile("monitor", accent()))
        .child(
            div()
                .flex_1()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .truncate()
                .child(p.name.clone()),
        )
        .child(cell(220., p.host.clone()))
        .child(cell(120., p.user.clone()))
        .child(cell(100., format!("{}\u{d7}{}", p.width, p.height)))
        .child(cell(90., p.speed.label().to_string()))
}

/// Bar under the header with the actions for the selected connection.
fn selection_bar(
    selected: Option<&Profile>,
    has_saved_pw: bool,
    confirming: bool,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let has_selection = selected.is_some();
    card()
        .w_full()
        .px_4()
        .h(px(52.))
        .flex()
        .items_center()
        .justify_between()
        .child(match selected {
            Some(p) => div()
                .flex()
                .items_center()
                .gap_3()
                .child(badge("SELECTED", Tone::Accent))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(p.name.clone()),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(muted())
                        .font_family("Monospace")
                        .child(p.host.clone()),
                ),
            None => div()
                .text_sm()
                .text_color(muted())
                .child("Select a connection to act on it."),
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(toolbar_button(
                    "Edit",
                    has_selection,
                    false,
                    NexDeskApp::open_editor_edit,
                    cx,
                ))
                .child(toolbar_button(
                    "Duplicate",
                    has_selection,
                    false,
                    NexDeskApp::duplicate_selected,
                    cx,
                ))
                .when(has_saved_pw, |d| {
                    d.child(toolbar_button(
                        "Forget password",
                        true,
                        false,
                        |this, _w, cx| this.forget_saved_password(cx),
                        cx,
                    ))
                })
                .child(toolbar_button(
                    if confirming {
                        "Confirm delete"
                    } else {
                        "Delete"
                    },
                    has_selection,
                    true,
                    NexDeskApp::delete_selected,
                    cx,
                )),
        )
}

pub fn connection_view(
    profiles: Vec<Profile>,
    selected_profile: Option<usize>,
    pending_delete: Option<usize>,
    grid_view: bool,
    filter: String,
    has_saved_pw: bool,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let total = profiles.len();
    let selected = selected_profile.and_then(|i| profiles.get(i)).cloned();

    let mut items = div().flex().gap_3();
    items = if grid_view {
        items.flex_wrap().gap_4()
    } else {
        items.flex_col().gap_1()
    };
    let mut shown = 0;
    for (index, p) in profiles.iter().enumerate() {
        // `index` stays the position in the full list so selection keeps working while filtering.
        if !matches_filter(p, &filter) {
            continue;
        }
        shown += 1;
        let is_sel = selected_profile == Some(index);
        items = if grid_view {
            items.child(profile_tile(index, p, is_sel, cx))
        } else {
            items.child(profile_row(index, p, is_sel, cx))
        };
    }

    let body: AnyElement = if shown == 0 {
        empty_card(if total == 0 {
            "No connections yet. Press New Connection to add one."
        } else {
            "No connection matches your search."
        })
        .into_any_element()
    } else {
        items.into_any_element()
    };

    let confirming = pending_delete.is_some() && pending_delete == selected_profile;
    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(page_header(
            "Saved Connections",
            "Passwords are never stored in plaintext .rdp files. Double-click a host to open an encrypted session.",
            vec![
                toolbar_button("New Connection", true, false, NexDeskApp::open_editor_new, cx).into_any_element(),
                action_button("Connect", selected.is_some(), cx).into_any_element(),
            ],
        ))
        .child(selection_bar(selected.as_ref(), has_saved_pw, confirming, cx))
        .child(body)
}
