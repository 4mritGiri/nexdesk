//! Status feedback: pills, badges and empty states.

use gpui::{div, prelude::*, px, FontWeight, IntoElement, Rgba};

use crate::theme::*;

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

/// Colour family of a [`badge`].
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Neutral,
    Accent,
    Ok,
    Warn,
    Danger,
}

impl Tone {
    /// Foreground colour of the tone.
    pub fn fg(self) -> Rgba {
        match self {
            Tone::Neutral => muted(),
            Tone::Accent => accent(),
            Tone::Ok => ok(),
            Tone::Warn => warn(),
            Tone::Danger => danger(),
        }
    }

    /// Soft tinted background of the tone.
    pub fn bg(self) -> Rgba {
        match self {
            Tone::Neutral => panel_2(),
            Tone::Accent => accent_soft(),
            Tone::Ok => ok_soft(),
            Tone::Warn => warn_soft(),
            Tone::Danger => danger_soft(),
        }
    }
}

/// Small rounded label such as `RDP`, `Production` or `Online`.
pub fn badge(label: impl Into<gpui::SharedString>, tone: Tone) -> impl IntoElement {
    div()
        .flex_none()
        .px_2()
        .h(px(20.))
        .flex()
        .items_center()
        .rounded(px(6.))
        .bg(tone.bg())
        .text_color(tone.fg())
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .child(label.into())
}

/// Dot plus label, e.g. the `Online` indicator in tables.
pub fn status_dot(label: impl Into<gpui::SharedString>, tone: Tone) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap_2()
        .text_xs()
        .text_color(tone.fg())
        .child(div().size(px(7.)).rounded(px(4.)).bg(tone.fg()))
        .child(label.into())
}
