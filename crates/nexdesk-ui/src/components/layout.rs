//! Page-level layout pieces shared by every screen: header, card, segmented filter, stat tile.

use std::rc::Rc;

use gpui::{
    div, prelude::*, px, AnyElement, AnyView, App, Context, FontWeight, IntoElement, Render, Rgba,
    SharedString, Window,
};

use super::{feedback::Tone, icon::ico};
use crate::theme::*;

struct InfoTooltip(SharedString);

impl Render for InfoTooltip {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(px(340.))
            .px_3()
            .py_2()
            .rounded(px(8.))
            .bg(popover())
            .border_1()
            .border_color(border_strong())
            .shadow_lg()
            .text_xs()
            .text_color(text())
            .child(self.0.clone())
    }
}

struct DotTooltip(SharedString, Rgba);

impl Render for DotTooltip {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(10.))
            .py(px(6.))
            .rounded(px(8.))
            .bg(popover())
            .border_1()
            .border_color(border_strong())
            .shadow_lg()
            .flex()
            .items_center()
            .gap_2()
            .child(div().flex_none().size(px(6.)).rounded_full().bg(self.1))
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(text())
                    .whitespace_nowrap()
                    .child(self.0.clone()),
            )
    }
}

struct NavTooltip {
    icon: &'static str,
    tint: Rgba,
    title: SharedString,
    detail: SharedString,
    chip: Option<(SharedString, Rgba)>,
}

impl Render for NavTooltip {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(px(300.))
            .px_3()
            .py_2p5()
            .rounded(px(12.))
            .bg(popover())
            .border_1()
            .border_color(border_strong())
            .shadow_lg()
            .flex()
            .items_center()
            .gap_3()
            .child(
                div()
                    .flex_none()
                    .size(px(32.))
                    .rounded(px(9.))
                    .bg(icon_bg())
                    .border_1()
                    .border_color(border())
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(ico(self.icon, 16., self.tint)),
            )
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(text())
                                    .child(self.title.clone()),
                            )
                            .when_some(self.chip.clone(), |d, (label, color)| {
                                d.child(
                                    div()
                                        .px_1p5()
                                        .h(px(16.))
                                        .rounded_full()
                                        .bg(panel_2())
                                        .flex()
                                        .items_center()
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(color)
                                        .child(label),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted())
                            .child(self.detail.clone()),
                    ),
            )
    }
}

/// Rich tooltip for the collapsed sidebar: icon tile, title, optional status chip and a one-line hint.
pub fn nav_tooltip(
    icon: &'static str,
    tint: Rgba,
    title: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    chip: Option<(String, Rgba)>,
    cx: &mut App,
) -> AnyView {
    let tip = NavTooltip {
        icon,
        tint,
        title: title.into(),
        detail: detail.into(),
        chip: chip.map(|(t, c)| (SharedString::from(t), c)),
    };
    cx.new(|_| tip).into()
}

/// Build a compact tooltip with a colored indicator dot for sidebar icons.
pub fn dot_tooltip(label: impl Into<SharedString>, color: Rgba, cx: &mut App) -> AnyView {
    let label = label.into();
    cx.new(|_| DotTooltip(label, color)).into()
}

/// Page title with an info icon that reveals `info` on hover.
pub fn title_with_info(
    id: impl Into<SharedString>,
    title: impl Into<SharedString>,
    info: impl Into<SharedString>,
) -> impl IntoElement {
    let info = info.into();
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .text_xl()
                .font_weight(FontWeight::BOLD)
                .child(title.into()),
        )
        .child(
            div()
                .id(id.into())
                .flex_none()
                .size(px(22.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|s| s.bg(hover()))
                .tooltip(move |_w, cx| cx.new(|_| InfoTooltip(info.clone())).into())
                .child(ico("info", 14., muted())),
        )
}

/// Small info icon that reveals `info` on hover (for field labels).
pub fn info_hint(id: impl Into<SharedString>, info: impl Into<SharedString>) -> impl IntoElement {
    let info = info.into();
    div()
        .id(id.into())
        .flex_none()
        .size(px(16.))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(|s| s.bg(hover()))
        .tooltip(move |_w, cx| cx.new(|_| InfoTooltip(info.clone())).into())
        .child(ico("info", 12., dim()))
}

/// Title with hover info icon and a row of actions on the right.
pub fn page_header(
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
    actions: Vec<AnyElement>,
) -> impl IntoElement {
    let title: SharedString = title.into();
    let id = SharedString::from(format!("page-info-{title}"));
    div()
        .w_full()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_4()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .child(title_with_info(id, title, subtitle)),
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
    let labels: Vec<SharedString> = options.iter().map(|o| SharedString::from(*o)).collect();
    segmented_labels(id, labels, active, on_select)
}

/// Like [`segmented`], for options that are only known at run time.
pub fn segmented_labels(
    id: &'static str,
    options: Vec<SharedString>,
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
    for (i, label) in options.into_iter().enumerate() {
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
                .child(label),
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
