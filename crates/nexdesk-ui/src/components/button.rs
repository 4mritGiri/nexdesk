//! The single button implementation. Every other button helper is a thin wrapper around [`Button`].

use gpui::{
    div, prelude::*, px, App, ClickEvent, Context, FontWeight, IntoElement, RenderOnce,
    SharedString, Window,
};

use super::icon::ico;
use crate::{app::NexDeskApp, theme::*};

/// Visual weight of a button.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Variant {
    /// Accent filled: the main action of a view.
    Primary,
    /// Raised neutral: secondary actions.
    Quiet,
    /// Neutral with danger coloured text.
    Danger,
    /// Amber tint with a matching outline, for power actions such as Wake-on-LAN.
    Warn,
}

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

#[derive(IntoElement)]
pub struct Button {
    id: SharedString,
    label: SharedString,
    icon: Option<&'static str>,
    variant: Variant,
    enabled: bool,
    height: f32,
    on_click: Option<ClickHandler>,
}

impl Button {
    pub fn new(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            variant: Variant::Quiet,
            enabled: true,
            height: 34.,
            on_click: None,
        }
    }

    pub fn icon(mut self, name: &'static str) -> Self {
        self.icon = Some(name);
        self
    }

    pub fn variant(mut self, variant: Variant) -> Self {
        self.variant = variant;
        self
    }

    pub fn primary(self) -> Self {
        self.variant(Variant::Primary)
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }

    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(f));
        self
    }
}

impl RenderOnce for Button {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let Button {
            id,
            label,
            icon,
            variant,
            enabled,
            height,
            on_click,
        } = self;
        let fg = match (enabled, variant) {
            (false, _) => dim(),
            (true, Variant::Primary) => on_accent(),
            (true, Variant::Danger) => danger(),
            (true, Variant::Quiet) => text(),
            (true, Variant::Warn) => warn(),
        };
        let bg = match (enabled, variant) {
            (true, Variant::Primary) => accent(),
            (true, Variant::Warn) => warn_soft(),
            _ => panel_2(),
        };
        let hover_bg = match variant {
            Variant::Primary => accent_hover(),
            Variant::Warn => warn_border(),
            _ => hover(),
        };

        div()
            .id(id)
            .flex_none()
            .h(px(height))
            .px_3()
            .gap_2()
            .flex()
            .items_center()
            .rounded(px(9.))
            .text_sm()
            .font_weight(FontWeight::MEDIUM)
            .text_color(fg)
            .bg(bg)
            .when(variant == Variant::Warn, |d| {
                d.border_1().border_color(warn_border())
            })
            .when(enabled, |d| {
                d.cursor_pointer()
                    .hover(|s| s.bg(hover_bg))
                    .when_some(on_click, |d, f| d.on_click(f))
            })
            .when_some(icon, |d, name| d.child(ico(name, 16., fg)))
            .child(label)
    }
}

/// Toolbar button that runs a method of the app.
pub fn toolbar_button(
    label: &'static str,
    enabled: bool,
    destructive: bool,
    action: fn(&mut NexDeskApp, &mut Window, &mut Context<NexDeskApp>),
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let variant = if destructive {
        Variant::Danger
    } else {
        Variant::Quiet
    };
    Button::new(format!("toolbar-{label}"), label)
        .variant(variant)
        .enabled(enabled)
        .on_click(cx.listener(move |this, _e, window, cx| action(this, window, cx)))
}

/// Toolbar button with a runtime id and an arbitrary click handler.
pub fn toolbar_button_dyn(
    id: String,
    label: &'static str,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    Button::new(id, label).enabled(enabled).on_click(on_click)
}

/// Button with an icon in front of the label.
pub fn icon_button(
    id: &str,
    icon: &'static str,
    label: &'static str,
    primary: bool,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let b = Button::new(id.to_string(), label)
        .icon(icon)
        .enabled(enabled)
        .on_click(on_click);
    if primary {
        b.primary()
    } else {
        b
    }
}

/// Primary "Connect" button of the Connections page.
pub fn action_button(
    label: &'static str,
    enabled: bool,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    Button::new(format!("action-{label}"), label)
        .primary()
        .enabled(enabled)
        .on_click(cx.listener(|this, _e, window, cx| this.open_password_dialog(window, cx)))
}
