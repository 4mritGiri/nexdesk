//! Logs screen: Connection Audit, File Transfer, Security Alarms, and Diagnostic Console.

use gpui::{
    div, px, AnyElement, Context, CursorStyle, Entity, FontWeight, IntoElement, MouseButton,
    SharedString,
};

use crate::{
    app::{NexDeskApp, TextInput},
    components::{
        badge, card, segmented,
        table::{
            bulk_button, cell_text, data_table, picked, tint_pill, Column, Row, Table, Tables,
        },
        title_with_info, toolbar_button_dyn, Button, Tone,
    },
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

/// Status pill for connection log rows.
fn conn_status_pill(val: &str) -> AnyElement {
    let color = if val.eq_ignore_ascii_case("connected") {
        ok()
    } else if val.eq_ignore_ascii_case("failed") {
        danger()
    } else {
        muted()
    };
    tint_pill(val.to_string(), color)
}

/// Stable selection key of a log entry.
fn entry_key(e: &logs::Entry) -> SharedString {
    SharedString::from(format!("{}|{}", e.ts_ms, e.fields.join("|")))
}

/// "Copy as CSV" bulk button for the ticked log rows (already in display order).
fn copy_csv_button(
    id: &'static str,
    header: &'static str,
    lines: Vec<String>,
    cx: &mut Context<NexDeskApp>,
) -> AnyElement {
    bulk_button(
        id,
        "Copy as CSV",
        "copy",
        false,
        cx.listener(move |this, _e, _w, cx| {
            let mut csv = format!("{header}\n");
            for l in &lines {
                csv.push_str(l);
                csv.push('\n');
            }
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(csv));
            this.state.status = format!("Copied {} log row(s) as CSV.", lines.len());
            cx.notify();
        }),
    )
}

/// Keys of the rows whose status equals `want` (case-insensitive).
fn status_keys<'a, R>(
    list: &'a [R],
    entry: impl Fn(&'a R) -> &'a logs::Entry,
    status: impl Fn(&'a R) -> &'a String,
    want: &str,
) -> Vec<SharedString> {
    list.iter()
        .filter(|r| status(r).eq_ignore_ascii_case(want))
        .map(|r| entry_key(entry(r)))
        .collect()
}

/// Compare two strings as numbers when both parse, otherwise case-insensitively.
fn cmp_loose(a: &str, b: &str) -> std::cmp::Ordering {
    match (a.trim().parse::<f64>(), b.trim().parse::<f64>()) {
        (Ok(x), Ok(y)) => x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal),
        _ => a.to_lowercase().cmp(&b.to_lowercase()),
    }
}

const CONN_TABLE: &str = "log-connection";
static CONN_COLS: [Column; 7] = [
    Column::fixed("time", "TIMESTAMP", 160.),
    Column::fixed("session", "SESSION", 80.),
    Column::flex("target", "TARGET HOST", 180.).grow(2.),
    Column::flex("user", "USER", 110.),
    Column::fixed("proto", "PROTOCOL", 90.),
    Column::fixed("status", "STATUS", 120.),
    Column::fixed("duration", "DURATION", 90.),
];

const FILE_TABLE: &str = "log-file";
static FILE_COLS: [Column; 6] = [
    Column::fixed("time", "TIME", 140.),
    Column::fixed("direction", "DIRECTION", 120.),
    Column::flex("filename", "FILENAME", 180.).grow(2.),
    Column::fixed("size", "SIZE", 90.),
    Column::flex("route", "TRANSFER ROUTE", 200.),
    Column::fixed("status", "STATUS", 110.),
];

/// Connection Audit Logs table view.
fn connection_logs_view(
    entries: &[logs::Entry],
    filter: &str,
    log_filter: usize,
    tables: &Tables,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let tabs = ["All", "Connected", "Disconnected", "Failed"];
    let wanted = match log_filter {
        1 => Some("connected"),
        2 => Some("disconnected"),
        3 => Some("failed"),
        _ => None,
    };

    struct ConnRow<'a> {
        e: &'a logs::Entry,
        session: String,
        target: String,
        user: String,
        proto: String,
        status: String,
        duration: String,
    }
    let mut list: Vec<ConnRow> = Vec::new();
    for e in entries {
        if !filter.is_empty() && !e.fields.iter().any(|f| f.to_lowercase().contains(filter)) {
            continue;
        }
        let status = e.fields.get(4).cloned().unwrap_or_else(|| {
            if e.level == LogLevel::Error {
                "Failed".into()
            } else {
                "Connected".into()
            }
        });
        if let Some(w) = wanted {
            if !status.eq_ignore_ascii_case(w) {
                continue;
            }
        }
        list.push(ConnRow {
            e,
            session: e.fields.first().cloned().unwrap_or_default(),
            target: e.fields.get(1).cloned().unwrap_or_default(),
            user: e.fields.get(2).cloned().unwrap_or_default(),
            proto: e.fields.get(3).cloned().unwrap_or_else(|| "RDP".into()),
            status,
            duration: e.fields.get(5).cloned().unwrap_or_else(|| "—".into()),
        });
    }
    let sort = tables.sort(CONN_TABLE, None);
    if let Some(s) = sort {
        list.sort_by(|a, b| {
            s.apply(match s.col {
                "time" => a.e.ts_ms.cmp(&b.e.ts_ms),
                "session" => cmp_loose(&a.session, &b.session),
                "target" => cmp_loose(&a.target, &b.target),
                "user" => cmp_loose(&a.user, &b.user),
                "proto" => cmp_loose(&a.proto, &b.proto),
                "status" => cmp_loose(&a.status, &b.status),
                "duration" => cmp_loose(&a.duration, &b.duration),
                _ => std::cmp::Ordering::Equal,
            })
        });
    }

    let keys: Vec<SharedString> = list.iter().map(|r| entry_key(r.e)).collect();
    let ticked = picked(tables, CONN_TABLE, &keys);
    let lines: Vec<String> = list
        .iter()
        .filter(|r| ticked.contains(&entry_key(r.e)))
        .map(|r| {
            format!(
                "{},{},{},{},{},{},{}",
                logs::format_time(r.e.ts_ms),
                r.session,
                r.target,
                r.user,
                r.proto,
                r.status,
                r.duration
            )
        })
        .collect();
    let bulk = vec![copy_csv_button(
        "log-conn-bulk-copy",
        "timestamp,session,target,user,protocol,status,duration",
        lines,
        cx,
    )];

    let rows: Vec<Row> = list
        .iter()
        .map(|r| {
            Row::new(
                entry_key(r.e),
                vec![
                    cell_text(logs::format_time(r.e.ts_ms), muted(), true),
                    cell_text(
                        if r.session.is_empty() {
                            "—".to_string()
                        } else {
                            format!("#{}", r.session)
                        },
                        accent(),
                        true,
                    ),
                    cell_text(r.target.clone(), text(), false),
                    cell_text(r.user.clone(), muted(), true),
                    cell_text(r.proto.clone(), muted(), false),
                    conn_status_pill(&r.status),
                    cell_text(r.duration.clone(), muted(), true),
                ],
            )
        })
        .collect();
    let table = data_table(
        Table::new(CONN_TABLE, &CONN_COLS)
            .rows(rows)
            .sort(sort)
            .selectable(bulk)
            .quick_select(
                "Failed",
                status_keys(&list, |r| r.e, |r| &r.status, "failed"),
            )
            .quick_select(
                "Connected",
                status_keys(&list, |r| r.e, |r| &r.status, "connected"),
            )
            .quick_select(
                "Disconnected",
                status_keys(&list, |r| r.e, |r| &r.status, "disconnected"),
            )
            .row_height(48.)
            .empty("No connection events match the current filter."),
        tables,
        cx,
    );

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
        .child(table)
}

/// File Transfer Logs table view.
fn file_logs_view(
    entries: &[logs::Entry],
    filter: &str,
    tables: &Tables,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    struct FileRow<'a> {
        e: &'a logs::Entry,
        filename: String,
        upload: bool,
        size: String,
        route: String,
        status: String,
    }
    let mut list: Vec<FileRow> = Vec::new();
    for e in entries {
        if !filter.is_empty() && !e.fields.iter().any(|f| f.to_lowercase().contains(filter)) {
            continue;
        }
        let dir_raw = e.fields.get(1).cloned().unwrap_or_else(|| "Upload".into());
        list.push(FileRow {
            e,
            filename: e.fields.first().cloned().unwrap_or_default(),
            upload: dir_raw.eq_ignore_ascii_case("upload") || dir_raw.eq_ignore_ascii_case("up"),
            size: e.fields.get(2).cloned().unwrap_or_default(),
            route: e.fields.get(3).cloned().unwrap_or_default(),
            status: e.fields.get(4).cloned().unwrap_or_else(|| {
                if e.level == LogLevel::Warn || e.level == LogLevel::Error {
                    "Interrupted".into()
                } else {
                    "Completed".into()
                }
            }),
        });
    }
    let sort = tables.sort(FILE_TABLE, None);
    if let Some(s) = sort {
        list.sort_by(|a, b| {
            s.apply(match s.col {
                "time" => a.e.ts_ms.cmp(&b.e.ts_ms),
                "direction" => a.upload.cmp(&b.upload),
                "filename" => cmp_loose(&a.filename, &b.filename),
                "size" => cmp_loose(&a.size, &b.size),
                "route" => cmp_loose(&a.route, &b.route),
                "status" => cmp_loose(&a.status, &b.status),
                _ => std::cmp::Ordering::Equal,
            })
        });
    }

    let keys: Vec<SharedString> = list.iter().map(|r| entry_key(r.e)).collect();
    let ticked = picked(tables, FILE_TABLE, &keys);
    let lines: Vec<String> = list
        .iter()
        .filter(|r| ticked.contains(&entry_key(r.e)))
        .map(|r| {
            format!(
                "{},{},{},{},{},{}",
                logs::format_time(r.e.ts_ms),
                r.filename,
                if r.upload { "upload" } else { "download" },
                r.size,
                r.route,
                r.status
            )
        })
        .collect();
    let bulk = vec![copy_csv_button(
        "log-file-bulk-copy",
        "timestamp,filename,direction,size,route,status",
        lines,
        cx,
    )];

    let rows: Vec<Row> = list
        .iter()
        .map(|r| {
            let status_color = if r.status.eq_ignore_ascii_case("completed") {
                ok()
            } else {
                warn()
            };
            Row::new(
                entry_key(r.e),
                vec![
                    cell_text(logs::format_time(r.e.ts_ms), muted(), true),
                    if r.upload {
                        tint_pill("↗ Upload", accent())
                    } else {
                        tint_pill("↙ Download", muted())
                    },
                    cell_text(r.filename.clone(), text(), true),
                    cell_text(r.size.clone(), muted(), false),
                    cell_text(r.route.clone(), muted(), false),
                    crate::components::table::cell_status(r.status.clone(), status_color),
                ],
            )
        })
        .collect();
    let table = data_table(
        Table::new(FILE_TABLE, &FILE_COLS)
            .rows(rows)
            .sort(sort)
            .selectable(bulk)
            .quick_select(
                "Completed",
                status_keys(&list, |r| r.e, |r| &r.status, "completed"),
            )
            .quick_select(
                "Interrupted",
                status_keys(&list, |r| r.e, |r| &r.status, "interrupted"),
            )
            .quick_select(
                "Uploads",
                list.iter()
                    .filter(|r| r.upload)
                    .map(|r| entry_key(r.e))
                    .collect(),
            )
            .quick_select(
                "Downloads",
                list.iter()
                    .filter(|r| !r.upload)
                    .map(|r| entry_key(r.e))
                    .collect(),
            )
            .row_height(48.)
            .empty("No file transfers yet. Copy files between this computer and a remote desktop."),
        tables,
        cx,
    );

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
        .child(table)
}

/// Security & Telemetry Alarms card list view.
fn alarm_logs_view(
    entries: &[logs::Entry],
    filter: &str,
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
                    Button::new("alarm-ack-all", "Acknowledge All")
                        .icon("check")
                        .on_click(cx.listener(|this, _e, _w, cx| {
                            this.ask_clear_log(LogKind::Alarm, cx);
                        })),
                ),
        )
        .child(cards)
}

/// Diagnostic Console terminal view with interactive command prompt.
fn console_logs_view(
    entries: &[logs::Entry],
    filter: &str,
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
                            "Clear",
                            true,
                            cx.listener(|this, _e, _w, cx| {
                                if let Screen::Logs(k) = this.nav.screen {
                                    this.ask_clear_log(k, cx);
                                }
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
    console_input: Entity<TextInput>,
    tables: &Tables,
    cx: &mut Context<NexDeskApp>,
) -> AnyElement {
    match kind {
        LogKind::Connection => {
            connection_logs_view(entries, filter, log_filter, tables, cx).into_any_element()
        }
        LogKind::File => file_logs_view(entries, filter, tables, cx).into_any_element(),
        LogKind::Alarm => alarm_logs_view(entries, filter, cx).into_any_element(),
        LogKind::Console => {
            console_logs_view(entries, filter, console_input, cx).into_any_element()
        }
    }
}
