//! Logs screen: Connection Audit, File Transfer, Security Alarms, and Diagnostic Console.

use gpui::{
    div, px, AnyElement, Context, CursorStyle, Entity, FontWeight, IntoElement, MouseButton,
};

use crate::{
    app::{NexDeskApp, TextInput},
    components::{badge, card, segmented, title_with_info, toolbar_button_dyn, Button, Tone},
    navigation::Screen,
    theme::*,
};
use gpui::prelude::*;
use nexdesk_core::logs::{self, Kind as LogKind, Level as LogLevel};

/// Page title and description of each log kind.
fn heading(kind: LogKind) -> (&'static str, &'static str) {
    match kind {
        LogKind::Connection => (
            "Connection Audit Logs",
            "Historical session initiation, NLA authentication, and teardown records.",
        ),
        LogKind::File => (
            "File Transfer Logs",
            "Clipboard drive redirection and SFTP payload transfers across active sessions.",
        ),
        LogKind::Alarm => (
            "Security & Telemetry Alarms",
            "Automated intrusion alerts, certificate changes, and network degradation warnings.",
        ),
        LogKind::Console => (
            "Diagnostic Console",
            "Live FreeRDP / TLS handshake stream and interactive diagnostic shell.",
        ),
    }
}

/// Status badge for connection log rows.
fn conn_status_badge(val: &str) -> impl IntoElement {
    let tone = if val.eq_ignore_ascii_case("connected") {
        Tone::Ok
    } else if val.eq_ignore_ascii_case("failed") {
        Tone::Danger
    } else {
        Tone::Neutral
    };
    badge(val.to_string(), tone)
}

/// Connection Audit Logs table view.
fn connection_logs_view(
    entries: &[logs::Entry],
    filter: &str,
    log_filter: usize,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let tabs = ["All", "Connected", "Disconnected", "Failed"];
    let wanted = match log_filter {
        1 => Some("connected"),
        2 => Some("disconnected"),
        3 => Some("failed"),
        _ => None,
    };

    let head = div()
        .h(px(34.))
        .px_4()
        .flex()
        .items_center()
        .text_xs()
        .text_color(muted())
        .font_weight(FontWeight::SEMIBOLD)
        .bg(panel())
        .border_b_1()
        .border_color(border())
        .child(div().w(px(160.)).flex_none().child("TIMESTAMP"))
        .child(div().w(px(75.)).flex_none().child("SESSION"))
        .child(div().flex_1().min_w(px(180.)).child("TARGET HOST"))
        .child(div().w(px(110.)).flex_none().child("USER"))
        .child(div().w(px(90.)).flex_none().child("PROTOCOL"))
        .child(div().w(px(110.)).flex_none().child("STATUS"))
        .child(div().w(px(80.)).flex_none().child("DURATION"));

    let mut body = div().w_full().flex().flex_col().child(head);
    let mut shown = 0usize;

    for e in entries {
        if !filter.is_empty() && !e.fields.iter().any(|f| f.to_lowercase().contains(filter)) {
            continue;
        }
        let status_val = e.fields.get(4).cloned().unwrap_or_else(|| {
            if e.level == LogLevel::Error {
                "Failed".into()
            } else {
                "Connected".into()
            }
        });
        if let Some(w) = wanted {
            if !status_val.eq_ignore_ascii_case(w) {
                continue;
            }
        }
        shown += 1;

        let session_id = e.fields.first().cloned().unwrap_or_default();
        let target = e.fields.get(1).cloned().unwrap_or_default();
        let user = e.fields.get(2).cloned().unwrap_or_default();
        let proto = e.fields.get(3).cloned().unwrap_or_else(|| "RDP".into());
        let duration = e.fields.get(5).cloned().unwrap_or_else(|| "—".into());

        body = body.child(
            div()
                .min_h(px(44.))
                .px_4()
                .flex()
                .items_center()
                .border_b_1()
                .border_color(border())
                .hover(|s| s.bg(row_hover()))
                .child(
                    div()
                        .w(px(160.))
                        .flex_none()
                        .text_xs()
                        .text_color(muted())
                        .font_family("Monospace")
                        .child(logs::format_time(e.ts_ms)),
                )
                .child(
                    div()
                        .w(px(75.))
                        .flex_none()
                        .text_xs()
                        .text_color(accent())
                        .font_family("Monospace")
                        .child(if session_id.is_empty() {
                            "—".into()
                        } else {
                            format!("#{session_id}")
                        }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(180.))
                        .text_xs()
                        .text_color(text())
                        .truncate()
                        .child(target),
                )
                .child(
                    div()
                        .w(px(110.))
                        .flex_none()
                        .text_xs()
                        .text_color(muted())
                        .font_family("Monospace")
                        .child(user),
                )
                .child(
                    div()
                        .w(px(90.))
                        .flex_none()
                        .text_xs()
                        .text_color(muted())
                        .child(proto),
                )
                .child(
                    div()
                        .w(px(110.))
                        .flex_none()
                        .child(conn_status_badge(&status_val)),
                )
                .child(
                    div()
                        .w(px(80.))
                        .flex_none()
                        .text_xs()
                        .text_color(muted())
                        .font_family("Monospace")
                        .child(duration),
                ),
        );
    }

    if shown == 0 {
        body = body.child(
            div()
                .p_8()
                .flex()
                .justify_center()
                .text_sm()
                .text_color(muted())
                .child("No connection events match the current filter."),
        );
    }

    let (title, subtitle) = heading(LogKind::Connection);
    let entity = cx.entity();
    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(
            div()
                .w_full()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_4()
                .child(title_with_info("log-file-info", title, subtitle))
                .child(segmented(
                    "log-conn-filter",
                    &tabs,
                    log_filter,
                    move |i, _w, cx| {
                        entity.update(cx, |this, cx| {
                            this.log_filter = i;
                            cx.notify();
                        });
                    },
                )),
        )
        .child(card().w_full().flex().flex_col().child(body))
}

/// File Transfer Logs table view.
fn file_logs_view(
    entries: &[logs::Entry],
    filter: &str,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let head = div()
        .h(px(34.))
        .px_4()
        .flex()
        .items_center()
        .text_xs()
        .text_color(muted())
        .font_weight(FontWeight::SEMIBOLD)
        .bg(panel())
        .border_b_1()
        .border_color(border())
        .child(div().w(px(130.)).flex_none().child("TIME"))
        .child(div().w(px(120.)).flex_none().child("DIRECTION"))
        .child(div().flex_1().min_w(px(180.)).child("FILENAME"))
        .child(div().w(px(90.)).flex_none().child("SIZE"))
        .child(div().w(px(210.)).flex_none().child("TRANSFER ROUTE"))
        .child(div().w(px(100.)).flex_none().child("STATUS"));

    let mut body = div().w_full().flex().flex_col().child(head);
    let mut shown = 0usize;

    for e in entries {
        if !filter.is_empty() && !e.fields.iter().any(|f| f.to_lowercase().contains(filter)) {
            continue;
        }
        shown += 1;
        let filename = e.fields.first().cloned().unwrap_or_default();
        let dir_raw = e.fields.get(1).cloned().unwrap_or_else(|| "Upload".into());
        let is_upload =
            dir_raw.eq_ignore_ascii_case("upload") || dir_raw.eq_ignore_ascii_case("up");
        let size = e.fields.get(2).cloned().unwrap_or_default();
        let route = e.fields.get(3).cloned().unwrap_or_default();
        let status = e.fields.get(4).cloned().unwrap_or_else(|| {
            if e.level == LogLevel::Warn || e.level == LogLevel::Error {
                "Interrupted".into()
            } else {
                "Completed".into()
            }
        });
        let status_color = if status.eq_ignore_ascii_case("completed") {
            ok()
        } else {
            warn()
        };

        body = body.child(
            div()
                .min_h(px(44.))
                .px_4()
                .flex()
                .items_center()
                .border_b_1()
                .border_color(border())
                .hover(|s| s.bg(row_hover()))
                .child(
                    div()
                        .w(px(130.))
                        .flex_none()
                        .text_xs()
                        .text_color(muted())
                        .font_family("Monospace")
                        .child(logs::format_time(e.ts_ms)),
                )
                .child(div().w(px(120.)).flex_none().child(badge(
                    if is_upload {
                        "↗ Upload"
                    } else {
                        "↙ Download"
                    },
                    if is_upload {
                        Tone::Accent
                    } else {
                        Tone::Neutral
                    },
                )))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(180.))
                        .text_xs()
                        .text_color(text())
                        .font_family("Monospace")
                        .truncate()
                        .child(filename),
                )
                .child(
                    div()
                        .w(px(90.))
                        .flex_none()
                        .text_xs()
                        .text_color(muted())
                        .child(size),
                )
                .child(
                    div()
                        .w(px(210.))
                        .flex_none()
                        .text_xs()
                        .text_color(muted())
                        .truncate()
                        .child(route),
                )
                .child(
                    div()
                        .w(px(100.))
                        .flex_none()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(status_color)
                        .child(status),
                ),
        );
    }

    if shown == 0 {
        body = body.child(
            div()
                .p_8()
                .flex()
                .justify_center()
                .text_sm()
                .text_color(muted())
                .child(
                    "No file transfers yet. Copy files between this computer and a remote desktop.",
                ),
        );
    }

    let (title, subtitle) = heading(LogKind::File);
    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(
            div()
                .w_full()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_4()
                .child(title_with_info("log-file-info", title, subtitle))
                .child(
                    Button::new("logs-export-csv", "Export CSV")
                        .icon("copy")
                        .on_click(cx.listener(|this, _e, _w, cx| {
                            let mut csv = String::from("timestamp,filename,direction,size,route\n");
                            for e in &this.log_entries {
                                csv.push_str(&format!(
                                    "{},{}\n",
                                    logs::format_time(e.ts_ms),
                                    e.fields.join(",")
                                ));
                            }
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(csv));
                            this.state.status = "File transfer logs copied as CSV.".into();
                            cx.notify();
                        })),
                ),
        )
        .child(card().w_full().flex().flex_col().child(body))
}

/// Security & Telemetry Alarms card list view.
fn alarm_logs_view(
    entries: &[logs::Entry],
    filter: &str,
    confirm_clear: bool,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let mut cards = div().flex().flex_col().gap_3();
    let mut shown = 0usize;

    for (idx, e) in entries.iter().enumerate() {
        if !filter.is_empty() && !e.fields.iter().any(|f| f.to_lowercase().contains(filter)) {
            continue;
        }
        shown += 1;
        let (level_label, tone, card_bg, card_border) = match e.level {
            LogLevel::Error => ("Critical", Tone::Danger, danger_soft(), danger()),
            LogLevel::Warn => ("Warning", Tone::Warn, warn_soft(), warn()),
            LogLevel::Info => ("Info", Tone::Accent, accent_soft(), accent()),
        };

        let title_text = e
            .fields
            .first()
            .cloned()
            .unwrap_or_else(|| "Security Event".into());
        let source_text = e.fields.get(1).cloned().unwrap_or_default();
        let detail_text = e
            .fields
            .get(2)
            .cloned()
            .unwrap_or_else(|| source_text.clone());
        let alarm_id = format!("ALM-{}", 900 + (entries.len().saturating_sub(idx)));

        cards = cards.child(
            div()
                .w_full()
                .p_4()
                .rounded(px(12.))
                .bg(card_bg)
                .border_1()
                .border_color(card_border)
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(badge(level_label, tone))
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(text())
                                .child(title_text),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted())
                                .font_family("Monospace")
                                .child(alarm_id),
                        )
                        .child(div().flex_1())
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted())
                                .child(logs::format_time(e.ts_ms)),
                        ),
                )
                .when(!detail_text.is_empty(), |d| {
                    d.child(div().text_xs().text_color(text()).child(detail_text))
                })
                .when(!source_text.is_empty(), |d| {
                    d.child(
                        div()
                            .text_xs()
                            .text_color(muted())
                            .font_family("Monospace")
                            .child(format!("Source: {source_text}")),
                    )
                }),
        );
    }

    if shown == 0 {
        cards = cards.child(
            card().p_8().flex().justify_center().child(
                div()
                    .text_sm()
                    .text_color(muted())
                    .child("No active alarms. Certificate and security events appear here."),
            ),
        );
    }

    let (title, subtitle) = heading(LogKind::Alarm);
    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(
            div()
                .w_full()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_4()
                .child(title_with_info("log-file-info", title, subtitle))
                .child(
                    Button::new(
                        "alarm-ack-all",
                        if confirm_clear {
                            "Confirm Acknowledge"
                        } else {
                            "✓ Acknowledge All"
                        },
                    )
                    .on_click(cx.listener(|this, _e, _w, cx| {
                        if this.confirm_clear {
                            logs::clear(LogKind::Alarm);
                            this.confirm_clear = false;
                            this.state.status = "All alarms acknowledged.".into();
                            this.refresh_logs();
                        } else {
                            this.confirm_clear = true;
                        }
                        cx.notify();
                    })),
                ),
        )
        .child(cards)
}

/// Diagnostic Console terminal view with interactive command prompt.
fn console_logs_view(
    entries: &[logs::Entry],
    filter: &str,
    confirm_clear: bool,
    console_input: Entity<TextInput>,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let mut lines = div()
        .id("console-scroll")
        .flex_1()
        .min_h(px(320.))
        .max_h(px(480.))
        .p_4()
        .flex()
        .flex_col()
        .gap_1()
        .overflow_y_scroll();

    let mut shown = 0usize;
    for e in entries.iter().rev() {
        if !filter.is_empty() && !e.fields.iter().any(|f| f.to_lowercase().contains(filter)) {
            continue;
        }
        shown += 1;
        let tag = e.fields.first().cloned().unwrap_or_else(|| "INFO".into());
        let msg = e.fields.get(1).cloned().unwrap_or_default();
        let tag_upper = tag.to_uppercase();
        let tag_color = match tag_upper.as_str() {
            "OK" => ok(),
            "NET" | "AUTH" | "TLS" => accent(),
            "RDP" | "WARN" => warn(),
            "ERR" | "ERROR" => danger(),
            _ => muted(),
        };

        lines = lines.child(
            div()
                .flex()
                .items_start()
                .gap_3()
                .text_xs()
                .font_family("Monospace")
                .child(
                    div()
                        .flex_none()
                        .text_color(dim())
                        .child(format!("[{}]", logs::format_time(e.ts_ms))),
                )
                .child(
                    div()
                        .w(px(56.))
                        .flex_none()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tag_color)
                        .child(format!("[{tag_upper}]")),
                )
                .child(div().flex_1().text_color(text()).child(msg)),
        );
    }

    if shown == 0 {
        lines = lines.child(
            div()
                .text_xs()
                .font_family("Monospace")
                .text_color(muted())
                .child("[INFO] Diagnostic console ready. Type 'help' or click Run Ping Check."),
        );
    }

    let input_handle = console_input.read(cx).focus_handle.clone();
    let prompt_bar = div()
        .px_4()
        .py_2()
        .border_t_1()
        .border_color(border())
        .bg(panel())
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .text_xs()
                .font_family("Monospace")
                .font_weight(FontWeight::BOLD)
                .text_color(accent())
                .child("nexdesk>"),
        )
        .child(
            div()
                .flex_1()
                .h(px(30.))
                .flex()
                .items_center()
                .cursor(CursorStyle::IBeam)
                .on_mouse_down(MouseButton::Left, move |_e, window, cx| {
                    window.focus(&input_handle, cx);
                })
                .child(div().w_full().child(console_input)),
        )
        .child(
            Button::new("console-exec", "Execute")
                .primary()
                .height(28.)
                .on_click(cx.listener(|this, _e, _w, cx| {
                    this.run_console_command(cx);
                })),
        );

    let (title, subtitle) = heading(LogKind::Console);
    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(
            div()
                .w_full()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_4()
                .child(title_with_info("log-file-info", title, subtitle))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(toolbar_button_dyn(
                            "console-ping".into(),
                            "Run Ping Check",
                            true,
                            cx.listener(|this, _e, _w, cx| {
                                logs::console(
                                    LogLevel::Info,
                                    "net",
                                    &format!(
                                        "Probing {} saved host(s)...",
                                        this.state.profiles.len()
                                    ),
                                );
                                this.refresh_logs();
                                cx.notify();
                            }),
                        ))
                        .child(toolbar_button_dyn(
                            "logs-clear".into(),
                            if confirm_clear {
                                "Confirm Clear"
                            } else {
                                "Clear"
                            },
                            true,
                            cx.listener(|this, _e, _w, cx| {
                                if let Screen::Logs(k) = this.nav.screen {
                                    if this.confirm_clear {
                                        logs::clear(k);
                                        this.confirm_clear = false;
                                        this.state.status = "Console log cleared.".into();
                                    } else {
                                        this.confirm_clear = true;
                                    }
                                    this.refresh_logs();
                                }
                                cx.notify();
                            }),
                        )),
                ),
        )
        .child(
            div()
                .w_full()
                .rounded(px(14.))
                .bg(input_bg())
                .border_1()
                .border_color(border())
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(lines)
                .child(prompt_bar),
        )
}

pub fn logs_view(
    kind: LogKind,
    entries: &[logs::Entry],
    filter: &str,
    log_filter: usize,
    confirm_clear: bool,
    console_input: Entity<TextInput>,
    cx: &mut Context<NexDeskApp>,
) -> AnyElement {
    match kind {
        LogKind::Connection => {
            connection_logs_view(entries, filter, log_filter, cx).into_any_element()
        }
        LogKind::File => file_logs_view(entries, filter, cx).into_any_element(),
        LogKind::Alarm => alarm_logs_view(entries, filter, confirm_clear, cx).into_any_element(),
        LogKind::Console => {
            console_logs_view(entries, filter, confirm_clear, console_input, cx).into_any_element()
        }
    }
}
