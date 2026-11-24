//! Shared UI primitives used across all screens.
//!
//! These components depend only on `theme` colors and GPUI primitives — never on
//! `NexDeskApp` directly.  Components that need `Context<NexDeskApp>` stay in
//! `app.rs` so the primitives module stays decoupled.

use gpui::{div, px, App, ClickEvent, FontWeight, IntoElement, SharedString, Window};

use crate::theme::*;

// Re-export for convenience
use gpui::prelude::*;

/// Vector icon from `assets/icons`, tinted with `color`.
pub fn ico(name: &str, icon_size: f32, color: gpui::Rgba) -> impl IntoElement {
    gpui::svg()
        .path(SharedString::from(format!("icons/{name}.svg")))
        .size(px(icon_size))
        .flex_none()
        .text_color(color)
}

/// Dim text color helper.
pub fn rgb_dim() -> gpui::Rgba {
    dim()
}

/// Rounded icon tile used in card headers.
pub fn icon_tile(name: &'static str, tint: gpui::Rgba) -> impl IntoElement {
    div()
        .flex_none()
        .size(px(34.))
        .rounded(px(10.))
        .bg(icon_bg())
        .flex()
        .items_center()
        .justify_center()
        .child(ico(name, 18., tint))
}

/// Small status pill: coloured dot and a word.
pub fn status_pill(on: bool, on_text: &'static str, off_text: &'static str) -> impl IntoElement {
    let c = if on { ok() } else { dim() };
    div()
        .flex_none()
        .h(px(24.))
        .px_2()
        .gap_1()
        .flex()
        .items_center()
        .rounded(px(12.))
        .bg(panel_2())
        .text_xs()
        .text_color(if on { text() } else { muted() })
        .child(div().size(px(7.)).rounded(px(4.)).bg(c))
        .child(if on { on_text } else { off_text })
}

/// Empty state placeholder card.
pub fn empty_card(msg: &'static str) -> impl IntoElement {
    div()
        .w_full()
        .p_8()
        .rounded(px(12.))
        .bg(panel())
        .text_color(muted())
        .flex()
        .justify_center()
        .child(msg)
}

/// Small pill button with a runtime id and an arbitrary click handler.
pub fn toolbar_button_dyn(
    id: String,
    label: &'static str,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(SharedString::from(id))
        .flex_none()
        .px_3()
        .h(px(30.))
        .flex()
        .items_center()
        .rounded(px(8.))
        .text_sm()
        .bg(panel_2())
        .text_color(if enabled { text() } else { muted() })
        .when(enabled, |d| {
            d.cursor_pointer()
                .hover(|s| s.bg(hover()))
                .on_click(on_click)
        })
        .child(label)
}

/// Primary (accent) or quiet button with an icon in front of the label.
pub fn icon_button(
    id: &str,
    icon: &'static str,
    label: &'static str,
    primary: bool,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let fg = if !enabled {
        dim()
    } else if primary {
        on_accent()
    } else {
        text()
    };
    div()
        .id(SharedString::from(id.to_string()))
        .flex_none()
        .h(px(34.))
        .px_3()
        .gap_2()
        .flex()
        .items_center()
        .rounded(px(9.))
        .text_sm()
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .bg(if primary && enabled {
            accent()
        } else {
            panel_2()
        })
        .when(enabled, |d| {
            d.cursor_pointer()
                .hover(|s| s.bg(if primary { accent_hover() } else { hover() }))
                .on_click(on_click)
        })
        .child(ico(icon, 16., fg))
        .child(label)
}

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

/// Preference row: title, description, and a control element.
pub fn pref_row(
    title: &'static str,
    desc: &'static str,
    control: impl IntoElement,
) -> impl IntoElement {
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
