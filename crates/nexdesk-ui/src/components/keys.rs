//! Keyboard shortcut rendering.

use gpui::{div, prelude::*, px, FontWeight, IntoElement};

use crate::theme::*;

/// One key as a small raised "keycap".
pub fn keycap(label: &str) -> impl IntoElement {
    div()
        .px_2()
        .h(px(24.))
        .min_w(px(26.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .bg(panel_2())
        .border_1()
        .border_color(border())
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .child(label.to_string())
}

/// "Ctrl+Alt+End" becomes three keycaps joined by "+"; " / " separates alternatives.
pub fn keys(spec: &str) -> gpui::Div {
    let mut row = div().flex().flex_wrap().items_center().gap_1();
    for (n, alt) in spec.split(" / ").enumerate() {
        if n > 0 {
            row = row.child(div().text_xs().text_color(muted()).px_1().child("or"));
        }
        for (i, k) in alt.split('+').enumerate() {
            if i > 0 {
                row = row.child(div().text_xs().text_color(muted()).child("+"));
            }
            row = row.child(keycap(k.trim()));
        }
    }
    row
}
