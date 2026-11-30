//! Header bar: traffic lights, sidebar toggle, back/forward, breadcrumb, search,
//! view mode toggle, and more-actions menu.

use gpui::{
    div, px, Context, Entity, FontWeight, IntoElement, MouseButton, Window, WindowControlArea,
};

use crate::{
    app::{NexDeskApp, TextInput},
    components::ico,
    theme::*,
};
use gpui::prelude::*;

/// macOS-style traffic light dot.
pub fn dot(
    id: &'static str,
    color: gpui::Rgba,
    cx: &mut Context<NexDeskApp>,
    action: fn(&mut Window),
) -> impl IntoElement {
    div()
        .id(id)
        .size(px(14.))
        .rounded_full()
        .bg(color)
        .cursor_pointer()
        .opacity(0.92)
        .hover(|s| s.opacity(1.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |this, _e, window, _cx| {
            // The close dot removes the window without asking `on_window_should_close`.
            this.save_window_size();
            action(window)
        }))
}

/// The close dot of a popup.
pub fn popup_close(
    id: &'static str,
    cx: &mut Context<NexDeskApp>,
    on_close: impl Fn(&mut NexDeskApp, &mut Window, &mut Context<NexDeskApp>) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .flex_none()
        .size(px(14.))
        .rounded_full()
        .bg(dot_close())
        .cursor_pointer()
        .opacity(0.92)
        .hover(|s| s.opacity(1.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |this, _e, w, cx| on_close(this, w, cx)))
}

/// Round-rect icon button used in the header.
pub fn hbtn(
    id: &'static str,
    glyph: &'static str,
    enabled: bool,
    active: bool,
    cx: &mut Context<NexDeskApp>,
    action: fn(&mut NexDeskApp, &mut Window, &mut Context<NexDeskApp>),
) -> impl IntoElement {
    div()
        .id(id)
        .w(px(34.))
        .h(px(30.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(8.))
        .bg(if active { panel_2() } else { panel() })
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .when(enabled, |d| {
            d.cursor_pointer()
                .hover(|s| s.bg(hover()))
                .on_click(cx.listener(move |this, _e, window, cx| action(this, window, cx)))
        })
        .child(ico(
            glyph,
            18.,
            if !enabled {
                dim()
            } else if active {
                accent_hover()
            } else {
                icon()
            },
        ))
}

/// State passed to the header render function.
pub struct HeaderState {
    pub title: &'static str,
    pub can_back: bool,
    pub can_forward: bool,
    pub sidebar_collapsed: bool,
    pub grid_view: bool,
    pub search_open: bool,
    pub search_input: Entity<TextInput>,
    pub on_connections: bool,
    pub searchable: bool,
    pub menu_open: bool,
    pub sort_open: bool,
    pub quick_open: bool,
    /// This screen has a list the header sort button can order.
    pub sortable: bool,
    /// The user picked an order for this screen's list.
    pub sorted: bool,
    /// Selected connection: (name, strict security).
    pub selected: Option<(String, bool)>,
}

/// Render the top header bar.
pub fn header_view(h: HeaderState, client: bool, cx: &mut Context<NexDeskApp>) -> impl IntoElement {
    let centre = div()
        .id("header-search-pill")
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .h(px(32.))
        .px_4()
        .rounded_full()
        .bg(if h.search_open { input_bg() } else { panel_2() })
        .border_1()
        .border_color(if h.search_open { accent() } else { border() })
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .text_sm()
        .when(h.searchable && !h.search_open, |d| {
            d.cursor_pointer()
                .hover(|s| s.border_color(border_strong()))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|this, _e, w, cx| this.toggle_search(w, cx)))
        })
        .when(h.search_open, |d| {
            d.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        })
        .child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap_2()
                .child(div().size(px(7.)).rounded_full().bg(accent()))
                .child(div().text_color(muted()).child("NexDesk"))
                .child(div().text_color(dim()).child("/"))
                .child(div().font_weight(FontWeight::SEMIBOLD).child(h.title)),
        )
        .when(h.searchable, |d| {
            d.child(div().w(px(1.)).h(px(14.)).bg(border()))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_xs()
                        .text_color(dim())
                        .child(ico(
                            "search",
                            13.,
                            if h.search_open { accent() } else { dim() },
                        ))
                        .when(h.search_open, |d| {
                            d.child(div().flex_1().min_w_0().child(h.search_input.clone()))
                        })
                        .when(!h.search_open, |d| {
                            d.child(
                                div()
                                    .truncate()
                                    .child("Filter hosts, IPs, endpoints, or audit logs..."),
                            )
                        }),
                )
                .child(
                    div()
                        .id("header-k-badge")
                        .flex_none()
                        .px(px(6.))
                        .h(px(20.))
                        .rounded(px(5.))
                        .bg(panel())
                        .border_1()
                        .border_color(border())
                        .flex()
                        .items_center()
                        .text_xs()
                        .text_color(muted())
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(|this, _e, w, cx| {
                            this.toggle_command_palette(w, cx);
                        }))
                        .child("⌘K"),
                )
        })
        .into_any_element();

    div()
        .id("header")
        .h(px(52.))
        .w_full()
        .flex_none()
        .bg(panel())
        .flex()
        .items_center()
        .gap_3()
        .px_4()
        .window_control_area(WindowControlArea::Drag)
        .on_mouse_down(MouseButton::Left, |e, window, _| {
            if e.click_count == 2 {
                window.zoom_window();
            } else {
                window.start_window_move();
            }
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .mr_1()
                .when(client, |d| {
                    d.child(dot("dot-close", dot_close(), cx, |w| w.remove_window()))
                        .child(dot("dot-min", dot_min(), cx, |w| w.minimize_window()))
                        .child(dot("dot-max", dot_max(), cx, |w| w.zoom_window()))
                }),
        )
        .child(hbtn(
            "h-sidebar",
            "sidebar",
            true,
            !h.sidebar_collapsed,
            cx,
            |this, _w, cx| {
                let v = !this.sidebar_collapsed;
                this.sidebar_collapsed = v;
                this.sidebar_hover = None;
                this.update_settings(cx, |s| s.sidebar_collapsed = v);
            },
        ))
        .child(
            div()
                .flex()
                .rounded(px(9.))
                .bg(panel())
                .child(hbtn(
                    "h-back",
                    "back",
                    h.can_back,
                    false,
                    cx,
                    |this, _w, cx| this.go_back(cx),
                ))
                .child(hbtn(
                    "h-fwd",
                    "forward",
                    h.can_forward,
                    false,
                    cx,
                    |this, _w, cx| this.go_forward(cx),
                )),
        )
        .child(centre)
        .when_some(h.selected.clone(), |d, (name, strict)| {
            let tint = if strict { ok() } else { muted() };
            d.child(
                div()
                    .flex_none()
                    .max_w(px(180.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .px(px(12.))
                    .h(px(30.))
                    .rounded(px(9.))
                    .bg(panel_2())
                    .border_1()
                    .border_color(border())
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(text())
                    .child(ico("shield", 14., tint))
                    .child(div().truncate().child(name)),
            )
        })
        .child(
            div()
                .flex_none()
                .flex()
                .p(px(2.))
                .rounded(px(9.))
                .bg(panel_2())
                .border_1()
                .border_color(border())
                .child(hbtn(
                    "h-grid",
                    "grid",
                    h.on_connections,
                    h.on_connections && h.grid_view,
                    cx,
                    |this, _w, cx| {
                        this.grid_view = true;
                        this.update_settings(cx, |s| s.grid_view = true);
                    },
                ))
                .child(hbtn(
                    "h-list",
                    "list",
                    h.on_connections,
                    h.on_connections && !h.grid_view,
                    cx,
                    |this, _w, cx| {
                        this.grid_view = false;
                        this.update_settings(cx, |s| s.grid_view = false);
                    },
                )),
        )
        .child(hbtn(
            "h-quick",
            "zap",
            true,
            h.quick_open,
            cx,
            |this, window, cx| this.toggle_quick(window, cx),
        ))
        .child(hbtn(
            "h-sort",
            "sort",
            h.sortable,
            h.sort_open || (h.sortable && h.sorted),
            cx,
            |this, _w, cx| {
                this.sort_menu_open = !this.sort_menu_open;
                this.menu_open = false;
                this.quick_open = false;
                cx.notify();
            },
        ))
        .child(hbtn(
            "h-menu",
            "menu",
            true,
            h.menu_open,
            cx,
            |this, _w, cx| {
                this.menu_open = !this.menu_open;
                this.sort_menu_open = false;
                this.quick_open = false;
                cx.notify();
            },
        ))
}
