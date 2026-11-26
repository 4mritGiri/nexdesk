//! Page-level layout pieces shared by every screen: header, card, segmented filter, stat tile.

use std::rc::Rc;

use gpui::{div, prelude::*, px, AnyElement, App, FontWeight, IntoElement, SharedString, Window};

use super::{feedback::Tone, icon::ico};
use crate::theme::*;

/// Title, one-line description and a row of actions on the right.
pub fn page_header(
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
    actions: Vec<AnyElement>,
) -> impl IntoElement {
    div()
        .w_full()
        .flex()
        .items_start()
        .justify_between()
        .gap_4()
        .child(
            div()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_xl()
                        .font_weight(FontWeight::BOLD)
                        .child(title.into()),
                )
                .child(div().text_sm().text_color(muted()).child(subtitle.into())),
        )
        .child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap_2()
                .children(actions),
        )
}

/// Bordered surface that groups related content.
pub fn card() -> gpui::Div {
    div()
        .rounded(px(14.))
        .bg(surface())
        .border_1()
        .border_color(border())
        .overflow_hidden()
}

/// Segmented filter: one option is active, a click reports the index of the clicked option.
pub fn segmented(
    id: &'static str,
    options: &[&'static str],
    active: usize,
    on_select: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let on_select = Rc::new(on_select);
    let mut row = div()
        .flex_none()
        .flex()
        .items_center()
        .gap_1()
        .p(px(3.))
        .rounded(px(10.))
        .bg(panel())
        .border_1()
        .border_color(border());
    for (i, label) in options.iter().enumerate() {
        let on_select = on_select.clone();
        let is_active = i == active;
        row = row.child(
            div()
                .id(SharedString::from(format!("{id}-{i}")))
                .px_3()
                .h(px(26.))
                .flex()
                .items_center()
                .rounded(px(7.))
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .cursor_pointer()
                .text_color(if is_active { on_accent() } else { muted() })
                .bg(if is_active { accent() } else { panel() })
                .when(!is_active, |d| d.hover(|s| s.bg(hover())))
                .on_click(move |_e, window, cx| on_select(i, window, cx))
                .child(*label),
        );
    }
    row
}

/// Metric tile: label, large value, footnote and an icon in the corner.
pub fn stat_card(
    label: &'static str,
    value: impl Into<SharedString>,
    note: impl Into<SharedString>,
    icon: &'static str,
    tone: Tone,
) -> impl IntoElement {
    card()
        .flex_1()
        .min_w(px(200.))
        .p_4()
        .flex()
        .justify_between()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().text_xs().text_color(muted()).child(label))
                .child(
                    div()
                        .text_2xl()
                        .font_weight(FontWeight::BOLD)
                        .child(value.into()),
                )
                .child(div().text_xs().text_color(tone.fg()).child(note.into())),
        )
        .child(
            div()
                .flex_none()
                .size(px(34.))
                .rounded(px(10.))
                .bg(tone.bg())
                .flex()
                .items_center()
                .justify_center()
                .child(ico(icon, 18., tone.fg())),
        )
}
