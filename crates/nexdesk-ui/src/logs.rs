//! Logs screen: connection, file, alarm, and console log tables.

use gpui::{div, px, Context, FontWeight, IntoElement};

use crate::{app::NexDeskApp, navigation::Screen, primitives::toolbar_button_dyn, theme::*};
use gpui::prelude::*;
use nexdesk_core::logs::{self, Kind as LogKind, Level as LogLevel};

fn col_width(kind: LogKind, i: usize) -> Option<f32> {
    // None = takes the remaining width
    match (kind, i) {
        (LogKind::Connection, 0) => Some(110.),
        (LogKind::Connection, 1) => Some(170.),
        (LogKind::Connection, 2) => Some(190.),
        (LogKind::Connection, 3) => Some(110.),
        (LogKind::File, 0) => Some(240.),
        (LogKind::File, 1) => Some(60.),
        (LogKind::File, 2) => Some(80.),
        (LogKind::File, 3) => Some(220.),
        (LogKind::Alarm, 0) => Some(360.),
        (LogKind::Alarm, 1) => Some(200.),
        (LogKind::Console, 0) => Some(100.),
        _ => None,
    }
}

pub fn logs_view(
    kind: LogKind,
    entries: &[logs::Entry],
    filter: &str,
    confirm_clear: bool,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let cols = kind.columns();
    let cell = |i: usize, content: String, color: gpui::Rgba| {
        let d = div().text_xs().text_color(color).overflow_hidden().px_1();
        match col_width(kind, i) {
            Some(w) => d.w(px(w)).flex_none().child(content),
            None => d.flex_1().child(content),
        }
    };

    let mut head = div()
        .h(px(30.))
        .px_3()
        .flex()
        .items_center()
        .text_xs()
        .text_color(muted())
        .font_weight(FontWeight::SEMIBOLD);
    head = head.child(div().w(px(150.)).flex_none().px_1().child("Time"));
    for (i, c) in cols.iter().enumerate() {
        let d = div().px_1().overflow_hidden();
        head = head.child(match col_width(kind, i) {
            Some(w) => d.w(px(w)).flex_none().child(*c),
            None => d.flex_1().child(*c),
        });
    }

    let mut body = div()
        .flex()
        .flex_col()
        .rounded(px(12.))
        .bg(panel())
        .overflow_hidden();
    body = body.child(head).child(div().h(px(1.)).bg(border()));
    let mut shown = 0;
    for e in entries {
        if !filter.is_empty() && !e.fields.iter().any(|f| f.to_lowercase().contains(filter)) {
            continue;
        }
        shown += 1;
        let (color, tint) = match e.level {
            LogLevel::Error => (danger(), gpui::rgba(0xff7b6318)),
            LogLevel::Warn => (warn(), gpui::rgba(0xf5c21112)),
            LogLevel::Info => (text(), gpui::rgba(0x00000000)),
        };
        let mut row = div()
            .min_h(px(28.))
            .px_3()
            .py_1()
            .flex()
            .items_start()
            .bg(tint)
            .hover(|s| s.bg(row_hover()))
            .child(cell_time(logs::format_time(e.ts_ms)));
        for i in 0..cols.len() {
            let v = e.fields.get(i).cloned().unwrap_or_default();
            let mut c = cell(i, v, if i == 0 { color } else { text() });
            if kind == LogKind::Console && i == 1 {
                c = c.font_family("Monospace");
            }
            row = row.child(c);
        }
        body = body.child(row);
    }
    if shown == 0 {
        body = body.child(div().p_8().flex().justify_center().text_sm().text_color(muted()).child(match kind {
            LogKind::Connection => "No connection events yet.",
            LogKind::File => "No file transfers yet. Copy files between this computer and a remote desktop.",
            LogKind::Alarm => "No alarms. Certificate and security events appear here.",
            LogKind::Console => "No console output yet.",
        }));
    }

    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(toolbar_button_dyn(
                    "logs-refresh".into(),
                    "Refresh",
                    true,
                    cx.listener(|this, _e, _w, cx| {
                        this.refresh_logs();
                        cx.notify();
                    }),
                ))
                .child(toolbar_button_dyn(
                    "logs-clear".into(),
                    if confirm_clear { "Confirm clear" } else { "Clear" },
                    true,
                    cx.listener(move |this, _e, _w, cx| {
                        if let Screen::Logs(k) = this.nav.screen {
                            if this.confirm_clear {
                                logs::clear(k);
                                this.confirm_clear = false;
                                this.state.status = format!("{} log cleared.", k.label());
                            } else {
                                this.confirm_clear = true;
                            }
                            this.refresh_logs();
                        }
                        cx.notify();
                    }),
                ))
                .child(div().ml_2().text_xs().text_color(muted()).child(format!("{shown} entries (newest first, last 500). Passwords and file contents are never logged."))),
        )
        .child(body)
}

fn cell_time(t: String) -> impl IntoElement {
    div()
        .w(px(150.))
        .flex_none()
        .px_1()
        .text_xs()
        .text_color(muted())
        .child(t)
}
