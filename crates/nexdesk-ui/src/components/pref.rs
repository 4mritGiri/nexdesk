//! Preference rows and grouped cards used by Settings.

use gpui::{div, prelude::*, px, FontWeight, IntoElement};

use crate::theme::*;

/// Preference row: title, description, and a control element.
pub fn pref_row(
    title: &'static str,
    desc: impl Into<gpui::SharedString>,
    control: impl IntoElement,
) -> impl IntoElement {
    let desc: gpui::SharedString = desc.into();
    div()
        .w_full()
        .min_h(px(60.))
        .px_4()
        .py_2()
        .flex()
        .items_center()
        .gap_4()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().text_sm().child(title))
                .child(div().text_xs().text_color(muted()).child(desc)),
        )
        .child(control)
}

/// Card with a title and a list of rows separated by dividers.
pub fn pref_group(title: &'static str, rows: Vec<gpui::AnyElement>) -> impl IntoElement {
    let mut card = div()
        .w_full()
        .rounded(px(12.))
        .bg(panel())
        .overflow_hidden()
        .flex()
        .flex_col();
    let n = rows.len();
    for (i, r) in rows.into_iter().enumerate() {
        card = card.child(r);
        if i + 1 < n {
            card = card.child(div().h(px(1.)).mx_4().bg(border()));
        }
    }
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .px_1()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(muted())
                .child(title),
        )
        .child(card)
}
