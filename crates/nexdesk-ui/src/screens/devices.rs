//! Devices screen: fleet table (shared [`data_table`]) and the nearby network scan.

use std::{cmp::Ordering, collections::HashSet, net::IpAddr};

use gpui::{
    div, prelude::*, px, AnyElement, ClipboardItem, Context, FontWeight, IntoElement, SharedString,
};

use crate::{
    app::{HostProbes, NexDeskApp},
    components::{
        card, stat_card,
        table::{
            bulk_action, cell_actions, cell_meter, cell_status, cell_text, cell_title, data_table,
            picked, row_action, tint_pill, ActionKind, Column, Row, Table, TableSort, Tables,
            UI_FONT,
        },
        toolbar_button_dyn, Button, Tone, Variant,
    },
    screens::connections::relative_age,
    theme::*,
};
use nexdesk_core::{logs, profiles::Profile};

const TABLE: &str = "devices";

static COLS: [Column; 7] = [
    Column::flex("name", "ENDPOINT NAME", 190.).grow(1.8),
    Column::flex("security", "SECURITY", 130.),
    Column::flex("address", "IP ADDRESS", 120.),
    Column::flex("latency", "LATENCY", 100.),
    Column::flex("sessions", "SESSIONS", 100.),
    Column::flex("status", "STATUS", 76.),
    Column::fixed("actions", "ACTIONS", 190.).unsorted().end(),
];

/// Everything one table row shows, gathered first so the rows can be sorted.
struct DevRow {
    index: usize,
    name: String,
    who: String,
    last_used: String,
    pinned: bool,
    has_pw: bool,
    address: String,
    port: u16,
    host: String,
    /// `None` still measuring, `Some(None)` no reply, `Some(Some(ms))` answered.
    reach: Option<Option<u32>>,
    sessions: u32,
}

impl DevRow {
    fn key(&self) -> SharedString {
        SharedString::from(self.host.trim().to_lowercase())
    }

    fn status_rank(&self) -> u8 {
        match self.reach {
            Some(Some(_)) => 0,
            None => 1,
            Some(None) => 2,
        }
    }

    /// Ascending comparison by column `col`, ties broken by name.
    fn cmp_by(&self, other: &Self, col: &str) -> Ordering {
        let primary = match col {
            "security" => (other.pinned, other.has_pw).cmp(&(self.pinned, self.has_pw)),
            "address" => match (
                self.address.parse::<IpAddr>(),
                other.address.parse::<IpAddr>(),
            ) {
                (Ok(a), Ok(b)) => a.cmp(&b),
                (Ok(_), Err(_)) => Ordering::Less,
                (Err(_), Ok(_)) => Ordering::Greater,
                _ => self.address.cmp(&other.address),
            },
            // Unanswered endpoints sort after measured ones.
            "latency" => {
                let key = |r: &Self| r.reach.flatten().unwrap_or(u32::MAX);
                key(self).cmp(&key(other))
            }
            "sessions" => other.sessions.cmp(&self.sessions),
            "status" => self.status_rank().cmp(&other.status_rank()),
            _ => Ordering::Equal,
        };
        primary.then_with(|| self.name.to_lowercase().cmp(&other.name.to_lowercase()))
    }
}

/// Keys of the rows matching `f`, for the table's "Select only" menu.
fn keys_where(list: &[DevRow], f: impl Fn(&DevRow) -> bool) -> Vec<SharedString> {
    list.iter().filter(|r| f(r)).map(DevRow::key).collect()
}

#[allow(clippy::too_many_arguments)]
pub fn devices_view(
    profiles: &[Profile],
    conn_log: &[logs::Entry],
    filter: &str,
    scan: Option<&nexdesk_core::discover::Scan>,
    probes: &HostProbes,
    saved: &HashSet<String>,
    running: usize,
    tables: &Tables,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let known = nexdesk_core::knownhosts::default_path()
        .map(|p| nexdesk_core::knownhosts::KnownHosts::load(&p))
        .unwrap_or_else(nexdesk_core::knownhosts::KnownHosts::in_memory);

    // One row per distinct host that passes the filter.
    let mut seen: HashSet<String> = HashSet::new();
    let mut list: Vec<DevRow> = Vec::new();
    for (index, p) in profiles.iter().enumerate() {
        if !seen.insert(p.host.trim().to_lowercase()) {
            continue;
        }
        if !filter.is_empty()
            && ![&p.name, &p.host, &p.user]
                .iter()
                .any(|f| f.to_lowercase().contains(filter))
        {
            continue;
        }
        let (host_name, port) = nexdesk_core::discover::split_host_port(&p.host);
        let pinned = known.is_pinned(&nexdesk_core::knownhosts::host_key(&host_name, port));
        let st = logs::device_stats(conn_log, p.host.trim());
        list.push(DevRow {
            index,
            name: p.name.clone(),
            who: if p.domain.trim().is_empty() {
                p.user.clone()
            } else {
                format!("{}\\{}", p.domain.trim(), p.user)
            },
            last_used: if st.last_ts_ms == 0 {
                "never used".to_string()
            } else {
                format!("last {}", relative_age(st.last_ts_ms))
            },
            pinned,
            has_pw: saved.contains(&p.name),
            address: probes
                .address_of(&p.host)
                .map_or_else(|| host_name.clone(), str::to_string),
            port,
            host: p.host.clone(),
            reach: probes.latency_of(&p.host),
            sessions: st.sessions,
        });
    }
    let sort = tables.sort(TABLE, Some(TableSort::asc("name")));
    if let Some(s) = sort {
        list.sort_by(|a, b| s.apply(a.cmp_by(b, s.col)));
    }

    let shown = list.len();
    let online_count = list
        .iter()
        .filter(|r| matches!(r.reach, Some(Some(_))))
        .count();
    let offline_count = list
        .iter()
        .filter(|r| matches!(r.reach, Some(None)))
        .count();
    let pinned_count = list.iter().filter(|r| r.pinned).count();
    let latencies: Vec<u32> = list.iter().filter_map(|r| r.reach.flatten()).collect();
    let logged_sessions: u32 = list.iter().map(|r| r.sessions).sum();
    let max_sessions = list.iter().map(|r| r.sessions).max().unwrap_or(0).max(1);

    // Bulk actions work on the ticked rows that are visible right now.
    let keys: Vec<SharedString> = list.iter().map(DevRow::key).collect();
    let picked_keys = picked(tables, TABLE, &keys);
    let picked_rows: Vec<&DevRow> = list
        .iter()
        .filter(|r| picked_keys.contains(&r.key()))
        .collect();
    let hosts: Vec<String> = picked_rows.iter().map(|r| r.host.clone()).collect();
    let addrs: Vec<String> = picked_rows.iter().map(|r| r.address.clone()).collect();
    let bulk = vec![
        {
            let hosts = hosts.clone();
            bulk_action(
                "dev-bulk-ping",
                "Ping Selected",
                "wifi",
                false,
                cx.listener(move |this, _e, _w, cx| {
                    for h in &hosts {
                        this.probes.ping(h);
                    }
                    this.state.status = format!("Pinging {} endpoint(s)...", hosts.len());
                    cx.notify();
                }),
            )
        },
        {
            let hosts = hosts.clone();
            bulk_action("dev-bulk-wake", "Wake-on-LAN", "power", false, cx.listener(move |this, _e, _w, cx| {
                let sent = hosts
                    .iter()
                    .filter(|h| nexdesk_core::discover::wake_on_lan(h, this.saved_mac(h)).is_ok())
                    .count();
                this.state.status = format!(
                    "Wake-on-LAN sent to {sent} of {} endpoint(s). Others have no known MAC address.",
                    hosts.len()
                );
                cx.notify();
            }))
        },
        bulk_action(
            "dev-bulk-copy",
            "Copy Addresses",
            "copy",
            false,
            cx.listener(move |this, _e, _w, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(addrs.join("\n")));
                this.state.status = format!("Copied {} address(es)", addrs.len());
                cx.notify();
            }),
        ),
    ];

    let rows: Vec<Row> = list
        .iter()
        .map(|r| device_row(r, max_sessions, cx))
        .collect();
    let table = data_table(
        Table::new(TABLE, &COLS)
            .rows(rows)
            .sort(sort)
            .selectable(bulk)
            .quick_select(
                "Online",
                keys_where(&list, |r| matches!(r.reach, Some(Some(_)))),
            )
            .quick_select(
                "Offline",
                keys_where(&list, |r| matches!(r.reach, Some(None))),
            )
            .quick_select("Not verified", keys_where(&list, |r| !r.pinned))
            .quick_select("Password in vault", keys_where(&list, |r| r.has_pw))
            .row_height(64.)
            .empty(if profiles.is_empty() {
                "No endpoints yet. Use Enroll Device, or scan the network below."
            } else {
                "No devices match the filter."
            }),
        tables,
        cx,
    );

    let avg =
        (!latencies.is_empty()).then(|| latencies.iter().sum::<u32>() / latencies.len() as u32);
    let stat_row = div()
        .w_full()
        .flex()
        .flex_wrap()
        .gap_4()
        .child(stat_card(
            "Total Endpoints",
            shown.to_string(),
            format!("{online_count} Online · {offline_count} Offline"),
            "monitor",
            Tone::Accent,
        ))
        .child(stat_card(
            "Avg Latency",
            avg.map_or_else(|| "-".to_string(), |ms| format!("{ms} ms")),
            format!("{} of {shown} answered", latencies.len()),
            "zap",
            Tone::Accent,
        ))
        .child(stat_card(
            "Running Sessions",
            running.to_string(),
            format!("{logged_sessions} recorded in the log"),
            "shield",
            Tone::Ok,
        ))
        .child(stat_card(
            "Verified Hosts",
            format!("{pinned_count} / {shown}"),
            format!("{} password(s) in the vault", saved.len()),
            "check-circle",
            Tone::Warn,
        ));

    let header = div()
        .w_full()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_4()
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(
                    div()
                        .text_size(px(20.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(text())
                        .child("Managed Devices & Fleet"),
                )
                .child(div().text_size(px(12.)).text_color(muted()).child(
                    "Real-time reachability, connect latency and session history of your endpoints.",
                )),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    Button::new("dev-wol", "Wake-on-LAN")
                        .icon("power")
                        .variant(Variant::Warn)
                        .on_click(cx.listener(|this, _e, _w, cx| this.wake_offline(cx))),
                )
                .child(
                    Button::new("dev-refresh", "Refresh")
                        .icon("refresh-cw")
                        .on_click(cx.listener(|this, _e, _w, cx| this.refresh_devices(cx))),
                )
                .child(
                    Button::new("dev-enroll", "Enroll Device")
                        .icon("plus")
                        .primary()
                        .on_click(cx.listener(|this, _e, w, cx| this.open_editor_new(w, cx))),
                ),
        );

    let mut children: Vec<AnyElement> = vec![
        header.into_any_element(),
        stat_row.into_any_element(),
        table.into_any_element(),
    ];
    if let Some(s) = scan {
        children.push(nearby_card(s, profiles, cx).into_any_element());
    }

    div()
        .font_family(UI_FONT)
        .flex()
        .flex_col()
        .gap_5()
        .children(children)
}

/// One endpoint row of the fleet table.
fn device_row(r: &DevRow, max_sessions: u32, cx: &mut Context<NexDeskApp>) -> Row {
    let index = r.index;
    let offline = matches!(r.reach, Some(None));
    let (status_label, status_color) = match r.reach {
        Some(Some(_)) => ("Online", ok()),
        Some(None) => ("Offline", dim()),
        None => ("Checking", muted()),
    };
    let latency = match r.reach {
        Some(Some(ms)) => {
            let color = if ms < 50 {
                accent()
            } else if ms < 150 {
                warn()
            } else {
                danger()
            };
            cell_meter(format!("{ms} ms"), ms as f32 / 200., color)
        }
        Some(None) => cell_text("no reply", dim(), true),
        None => cell_text("measuring", muted(), true),
    };
    let sessions = cell_meter(
        format!(
            "{} session{}",
            r.sessions,
            if r.sessions == 1 { "" } else { "s" }
        ),
        r.sessions as f32 / max_sessions as f32,
        ok(),
    );
    let security = div()
        .flex()
        .flex_col()
        .items_start()
        .gap(px(4.))
        .child(if r.pinned {
            tint_pill("Host key pinned", ok())
        } else {
            tint_pill("Not verified", muted())
        })
        .when(r.has_pw, |d| {
            d.child(cell_text("Password in vault", dim(), false))
        })
        .into_any_element();
    let address = div()
        .flex()
        .flex_col()
        .gap(px(3.))
        .child(cell_text(r.address.clone(), text(), true))
        .child(
            div()
                .text_size(px(11.))
                .text_color(dim())
                .child(format!("RDP · {}", r.port)),
        )
        .into_any_element();

    let (host_ping, host_wol) = (r.host.clone(), r.host.clone());
    let mut actions: Vec<AnyElement> = Vec::new();
    if offline {
        actions.push(
            row_action(
                format!("dev-wake-{index}"),
                "power",
                None,
                ActionKind::Warn,
                false,
                cx.listener(move |this, _e, _w, cx| this.wake_host(&host_wol, cx)),
            )
            .tooltip(|_w, cx| crate::components::dot_tooltip("Send Wake-on-LAN", warn(), cx))
            .into_any_element(),
        );
    }
    actions.push(
        row_action(
            format!("dev-remote-{index}"),
            "monitor",
            Some("Remote"),
            ActionKind::Primary,
            offline,
            cx.listener(move |this, _e, window, cx| {
                this.selected_profile = Some(index);
                this.state.selected = Some(index);
                this.open_password_dialog(window, cx);
            }),
        )
        .into_any_element(),
    );
    actions.push(
        row_action(
            format!("dev-ping-{index}"),
            "wifi",
            Some("Ping"),
            ActionKind::Quiet,
            false,
            cx.listener(move |this, _e, _w, cx| this.ping_host(&host_ping, cx)),
        )
        .into_any_element(),
    );

    Row::new(
        r.key(),
        vec![
            cell_title(r.name.clone(), format!("{} · {}", r.who, r.last_used)),
            security,
            address,
            latency,
            sessions,
            cell_status(status_label, status_color),
            cell_actions(actions),
        ],
    )
}

/// Card showing RDP-discovered computers in the nearby scan.
fn nearby_card(
    s: &nexdesk_core::discover::Scan,
    profiles: &[Profile],
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let running = !s.is_done();
    let (done, total) = s.progress();
    let results = s.results();
    let mut card = card().w_full().p_4().flex().flex_col().gap_3().child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(if running {
                        format!("Scanning… ({done}/{total})")
                    } else {
                        format!("Nearby scan — {} host(s) with RDP open", results.len())
                    }),
            )
            .child(toolbar_button_dyn(
                "scan-btn".into(),
                if running { "Stop" } else { "Scan network" },
                true,
                cx.listener(|this, _e, _w, cx| {
                    if let Some(ref scan) = this.scan {
                        if !scan.is_done() {
                            return;
                        }
                    }
                    this.scan = Some(nexdesk_core::discover::Scan::start());
                    cx.notify();
                }),
            )),
    );

    for (i, found) in results.iter().enumerate() {
        let host = found.ip.to_string();
        let idx = profiles.iter().position(|p| p.host.trim() == host.trim());
        card = card.child(
            div()
                .h(px(44.))
                .px_3()
                .rounded(px(10.))
                .bg(panel_2())
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .flex_1()
                        .text_sm()
                        .font_family("Monospace")
                        .child(host.clone()),
                )
                .child(match idx {
                    Some(idx) => toolbar_button_dyn(
                        format!("nearby-connect-{i}"),
                        "Connect",
                        true,
                        cx.listener(move |this, _e, window, cx| {
                            this.selected_profile = Some(idx);
                            this.state.selected = Some(idx);
                            this.open_password_dialog(window, cx);
                        }),
                    )
                    .into_any_element(),
                    None => toolbar_button_dyn(
                        format!("nearby-add-{i}"),
                        "Add connection",
                        true,
                        cx.listener(move |this, _e, window, cx| {
                            this.add_discovered(host.clone(), window, cx)
                        }),
                    )
                    .into_any_element(),
                }),
        );
    }

    if !running && s.total > 0 && results.is_empty() {
        card = card.child(div().text_xs().text_color(muted()).child(
            "Nothing found. The other computer must be on, awake and on this network, with Remote Desktop enabled and port 3389 allowed in its firewall.",
        ));
    }
    card
}
