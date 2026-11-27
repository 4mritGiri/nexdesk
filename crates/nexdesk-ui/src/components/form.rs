//! Reusable form modal primitives for New / Edit dialogs.

use gpui::{
    div, prelude::*, px, AnyElement, ClickEvent, Context, FontWeight, IntoElement, SharedString,
    Window,
};

use super::{button::Button, icon::ico, layout::info_hint};
use crate::{app::NexDeskApp, theme::*};

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static>;

/// Clean modal card with header (icon + title + close X), body, and footer.
pub fn form_modal(
    id: impl Into<SharedString>,
    width: f32,
    icon: &'static str,
    title: impl Into<SharedString>,
    on_close: ClickHandler,
    body: impl IntoElement,
    footer: impl IntoElement,
) -> impl IntoElement {
    let id = id.into();
    let close_id = SharedString::from(format!("{id}-close"));
    div()
        .id(id)
        .w(px(width))
        .max_w(px(width))
        .rounded(px(16.))
        .bg(panel())
        .border_1()
        .border_color(border_strong())
        .shadow_lg()
        .flex()
        .flex_col()
        .child(
            div()
                .h(px(50.))
                .px_5()
                .border_b_1()
                .border_color(border())
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2p5()
                        .child(ico(icon, 16., accent()))
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(text())
                                .child(title.into()),
                        ),
                )
                .child(
                    div()
                        .id(close_id)
                        .size(px(28.))
                        .rounded(px(6.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(hover()))
                        .on_click(move |e, w, cx| on_close(e, w, cx))
                        .child(ico("close", 14., muted())),
                ),
        )
        .child(div().p_5().flex().flex_col().gap_4().child(body))
        .child(
            div()
                .px_5()
                .pb_5()
                .flex()
                .items_center()
                .justify_end()
                .gap_2()
                .child(footer),
        )
}

/// Horizontal row of form fields that wraps on narrow viewports.
pub fn form_row() -> gpui::Div {
    div().w_full().flex().flex_wrap().gap_3()
}

/// Vertical labeled input field (`flex_1` so fields share a `form_row` evenly).
pub fn form_field(label: impl Into<SharedString>, input: impl IntoElement) -> gpui::Div {
    div()
        .flex_1()
        .min_w(px(140.))
        .flex()
        .flex_col()
        .gap_1p5()
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(muted())
                .child(label.into()),
        )
        .child(
            div()
                .w_full()
                .h(px(36.))
                .px_3()
                .py(px(5.))
                .rounded(px(8.))
                .bg(input_bg())
                .border_1()
                .border_color(border())
                .overflow_hidden()
                .child(input),
        )
}

/// Vertical labeled dropdown selector with floating option list when `open`.
pub fn form_select(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    value: impl Into<SharedString>,
    open: bool,
    on_toggle: ClickHandler,
    menu_items: Vec<AnyElement>,
) -> gpui::Div {
    let id = id.into();
    div()
        .flex_1()
        .min_w(px(110.))
        .relative()
        .flex()
        .flex_col()
        .gap_1p5()
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(muted())
                .child(label.into()),
        )
        .child(
            div()
                .id(id)
                .h(px(36.))
                .px_3()
                .rounded(px(8.))
                .bg(input_bg())
                .border_1()
                .border_color(if open { accent() } else { border() })
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .cursor_pointer()
                .hover(|s| s.border_color(border_strong()))
                .on_click(move |e, w, cx| on_toggle(e, w, cx))
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(text())
                        .truncate()
                        .child(value.into()),
                )
                .child(ico("chevron-down", 12., muted())),
        )
        .when(open, |d| {
            d.child(
                gpui::deferred(
                    div()
                        .absolute()
                        .top(px(62.))
                        .left_0()
                        .right_0()
                        .py_1()
                        .rounded(px(8.))
                        .bg(popover())
                        .border_1()
                        .border_color(border_strong())
                        .shadow_lg()
                        .occlude()
                        .flex()
                        .flex_col()
                        .children(menu_items),
                )
                .with_priority(10),
            )
        })
}

/// Single option row inside `form_select`.
pub fn form_select_option(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    selected: bool,
    on_click: ClickHandler,
) -> AnyElement {
    div()
        .id(id.into())
        .h(px(30.))
        .px_3()
        .flex()
        .items_center()
        .justify_between()
        .text_xs()
        .text_color(if selected { accent() } else { text() })
        .font_weight(if selected {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::NORMAL
        })
        .cursor_pointer()
        .hover(|s| s.bg(row_hover()))
        .on_click(move |e, w, cx| on_click(e, w, cx))
        .child(label.into())
        .when(selected, |d| d.child(ico("check", 12., accent())))
        .into_any_element()
}

/// Styled checkbox row with blue check square.
pub fn form_checkbox(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    checked: bool,
    on_click: ClickHandler,
) -> impl IntoElement {
    div()
        .id(id.into())
        .flex()
        .items_center()
        .gap_2()
        .cursor_pointer()
        .on_click(move |e, w, cx| on_click(e, w, cx))
        .child(
            div()
                .flex_none()
                .size(px(16.))
                .rounded(px(4.))
                .flex()
                .items_center()
                .justify_center()
                .when(checked, |d| {
                    d.bg(accent()).child(ico("check", 11., on_accent()))
                })
                .when(!checked, |d| {
                    d.bg(input_bg()).border_1().border_color(border_strong())
                }),
        )
        .child(div().text_xs().text_color(text()).child(label.into()))
}

/// Inline validation error banner for form modals.
pub fn form_error(msg: impl Into<SharedString>) -> impl IntoElement {
    div()
        .px_3()
        .py_2()
        .rounded(px(8.))
        .bg(danger().opacity(0.12))
        .border_1()
        .border_color(danger().opacity(0.35))
        .text_xs()
        .text_color(danger())
        .child(msg.into())
}

/// Standard Cancel + Primary submit footer for form modals.
pub fn form_footer(
    id_prefix: &'static str,
    save_label: impl Into<SharedString>,
    on_cancel: impl Fn(&mut NexDeskApp, &mut Window, &mut Context<NexDeskApp>) + 'static,
    on_save: impl Fn(&mut NexDeskApp, &mut Window, &mut Context<NexDeskApp>) + 'static,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            Button::new(SharedString::from(format!("{id_prefix}-cancel")), "Cancel")
                .height(34.)
                .on_click(cx.listener(move |this, _e, w, cx| on_cancel(this, w, cx))),
        )
        .child(
            Button::new(
                SharedString::from(format!("{id_prefix}-save")),
                save_label.into(),
            )
            .primary()
            .height(34.)
            .on_click(cx.listener(move |this, _e, w, cx| on_save(this, w, cx))),
        )
}

// ----------------------------------------------------------------------------
// Rich variants: icon tile header, icon + info labels, icon inputs, panels.
// ----------------------------------------------------------------------------

/// Modal with an icon tile, title and subtitle in the header, a divider above the footer.
#[allow(clippy::too_many_arguments)]
pub fn form_modal_titled(
    id: impl Into<SharedString>,
    width: f32,
    icon: &'static str,
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
    on_close: ClickHandler,
    body: impl IntoElement,
    footer: impl IntoElement,
) -> impl IntoElement {
    let id = id.into();
    let close_id = SharedString::from(format!("{id}-close"));
    div()
        .id(id)
        .w(px(width))
        .max_w(px(width))
        .rounded(px(16.))
        .bg(panel())
        .border_1()
        .border_color(border_strong())
        .shadow_lg()
        .flex()
        .flex_col()
        .child(
            div()
                .px_5()
                .py_4()
                .border_b_1()
                .border_color(border())
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .flex_none()
                        .size(px(38.))
                        .rounded(px(11.))
                        .bg(accent_soft())
                        .border_1()
                        .border_color(border_strong())
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(ico(icon, 18., accent())),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::BOLD)
                                .text_color(text())
                                .truncate()
                                .child(title.into()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted())
                                .truncate()
                                .child(subtitle.into()),
                        ),
                )
                .child(
                    div()
                        .id(close_id)
                        .flex_none()
                        .size(px(28.))
                        .rounded(px(8.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(hover()))
                        .on_click(move |e, w, cx| on_close(e, w, cx))
                        .child(ico("close", 14., muted())),
                ),
        )
        .child(div().p_5().flex().flex_col().gap_4().child(body))
        .child(div().mx_5().h(px(1.)).bg(border()))
        .child(
            div()
                .px_5()
                .py_4()
                .flex()
                .items_center()
                .justify_end()
                .gap_2()
                .child(footer),
        )
}

/// Bordered, slightly raised group of related controls.
pub fn form_panel() -> gpui::Div {
    div()
        .w_full()
        .p_3p5()
        .rounded(px(12.))
        .bg(surface())
        .border_1()
        .border_color(border())
        .flex()
        .flex_col()
        .gap_3p5()
}

/// Field label: tinted icon, name, optional muted suffix and an info icon with a hover hint.
fn rich_label(
    icon: &'static str,
    tint: gpui::Rgba,
    label: impl Into<SharedString>,
    suffix: Option<&'static str>,
    hint_id: impl Into<SharedString>,
    hint: impl Into<SharedString>,
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap_1p5()
        .child(ico(icon, 14., tint))
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(text())
                .child(label.into()),
        )
        .when_some(suffix, |d, s| {
            d.child(div().text_xs().text_color(dim()).child(s))
        })
        .child(info_hint(hint_id, hint))
}

/// Labeled text field whose input has a leading icon (`flex_1`, shares a `form_row` evenly).
#[allow(clippy::too_many_arguments)]
pub fn form_icon_field(
    id: &'static str,
    label_icon: &'static str,
    tint: gpui::Rgba,
    label: impl Into<SharedString>,
    suffix: Option<&'static str>,
    hint: impl Into<SharedString>,
    input_icon: &'static str,
    input: impl IntoElement,
) -> gpui::Div {
    div()
        .flex_1()
        .min_w(px(180.))
        .flex()
        .flex_col()
        .gap_1p5()
        .child(rich_label(
            label_icon,
            tint,
            label,
            suffix,
            SharedString::from(format!("{id}-hint")),
            hint,
        ))
        .child(
            div()
                .w_full()
                .h(px(40.))
                .px_3()
                .rounded(px(10.))
                .bg(input_bg())
                .border_1()
                .border_color(border())
                .overflow_hidden()
                .flex()
                .items_center()
                .gap_2()
                .child(ico(input_icon, 15., dim()))
                .child(div().flex_1().min_w_0().child(input)),
        )
}

/// Labeled dropdown with an icon + info label; the floating list opens when `open`.
#[allow(clippy::too_many_arguments)]
pub fn form_icon_select(
    id: impl Into<SharedString>,
    label_icon: &'static str,
    tint: gpui::Rgba,
    label: impl Into<SharedString>,
    hint: impl Into<SharedString>,
    value: impl Into<SharedString>,
    open: bool,
    on_toggle: ClickHandler,
    menu_items: Vec<AnyElement>,
) -> gpui::Div {
    let id = id.into();
    div()
        .flex_1()
        .min_w(px(120.))
        .relative()
        .flex()
        .flex_col()
        .gap_1p5()
        .child(rich_label(
            label_icon,
            tint,
            label,
            None,
            SharedString::from(format!("{id}-hint")),
            hint,
        ))
        .child(
            div()
                .id(id)
                .h(px(40.))
                .px_3()
                .rounded(px(10.))
                .bg(input_bg())
                .border_1()
                .border_color(if open { accent() } else { border() })
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .cursor_pointer()
                .hover(|s| s.border_color(border_strong()))
                .on_click(move |e, w, cx| on_toggle(e, w, cx))
                .child(
                    div()
                        .text_sm()
                        .text_color(text())
                        .truncate()
                        .child(value.into()),
                )
                .child(ico("chevron-down", 12., muted())),
        )
        .when(open, |d| {
            d.child(
                gpui::deferred(
                    div()
                        .absolute()
                        .top(px(70.))
                        .left_0()
                        .right_0()
                        .py_1()
                        .rounded(px(8.))
                        .bg(popover())
                        .border_1()
                        .border_color(border_strong())
                        .shadow_lg()
                        .occlude()
                        .flex()
                        .flex_col()
                        .children(menu_items),
                )
                .with_priority(10),
            )
        })
}

/// Checkbox row with a leading tinted icon and an info hint.
#[allow(clippy::too_many_arguments)]
pub fn form_icon_checkbox(
    id: &'static str,
    icon: &'static str,
    tint: gpui::Rgba,
    label: impl Into<SharedString>,
    hint: impl Into<SharedString>,
    checked: bool,
    enabled: bool,
    on_click: ClickHandler,
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap_1p5()
        .child(
            div()
                .id(id)
                .flex()
                .items_center()
                .gap_2()
                .when(enabled, |d| {
                    d.cursor_pointer()
                        .on_click(move |e, w, cx| on_click(e, w, cx))
                })
                .child(
                    div()
                        .flex_none()
                        .size(px(16.))
                        .rounded(px(4.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(checked, |d| {
                            d.bg(if enabled { accent() } else { dim() }).child(ico(
                                "check",
                                11.,
                                on_accent(),
                            ))
                        })
                        .when(!checked, |d| {
                            d.bg(input_bg()).border_1().border_color(border_strong())
                        }),
                )
                .child(ico(icon, 14., if enabled { tint } else { dim() }))
                .child(
                    div()
                        .text_xs()
                        .text_color(if enabled { text() } else { muted() })
                        .child(label.into()),
                ),
        )
        .child(info_hint(SharedString::from(format!("{id}-hint")), hint))
}
