//! Logs screen: Connection Audit, File Transfer, Security Alarms, and Diagnostic Console.
//!
//! The tables draw one page at a time ([`PAGE_SIZE`] rows): a log holds thousands of entries
//! and the whole window re-renders on every hover change.

use std::rc::Rc;

use gpui::{
    div, px, AnyElement, App, ClickEvent, Context, CursorStyle, Entity, FontWeight, IntoElement,
    MouseButton, SharedString, Window,
};

use crate::{
    app::{csv_line, entry_key, host_name, NexDeskApp, TextInput},
    components::{
        badge, card, ico, segmented,
        table::{
            bulk_action, cell_status, cell_text, data_table, tint_pill, BulkAction, Column, Row,
            Table, TableSort, Tables, MONO_FONT, PAGE_SIZE,
        },
        title_with_info, Button, Tone,
    },
    screens::connections::relative_age,
    theme::*,
};
use gpui::prelude::*;
use nexdesk_core::logs::{self, Kind as LogKind, Level as LogLevel};

pub const CONN_TABLE: &str = "log-connection";
pub const FILE_TABLE: &str = "log-file";
/// Sort-only ids (no table): the header sort menu orders alarms and console lines.
pub const ALARM_SORT: &str = "log-alarm";
pub const CONSOLE_SORT: &str = "log-console";

/// Page title and description of each log kind.
fn heading(kind: LogKind) -> (&'static str, &'static str) {
    match kind {
        LogKind::Connection => (
            "Connection Audit Logs",
            "Session start, sign-in, connect and disconnect records of every saved connection.",
        ),
        LogKind::File => (
            "File Transfer Logs",
            "Files copied between this computer and remote desktops through the clipboard.",
        ),
        LogKind::Alarm => (
            "Security & Telemetry Alarms",
            "Authentication alerts, certificate changes, and pinned certificate events.",
        ),
        LogKind::Console => (
            "Diagnostic Engine Console",
            "Engine, transport and handshake diagnostics, with an interactive command prompt.",
        ),
    }
}

/// Compare two strings as numbers when both parse, otherwise case-insensitively.
fn cmp_loose(a: &str, b: &str) -> std::cmp::Ordering {
    let num = |s: &str| {
        let t = s.trim();
        let (n, unit) = t.split_once(' ').unwrap_or((t, ""));
        let mult = match unit {
            "KB" => 1024.,
            "MB" => 1024. * 1024.,
            "GB" => 1024. * 1024. * 1024.,
            "TB" => 1024f64.powi(4),
            _ => 1.,
        };
        n.parse::<f64>().ok().map(|v| v * mult)
    };
    match (num(a), num(b)) {
        (Some(x), Some(y)) => x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal),
        _ => a.to_lowercase().cmp(&b.to_lowercase()),
    }
}

fn matches_filter(e: &logs::Entry, filter: &str) -> bool {
    filter.is_empty() || e.fields.iter().any(|f| f.to_lowercase().contains(filter))
}

/// Outline button with a tinted icon, for page headers.
fn head_button(
    id: &'static str,
    label: &'static str,
    icon: &'static str,
    tint: gpui::Rgba,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .flex_none()
        .h(px(32.))
        .px(px(12.))
        .flex()
        .items_center()
        .gap(px(7.))
        .rounded(px(8.))
        .bg(panel_2())
        .border_1()
        .border_color(border())
        .text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(text())
        .cursor_pointer()
        .hover(|s| s.bg(hover()).border_color(border_strong()))
        .on_click(on_click)
        .child(ico(icon, 14., tint))
        .child(label)
}

fn page_head(
    kind: LogKind,
    extra: Option<AnyElement>,
    right: impl IntoElement,
) -> impl IntoElement {
    let (title, subtitle) = heading(kind);
    div()
        .w_full()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_4()
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(title_with_info("log-info", title, subtitle))
                .children(extra),
        )
        .child(right)
}

/// Bulk menu entries every log table has: copy, export, delete.
fn log_bulk_actions(
    kind: LogKind,
    table: &'static str,
    header: &'static str,
    file_name: &'static str,
    // Every row of the table: selection key and CSV line, in display order.
    csv: Rc<Vec<(SharedString, String)>>,
    cx: &mut Context<NexDeskApp>,
) -> Vec<BulkAction> {
    let picked_csv = move |this: &NexDeskApp| -> (usize, String) {
        let mut out = format!("{header}\n");
        let mut n = 0;
        for (k, line) in csv.iter() {
            if this.tables.is_selected(table, k) {
                out.push_str(line);
                out.push('\n');
                n += 1;
            }
        }
        (n, out)
    };
    let picked_copy = picked_csv.clone();
    vec![
        bulk_action(
            format!("{table}-bulk-copy"),
            "Copy as CSV",
            "copy",
            false,
            cx.listener(move |this, _e, _w, cx| {
                let (n, csv) = picked_copy(this);
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(csv));
                this.state.status = format!("Copied {n} log row(s) as CSV.");
                cx.notify();
            }),
        ),
        bulk_action(
            format!("{table}-bulk-export"),
            "Export Selected CSV",
            "download",
            false,
            cx.listener(move |this, _e, _w, cx| {
                let (_, csv) = picked_csv(this);
                this.save_csv(file_name, csv, cx);
            }),
        ),
        bulk_action(
            format!("{table}-bulk-delete"),
            "Delete Selected Logs",
            "trash",
            true,
            cx.listener(move |this, _e, _w, cx| {
                let keys: Vec<SharedString> = this
                    .tables
                    .selected(table)
                    .map(|s| s.iter().cloned().collect())
                    .unwrap_or_default();
                this.ask_delete_log_entries(kind, keys, cx);
            }),
        ),
    ]
}

// ---- Connection audit ----------------------------------------------------------------------

static CONN_COLS: [Column; 6] = [
    Column::fixed("time", "TIME", 150.),
    Column::fixed("event", "EVENT", 120.),
    Column::flex("connection", "CONNECTION", 150.).grow(1.4),
    Column::flex("computer", "COMPUTER", 130.),
    Column::flex("user", "USER", 90.),
    Column::flex("detail", "DETAIL", 180.).grow(2.),
];

/// What a connection log line says happened.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ConnEvent {
    Started,
    Step,
    Connected,
    Ended,
    Failed,
    Other,
}

impl ConnEvent {
    fn of(e: &logs::Entry) -> Self {
        let ev = e.fields.first().map(String::as_str).unwrap_or("");
        match ev {
            "Step" => Self::Step,
            _ if e.level == LogLevel::Error || ev.eq_ignore_ascii_case("failed") => Self::Failed,
            "Connected" => Self::Connected,
            "Disconnected" | "Ended" => Self::Ended,
            "Started" => Self::Started,
            _ => Self::Other,
        }
    }

    fn label(self, raw: &str) -> String {
        match self {
            Self::Started => "Started".into(),
            Self::Step => "Step".into(),
            Self::Connected => "Connected".into(),
            Self::Ended => "Ended".into(),
            Self::Failed => "Failed".into(),
            Self::Other => raw.to_string(),
        }
    }

    fn color(self) -> gpui::Rgba {
        match self {
            Self::Connected => ok(),
            Self::Failed => danger(),
            Self::Started => accent(),
            Self::Ended | Self::Other => muted(),
            Self::Step => dim(),
        }
    }
}

pub const CONN_FILTERS: [&str; 5] = ["All", "Connected", "Ended", "Failed", "Steps"];

fn connection_logs_view(
    entries: &[logs::Entry],
    filter: &str,
    log_filter: usize,
    tables: &Tables,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    struct ConnRow<'a> {
        e: &'a logs::Entry,
        ev: ConnEvent,
        f: [&'a str; 5],
    }
    let mut list: Vec<ConnRow> = entries
        .iter()
        .filter(|e| matches_filter(e, filter))
        .filter_map(|e| {
            let ev = ConnEvent::of(e);
            let keep = match log_filter {
                1 => ev == ConnEvent::Connected,
                2 => ev == ConnEvent::Ended,
                3 => ev == ConnEvent::Failed,
                4 => ev == ConnEvent::Step,
                // "All" leaves out the step-by-step progress lines.
                _ => ev != ConnEvent::Step,
            };
            let g = |i: usize| e.fields.get(i).map(String::as_str).unwrap_or("");
            keep.then(|| ConnRow {
                e,
                ev,
                f: [g(0), g(1), g(2), g(3), g(4)],
            })
        })
        .collect();
    let sort = tables.sort(CONN_TABLE, None);
    if let Some(s) = sort {
        list.sort_by(|a, b| {
            s.apply(match s.col {
                "time" => a.e.ts_ms.cmp(&b.e.ts_ms),
                "event" => a.ev.label(a.f[0]).cmp(&b.ev.label(b.f[0])),
                "connection" => cmp_loose(a.f[1], b.f[1]),
                "computer" => cmp_loose(a.f[2], b.f[2]),
                "user" => cmp_loose(a.f[3], b.f[3]),
                "detail" => cmp_loose(a.f[4], b.f[4]),
                _ => std::cmp::Ordering::Equal,
            })
        });
    }

    let keys: Vec<SharedString> = list.iter().map(|r| entry_key(r.e)).collect();
    let csv: Rc<Vec<(SharedString, String)>> = Rc::new(
        list.iter()
            .zip(&keys)
            .map(|(r, k)| {
                let t = logs::format_time(r.e.ts_ms);
                let ev = r.ev.label(r.f[0]);
                (
                    k.clone(),
                    csv_line(&[&t, &ev, r.f[1], r.f[2], r.f[3], r.f[4]]),
                )
            })
            .collect(),
    );
    let mut bulk = log_bulk_actions(
        LogKind::Connection,
        CONN_TABLE,
        "time,event,connection,computer,user,detail",
        "nexdesk-connection-log.csv",
        csv,
        cx,
    );
    // One connection ticked: offer to open it again.
    let mut names: Vec<&str> = list
        .iter()
        .zip(&keys)
        .filter(|(_, k)| tables.is_selected(CONN_TABLE, k))
        .map(|(r, _)| r.f[1])
        .filter(|n| !n.is_empty())
        .collect();
    names.sort_unstable();
    names.dedup();
    if let [name] = names[..] {
        let name = name.to_string();
        bulk.insert(
            2,
            bulk_action(
                "log-conn-bulk-connect",
                format!("Connect to {name}"),
                "refresh-cw",
                false,
                cx.listener(move |this, _e, w, cx| this.connect_to_profile(&name, w, cx)),
            ),
        );
    }

    let range = tables.page_range(CONN_TABLE, list.len());
    let rows: Vec<Row> = list[range.clone()]
        .iter()
        .zip(&keys[range.clone()])
        .map(|(r, k)| {
            let dash = |s: &str| {
                if s.is_empty() {
                    "—".to_string()
                } else {
                    s.to_string()
                }
            };
            Row::new(
                k.clone(),
                vec![
                    cell_text(logs::format_time(r.e.ts_ms), muted(), true),
                    tint_pill(r.ev.label(r.f[0]), r.ev.color()),
                    cell_text(dash(r.f[1]), text(), false),
                    cell_text(dash(r.f[2]), muted(), true),
                    cell_text(dash(r.f[3]), muted(), true),
                    cell_text(dash(r.f[4]), muted(), false),
                ],
            )
        })
        .collect();
    let keys_of = |ev: ConnEvent| -> Vec<SharedString> {
        list.iter()
            .zip(&keys)
            .filter(|(r, _)| r.ev == ev)
            .map(|(_, k)| k.clone())
            .collect()
    };
    let (failed, connected, ended) = (
        keys_of(ConnEvent::Failed),
        keys_of(ConnEvent::Connected),
        keys_of(ConnEvent::Ended),
    );
    let table = data_table(
        Table::new(CONN_TABLE, &CONN_COLS)
            .rows(rows)
            .paged(keys, range.start)
            .sort(sort)
            .selectable(bulk)
            .quick_select("Failed", failed)
            .quick_select("Connected", connected)
            .quick_select("Ended", ended)
            .row_height(46.)
            .empty("No connection events match the current filter."),
        tables,
        cx,
    );

    let entity = cx.entity();
    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(page_head(
            LogKind::Connection,
            None,
            segmented(
                "log-conn-filter",
                &CONN_FILTERS,
                log_filter,
                move |i, _w, cx| {
                    entity.update(cx, |this, cx| {
                        this.log_filter = i;
                        this.tables.set_page(CONN_TABLE, 0);
                        cx.notify();
                    });
                },
            ),
        ))
        .child(table)
}

/// Violet used for downloads (uploads are the accent blue).
fn download_tint() -> gpui::Rgba {
    gpui::rgb(0xa78bfa)
}

// ---- File transfers ------------------------------------------------------------------------

static FILE_COLS: [Column; 6] = [
    Column::fixed("time", "TIME", 150.),
    Column::fixed("direction", "DIRECTION", 120.),
    Column::fixed("items", "ITEMS", 80.),
    Column::fixed("size", "SIZE", 90.),
    Column::flex("route", "TRANSFER ROUTE", 220.).grow(2.),
    Column::fixed("status", "STATUS", 120.),
];

fn file_status_color(s: &str) -> gpui::Rgba {
    let l = s.to_lowercase();
    if l.contains("fail") || l.contains("error") || l.contains("refus") {
        danger()
    } else if l.contains("cancel") || l.contains("interrupt") || l.contains("pause") {
        warn()
    } else if l.contains("offer") {
        accent()
    } else {
        ok()
    }
}

fn file_logs_view(
    entries: &[logs::Entry],
    filter: &str,
    tables: &Tables,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    struct FileRow<'a> {
        e: &'a logs::Entry,
        upload: bool,
        items: &'a str,
        size: &'a str,
        route: String,
        status: &'a str,
    }
    let mut list: Vec<FileRow> = entries
        .iter()
        .filter(|e| matches_filter(e, filter))
        .map(|e| {
            let g = |i: usize| e.fields.get(i).map(String::as_str).unwrap_or("");
            let dir = g(0);
            let upload = dir.to_lowercase().starts_with("local");
            let host = if g(4).is_empty() {
                "Remote desktop"
            } else {
                g(4)
            };
            let mut route = if upload {
                format!("This computer → {host}")
            } else {
                format!("{host} → This computer")
            };
            if let Some(note) = dir.split_once('(').map(|(_, n)| n.trim_end_matches(')')) {
                route.push_str(&format!(" ({note})"));
            }
            FileRow {
                e,
                upload,
                items: g(1),
                size: g(2),
                route,
                status: g(3),
            }
        })
        .collect();
    let sort = tables.sort(FILE_TABLE, None);
    if let Some(s) = sort {
        list.sort_by(|a, b| {
            s.apply(match s.col {
                "time" => a.e.ts_ms.cmp(&b.e.ts_ms),
                "direction" => a.upload.cmp(&b.upload),
                "items" => cmp_loose(a.items, b.items),
                "size" => cmp_loose(a.size, b.size),
                "route" => cmp_loose(&a.route, &b.route),
                "status" => cmp_loose(a.status, b.status),
                _ => std::cmp::Ordering::Equal,
            })
        });
    }

    let keys: Vec<SharedString> = list.iter().map(|r| entry_key(r.e)).collect();
    let csv_all: Rc<Vec<(SharedString, String)>> = Rc::new(
        list.iter()
            .zip(&keys)
            .map(|(r, k)| {
                let t = logs::format_time(r.e.ts_ms);
                let dir = if r.upload { "upload" } else { "download" };
                (
                    k.clone(),
                    csv_line(&[&t, dir, r.items, r.size, &r.route, r.status]),
                )
            })
            .collect(),
    );
    const HEADER: &str = "time,direction,items,size,route,status";
    let bulk = log_bulk_actions(
        LogKind::File,
        FILE_TABLE,
        HEADER,
        "nexdesk-file-transfers.csv",
        csv_all.clone(),
        cx,
    );

    let range = tables.page_range(FILE_TABLE, list.len());
    let rows: Vec<Row> = list[range.clone()]
        .iter()
        .zip(&keys[range.clone()])
        .map(|(r, k)| {
            let items = match r.items {
                "" => "—".to_string(),
                "1" => "1 file".to_string(),
                n => format!("{n} files"),
            };
            Row::new(
                k.clone(),
                vec![
                    cell_text(logs::format_time(r.e.ts_ms), muted(), true),
                    if r.upload {
                        tint_pill("↗ Upload", accent())
                    } else {
                        tint_pill("↙ Download", download_tint())
                    },
                    cell_text(items, text(), true),
                    cell_text(
                        if r.size.is_empty() || r.size == "-" {
                            "—"
                        } else {
                            r.size
                        }
                        .to_string(),
                        muted(),
                        true,
                    ),
                    cell_text(r.route.clone(), text(), false),
                    cell_status(
                        if r.status.is_empty() {
                            "Completed"
                        } else {
                            r.status
                        }
                        .to_string(),
                        file_status_color(r.status),
                    ),
                ],
            )
        })
        .collect();
    let dir_keys = |up: bool| -> Vec<SharedString> {
        list.iter()
            .zip(&keys)
            .filter(|(r, _)| r.upload == up)
            .map(|(_, k)| k.clone())
            .collect()
    };
    let (ups, downs) = (dir_keys(true), dir_keys(false));
    let table = data_table(
        Table::new(FILE_TABLE, &FILE_COLS)
            .rows(rows)
            .paged(keys, range.start)
            .sort(sort)
            .selectable(bulk)
            .quick_select("Uploads", ups)
            .quick_select("Downloads", downs)
            .row_height(46.)
            .empty("No file transfers yet. Copy files between this computer and a remote desktop."),
        tables,
        cx,
    );

    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(page_head(
            LogKind::File,
            None,
            head_button(
                "logs-export-csv",
                "Export CSV",
                "download",
                accent(),
                cx.listener(move |this, _e, _w, cx| {
                    let mut csv = format!("{HEADER}\n");
                    for (_, l) in csv_all.iter() {
                        csv.push_str(l);
                        csv.push('\n');
                    }
                    this.save_csv("nexdesk-file-transfers.csv", csv, cx);
                }),
            ),
        ))
        .child(table)
}

// ---- Alarms --------------------------------------------------------------------------------

fn alarm_logs_view(
    entries: &[logs::Entry],
    filter: &str,
    tables: &Tables,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let total = entries.len();
    // Alarm numbers count up from the oldest entry, so they stay put as new ones arrive.
    let mut list: Vec<(usize, &logs::Entry)> = entries
        .iter()
        .enumerate()
        .filter(|(_, e)| matches_filter(e, filter))
        .map(|(i, e)| (total - i, e))
        .collect();
    let rank = |l: LogLevel| match l {
        LogLevel::Error => 0,
        LogLevel::Warn => 1,
        LogLevel::Info => 2,
    };
    if let Some(s) = tables.sort(ALARM_SORT, None) {
        list.sort_by(|a, b| {
            s.apply(match s.col {
                "severity" => rank(a.1.level).cmp(&rank(b.1.level)),
                "title" => cmp_loose(
                    a.1.fields.first().map_or("", |s| s),
                    b.1.fields.first().map_or("", |s| s),
                ),
                "computer" => cmp_loose(
                    a.1.fields.get(1).map_or("", |s| s),
                    b.1.fields.get(1).map_or("", |s| s),
                ),
                _ => a.1.ts_ms.cmp(&b.1.ts_ms),
            })
        });
    }
    let shown = list.len();
    let range = tables.page_range(ALARM_SORT, shown);

    let mut cards = div().flex().flex_col().gap_3();
    for (n, e) in &list[range.clone()] {
        let (label, tone) = match e.level {
            LogLevel::Error => ("Critical", Tone::Danger),
            LogLevel::Warn => ("Warning", Tone::Warn),
            LogLevel::Info => ("Info", Tone::Accent),
        };
        let g = |i: usize| e.fields.get(i).map(String::as_str).unwrap_or("");
        let title = if g(0).is_empty() {
            "Security event"
        } else {
            g(0)
        };
        let meta = if g(1).is_empty() {
            relative_age(e.ts_ms)
        } else {
            format!("{} · {}", g(1), relative_age(e.ts_ms))
        };
        let key = entry_key(e);
        cards =
            cards.child(
                div()
                    .w_full()
                    .px(px(16.))
                    .py(px(14.))
                    .rounded(px(12.))
                    .bg(surface())
                    .border_1()
                    .border_color(border())
                    .flex()
                    .items_center()
                    .gap_4()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(5.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(badge(label, tone))
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .font_family(MONO_FONT)
                                            .text_color(dim())
                                            .child(format!("ALM-{n}")),
                                    )
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(14.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(text())
                                            .child(title.to_string()),
                                    ),
                            )
                            .when(!g(2).is_empty(), |d| {
                                d.child(
                                    div()
                                        .text_size(px(12.5))
                                        .text_color(muted())
                                        .child(g(2).to_string()),
                                )
                            })
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .font_family(MONO_FONT)
                                    .text_color(dim())
                                    .child(meta),
                            ),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("alarm-dismiss-{n}")))
                            .flex_none()
                            .h(px(28.))
                            .px(px(12.))
                            .flex()
                            .items_center()
                            .rounded(px(7.))
                            .bg(panel_2())
                            .border_1()
                            .border_color(border())
                            .text_size(px(12.))
                            .text_color(text())
                            .cursor_pointer()
                            .hover(|s| s.bg(hover()))
                            .on_click(cx.listener(move |this, _e, _w, cx| {
                                this.dismiss_alarm(key.clone(), cx)
                            }))
                            .child("Dismiss"),
                    ),
            );
    }

    if shown == 0 {
        cards = cards.child(
            card()
                .p_8()
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .child(ico("shield", 22., ok()))
                .child(div().text_sm().text_color(muted()).child(if total == 0 {
                    "No alarms. Certificate and sign-in warnings appear here."
                } else {
                    "No alarm matches the search."
                })),
        );
    } else if shown > PAGE_SIZE {
        let page = range.start / PAGE_SIZE;
        let pages = shown.div_ceil(PAGE_SIZE);
        cards = cards.child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .gap_3()
                .text_size(px(12.))
                .text_color(muted())
                .when(page > 0, |d| {
                    d.child(
                        Button::new("alarm-prev", "Newer")
                            .icon("chevron-left")
                            .height(28.)
                            .on_click(cx.listener(move |this, _e, _w, cx| {
                                this.tables.set_page(ALARM_SORT, page - 1);
                                cx.notify();
                            })),
                    )
                })
                .child(format!("Page {} of {pages} · {shown} alarms", page + 1))
                .when(page + 1 < pages, |d| {
                    d.child(
                        Button::new("alarm-next", "Older")
                            .icon("chevron-right")
                            .height(28.)
                            .on_click(cx.listener(move |this, _e, _w, cx| {
                                this.tables.set_page(ALARM_SORT, page + 1);
                                cx.notify();
                            })),
                    )
                }),
        );
    }

    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(page_head(
            LogKind::Alarm,
            None,
            head_button(
                "alarm-ack-all",
                "Acknowledge All",
                "check-check",
                ok(),
                cx.listener(|this, _e, _w, cx| this.ask_clear_log(LogKind::Alarm, cx)),
            ),
        ))
        .child(cards)
}

// ---- Console -------------------------------------------------------------------------------

/// Small chip that runs a console command.
fn quick_command(
    id: SharedString,
    label: String,
    cmd: String,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    div()
        .id(id)
        .flex_none()
        .h(px(24.))
        .px(px(8.))
        .flex()
        .items_center()
        .rounded(px(5.))
        .bg(panel_2())
        .border_1()
        .border_color(border())
        .text_size(px(11.))
        .font_family(MONO_FONT)
        .text_color(text())
        .cursor_pointer()
        .hover(|s| s.bg(hover()).border_color(border_strong()))
        .on_click(cx.listener(move |this, _e, _w, cx| this.console_command(&cmd, cx)))
        .child(label)
}

fn console_logs_view(
    entries: &[logs::Entry],
    filter: &str,
    console_input: Entity<TextInput>,
    first_host: Option<(String, String)>,
    tables: &Tables,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let host = host_name();
    let mut list: Vec<&logs::Entry> = entries
        .iter()
        .filter(|e| matches_filter(e, filter))
        .take(PAGE_SIZE * 10)
        .collect();
    // Oldest first like a terminal, unless the sort menu says otherwise.
    match tables.sort(CONSOLE_SORT, Some(TableSort::asc("time"))) {
        Some(s) if s.col == "source" => list.sort_by(|a, b| {
            s.apply(cmp_loose(
                a.fields.first().map_or("", |x| x),
                b.fields.first().map_or("", |x| x),
            ))
        }),
        Some(s) if !s.asc => {}
        _ => list.reverse(),
    }
    let shown = list.len();

    let mut lines = div()
        .id("console-scroll")
        .flex_1()
        .min_h(px(380.))
        .max_h(px(560.))
        .px_4()
        .py_3()
        .flex()
        .flex_col()
        .gap(px(3.))
        .overflow_y_scroll();
    for e in &list {
        let tag = e.fields.first().map(String::as_str).unwrap_or("info");
        let msg = e.fields.get(1).map(String::as_str).unwrap_or("");
        let tag_upper = tag.to_uppercase();
        let tag_color = match e.level {
            LogLevel::Error => danger(),
            LogLevel::Warn => warn(),
            LogLevel::Info => match tag_upper.as_str() {
                "OK" => ok(),
                "CLI" => text(),
                "NET" | "AUTH" | "TLS" | "DISCOVER" => accent(),
                _ => muted(),
            },
        };
        let time = logs::format_time(e.ts_ms);
        lines = lines.child(
            div()
                .flex()
                .items_start()
                .gap_3()
                .text_size(px(12.))
                .font_family(MONO_FONT)
                .child(
                    div()
                        .flex_none()
                        .text_color(dim())
                        .child(time.get(11..).unwrap_or(&time).to_string()),
                )
                .child(
                    div()
                        .w(px(84.))
                        .flex_none()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tag_color)
                        .child(tag_upper),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(if tag == "cli" { accent_hover() } else { text() })
                        .child(msg.to_string()),
                ),
        );
    }
    if shown == 0 {
        let code = |s: &'static str| div().text_color(text()).child(s);
        lines = lines.child(
            div()
                .flex_1()
                .min_h(px(340.))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .font_family(MONO_FONT)
                .child(ico("terminal", 22., dim()))
                .child(
                    div()
                        .text_size(px(13.))
                        .text_color(muted())
                        .child("Console buffer is empty."),
                )
                .child(
                    div()
                        .flex()
                        .gap_1()
                        .text_size(px(11.5))
                        .text_color(dim())
                        .child("Type")
                        .child(code("help,"))
                        .child(code("status,"))
                        .child("or")
                        .child(code("probe"))
                        .child("below."),
                ),
        );
    }

    let mut chips = div().flex().items_center().gap(px(6.)).child(quick_command(
        "console-q-status".into(),
        "status".into(),
        "status".into(),
        cx,
    ));
    if let Some((name, addr)) = first_host {
        chips = chips.child(quick_command(
            "console-q-ping".into(),
            format!("ping {}", name.to_lowercase()),
            format!("ping {addr}"),
            cx,
        ));
    }
    chips = chips.child(quick_command(
        "console-q-version".into(),
        "version".into(),
        "version".into(),
        cx,
    ));

    let dot = |c: gpui::Rgba| div().size(px(10.)).rounded_full().bg(c);
    let title_bar = div()
        .h(px(44.))
        .px_4()
        .flex()
        .items_center()
        .gap_3()
        .border_b_1()
        .border_color(border())
        .bg(panel())
        .child(
            div()
                .flex()
                .gap(px(6.))
                .child(dot(dot_close()))
                .child(dot(dot_min()))
                .child(dot(dot_max())),
        )
        .child(
            div()
                .text_size(px(12.))
                .font_family(MONO_FONT)
                .text_color(text())
                .child(format!("nexdesk-engine — {host}")),
        )
        .child(
            div()
                .text_size(px(11.))
                .font_family(MONO_FONT)
                .text_color(dim())
                .child(format!("· {shown} entries")),
        )
        .child(div().flex_1())
        .child(chips);

    let input_handle = console_input.read(cx).focus_handle.clone();
    let prompt_bar = div()
        .h(px(52.))
        .px_4()
        .border_t_1()
        .border_color(border())
        .bg(panel())
        .flex()
        .items_center()
        .gap_3()
        .child(
            div()
                .flex_none()
                .text_size(px(12.))
                .font_family(MONO_FONT)
                .font_weight(FontWeight::BOLD)
                .text_color(ok())
                .child(format!("nexdesk@{host}:~$")),
        )
        .child(
            div()
                .flex_1()
                .h(px(30.))
                .flex()
                .items_center()
                .font_family(MONO_FONT)
                .cursor(CursorStyle::IBeam)
                .on_mouse_down(MouseButton::Left, move |_e, window, cx| {
                    window.focus(&input_handle, cx);
                })
                .child(div().w_full().child(console_input)),
        )
        .child(
            Button::new("console-exec", "Run")
                .primary()
                .height(28.)
                .on_click(cx.listener(|this, _e, _w, cx| this.run_console_command(cx))),
        );

    let live = div()
        .flex_none()
        .h(px(22.))
        .px(px(9.))
        .flex()
        .items_center()
        .gap(px(6.))
        .rounded_full()
        .bg(ok_soft())
        .border_1()
        .border_color(ok())
        .text_size(px(11.))
        .font_family(MONO_FONT)
        .text_color(ok())
        .child(div().size(px(6.)).rounded_full().bg(ok()))
        .child("Live Stream")
        .into_any_element();

    let copy_lines: Vec<String> = list
        .iter()
        .map(|e| {
            format!(
                "[{}] [{}] {}",
                logs::format_time(e.ts_ms),
                e.fields.first().map_or("", |s| s).to_uppercase(),
                e.fields.get(1).map_or("", |s| s)
            )
        })
        .collect();
    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(page_head(
            LogKind::Console,
            Some(live),
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(head_button(
                    "console-probe",
                    "Probe Peers",
                    "activity",
                    ok(),
                    cx.listener(|this, _e, _w, cx| this.probe_peers(cx)),
                ))
                .child(head_button(
                    "console-copy",
                    "Copy Output",
                    "copy",
                    accent(),
                    cx.listener(move |this, _e, _w, cx| {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                            copy_lines.join("\n"),
                        ));
                        this.state.status = format!("Copied {} console line(s).", copy_lines.len());
                        cx.notify();
                    }),
                ))
                .child(head_button(
                    "logs-clear",
                    "Clear",
                    "trash",
                    danger(),
                    cx.listener(|this, _e, _w, cx| this.ask_clear_log(LogKind::Console, cx)),
                )),
        ))
        .child(
            div()
                .w_full()
                .rounded(px(14.))
                .bg(input_bg())
                .border_1()
                .border_color(border_strong())
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(title_bar)
                .child(lines)
                .child(prompt_bar),
        )
}

#[allow(clippy::too_many_arguments)]
pub fn logs_view(
    kind: LogKind,
    entries: &[logs::Entry],
    filter: &str,
    log_filter: usize,
    console_input: Entity<TextInput>,
    first_host: Option<(String, String)>,
    tables: &Tables,
    cx: &mut Context<NexDeskApp>,
) -> AnyElement {
    match kind {
        LogKind::Connection => {
            connection_logs_view(entries, filter, log_filter, tables, cx).into_any_element()
        }
        LogKind::File => file_logs_view(entries, filter, tables, cx).into_any_element(),
        LogKind::Alarm => alarm_logs_view(entries, filter, tables, cx).into_any_element(),
        LogKind::Console => {
            console_logs_view(entries, filter, console_input, first_host, tables, cx)
                .into_any_element()
        }
    }
}
