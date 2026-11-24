//! Connections screen: grid/list view of saved RDP profiles with selection and actions.

use gpui::{div, px, Context, FontWeight, IntoElement, SharedString};

use crate::{
    app::{action_button, toolbar_button, NexDeskApp},
    theme::*,
};
use gpui::prelude::*;
use nexdesk_core::profiles::Profile;

pub fn connection_view(
    profiles: Vec<Profile>,
    selected_profile: Option<usize>,
    pending_delete: Option<usize>,
    grid_view: bool,
    filter: String,
    has_saved_pw: bool,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let mut grid = div().flex().gap_3();
    grid = if grid_view {
        grid.flex_wrap()
    } else {
        grid.flex_col().gap_1()
    };

    let total = profiles.len();
    let mut shown = 0;

    for (index, profile) in profiles.into_iter().enumerate() {
        // `index` stays the position in the full list so selection keeps working while filtering.
        if !filter.is_empty()
            && ![&profile.name, &profile.host, &profile.user]
                .iter()
                .any(|f| f.to_lowercase().contains(&filter))
        {
            continue;
        }
        shown += 1;
        let selected = selected_profile == Some(index);

        let on_click = cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
            if index < this.state.profiles.len() {
                this.selected_profile = Some(index);
                this.state.selected = Some(index);
                this.state.status = format!("Selected {}", this.state.profiles[index].name);
                if event.click_count() >= 2 {
                    this.open_password_dialog(window, cx);
                }
            }
            cx.notify();
        });

        if grid_view {
            // Little monitor icon drawn from divs (no icon-font dependency).
            let monitor = div()
                .flex()
                .flex_col()
                .items_center()
                .child(
                    div()
                        .w(px(64.))
                        .h(px(44.))
                        .rounded(px(7.))
                        .bg(rgb_blue_dark())
                        .border_2()
                        .border_color(accent_hover())
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(accent_hover())
                        .text_xs()
                        .child("RDP"),
                )
                .child(div().w(px(10.)).h(px(5.)).bg(accent_hover()))
                .child(div().w(px(30.)).h(px(3.)).rounded_full().bg(accent_hover()));

            grid = grid.child(
                div()
                    .id(SharedString::from(format!("profile-{index}")))
                    .w(px(172.))
                    .p_3()
                    .rounded(px(12.))
                    .bg(if selected { accent_soft() } else { bg() })
                    .when(!selected, |d| d.hover(|s| s.bg(row_hover())))
                    .cursor_pointer()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .on_click(on_click)
                    .child(div().h(px(64.)).flex().items_center().child(monitor))
                    .child(
                        div()
                            .max_w_full()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .overflow_hidden()
                            .child(profile.name.clone()),
                    )
                    .child(
                        div()
                            .max_w_full()
                            .text_xs()
                            .text_color(muted())
                            .overflow_hidden()
                            .child(format!("{} · {}", profile.host, profile.user)),
                    )
                    .child(div().text_xs().text_color(muted()).child(format!(
                        "{}×{} · {}",
                        profile.width,
                        profile.height,
                        profile.speed.label()
                    ))),
            );
        } else {
            grid = grid.child(
                div()
                    .id(SharedString::from(format!("profile-{index}")))
                    .w_full()
                    .h(px(52.))
                    .px_3()
                    .rounded(px(10.))
                    .bg(if selected { accent_soft() } else { bg() })
                    .when(!selected, |d| d.hover(|s| s.bg(row_hover())))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap_3()
                    .on_click(on_click)
                    .child(
                        div()
                            .w(px(34.))
                            .h(px(24.))
                            .rounded(px(5.))
                            .bg(rgb_blue_dark())
                            .border_1()
                            .border_color(accent_hover()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .overflow_hidden()
                            .child(profile.name.clone()),
                    )
                    .child(
                        div()
                            .w(px(220.))
                            .text_sm()
                            .text_color(muted())
                            .overflow_hidden()
                            .child(profile.host.clone()),
                    )
                    .child(
                        div()
                            .w(px(120.))
                            .text_sm()
                            .text_color(muted())
                            .overflow_hidden()
                            .child(profile.user.clone()),
                    )
                    .child(
                        div()
                            .w(px(100.))
                            .text_xs()
                            .text_color(muted())
                            .child(format!("{}×{}", profile.width, profile.height)),
                    )
                    .child(
                        div()
                            .w(px(90.))
                            .text_xs()
                            .text_color(muted())
                            .child(profile.speed.label()),
                    ),
            );
        }
    }

    if shown == 0 {
        grid = grid.child(
            div()
                .w_full()
                .p_8()
                .rounded(px(12.))
                .bg(panel())
                .text_color(muted())
                .flex()
                .justify_center()
                .child(if total == 0 {
                    "No connections yet. Press New to add one."
                } else {
                    "No connection matches your search."
                }),
        );
    }

    let has_selection = selected_profile.is_some();
    let confirming = pending_delete.is_some() && pending_delete == selected_profile;
    let delete_label = if confirming {
        "Confirm delete"
    } else {
        "Delete"
    };

    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(action_button("Connect", has_selection, cx))
                .child(toolbar_button(
                    "New",
                    true,
                    false,
                    NexDeskApp::open_editor_new,
                    cx,
                ))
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
                    delete_label,
                    has_selection,
                    confirming,
                    NexDeskApp::delete_selected,
                    cx,
                )),
        )
        .child(div().text_sm().text_color(muted()).child(
            "Double-click a connection to open it. Passwords are never stored in .rdp files.",
        ))
        .child(grid)
}

fn rgb_blue_dark() -> gpui::Rgba {
    blue_dark()
}
