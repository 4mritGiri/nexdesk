//! Title strip of popup cards.

use gpui::{div, prelude::*, px, FontWeight, IntoElement, SharedString};

use super::icon::ico;
use crate::theme::*;

/// Title bar of a popup card: close dot, optional icon and title on a darker strip that runs edge to
/// edge (the card has 24 px padding, so the bar pulls itself out with negative margins).
pub fn popup_header(
    card_w: f32,
    dot: impl IntoElement,
    icon: Option<&'static str>,
    title: impl Into<SharedString>,
) -> impl IntoElement {
    div()
        .w(px(card_w - 2.))
        .h(px(48.))
        .flex_none()
        .mx(px(-24.))
        .mt(px(-24.))
        .mb(px(4.))
        .px_4()
        .flex()
        .items_center()
        .gap_3()
        .rounded_t(px(15.))
        .bg(sidebar())
        .border_b_1()
        .border_color(border())
        .child(dot)
        .when_some(icon, |d, name| d.child(ico(name, 18., accent_hover())))
        .child(
            div()
                .text_lg()
                .font_weight(FontWeight::BOLD)
                .child(title.into()),
        )
}
