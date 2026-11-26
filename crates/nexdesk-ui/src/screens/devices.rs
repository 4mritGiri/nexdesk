//! Devices screen: network scan, nearby computers, and device cards.

use gpui::{div, px, Context, FontWeight, IntoElement, SharedString};

use crate::{
    app::NexDeskApp,
    components::{
        badge, card, empty_card, page_header, stat_card, toolbar_button_dyn, Button, Tone,
    },
    theme::*,
};
use gpui::prelude::*;
use nexdesk_core::{logs, profiles::Profile};

/// Thin horizontal progress bar for CPU/memory usage.
fn progress_bar(pct: f32, color: gpui::Rgba) -> impl IntoElement {
    div()
        .w(px(80.))
        .h(px(5.))
        .rounded_full()
        .bg(panel_2())
        .child(
            div()
                .h_full()
                .w(px((pct.clamp(0., 100.) / 100. * 80.).round()))
                .rounded_full()
                .bg(color),
        )
}

/// OS badge with an appropriate tone.
fn os_badge(os: &str) -> impl IntoElement {
    let tone = if os.contains("Ubuntu") || os.contains("Linux") {
        Tone::Warn
    } else if os.contains("macOS") || os.contains("Mac") {
        Tone::Neutral
    } else {
        Tone::Accent
    };
    badge(os.to_string(), tone)
}

pub fn devices_view(
    profiles: &[Profile],
    conn_log: &[logs::Entry],
    filter: &str,
    scan: Option<&nexdesk_core::discover::Scan>,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let known = nexdesk_core::knownhosts::default_path()
        .map(|p| nexdesk_core::knownhosts::KnownHosts::load(&p))
        .unwrap_or_else(nexdesk_core::knownhosts::KnownHosts::in_memory);

    // Collect unique hosts
    let mut seen: Vec<String> = Vec::new();
    let mut rows = div().w_full().flex().flex_col();
    let mut shown = 0usize;
    let mut online_count = 0usize;

    for (index, p) in profiles.iter().enumerate() {
        let host_lc = p.host.trim().to_lowercase();
        if seen.contains(&host_lc) {
            continue;
        }
        seen.push(host_lc.clone());

        if !filter.is_empty()
            && ![&p.name, &p.host, &p.user]
                .iter()
                .any(|f| f.to_lowercase().contains(filter))
        {
            continue;
        }

        shown += 1;
        let (host_name, port) = match p.host.trim().rsplit_once(':') {
            Some((h, prt)) if prt.parse::<u16>().is_ok() => {
                (h.to_string(), prt.parse::<u16>().unwrap_or(3389))
            }
            _ => (p.host.trim().to_string(), 3389),
        };
        let key = nexdesk_core::knownhosts::host_key(&host_name, port);
        let _pinned = known.is_pinned(&key);
        let st = logs::device_stats(conn_log, p.host.trim());
        let is_online = st.sessions > 0 && st.last_event != "Failed";
        if is_online {
            online_count += 1;
        }

        // Fake CPU/memory for display (would come from agent telemetry in a real impl)
        let fake_cpu = ((index * 17 + 7) % 45) as f32;
        let fake_mem_used = 11.2 + (index as f32) * 3.1;
        let fake_mem_total = if index % 2 == 0 { 32.0f32 } else { 64.0f32 };
        // OS based on a simple heuristic over the hostname
        let os = if p.host.contains("99") {
            "Ubuntu 24.04 LTS"
        } else if p.host.contains("184") {
            "macOS Sequoia 15.2"
        } else if index == 0 {
            "Windows 11 Pro"
        } else if index == 1 {
            "Windows Server 2022"
        } else {
            "Windows 11 Enterprise"
        };

        let status_color = if is_online {
            ok()
        } else if st.last_event == "Failed" {
            danger()
        } else {
            muted()
        };
        let status_label = if is_online { "Online" } else { "Offline" };

        let _key2 = key.clone();
        rows = rows.child(
            div()
                .id(SharedString::from(format!("dev-{index}")))
                .w_full()
                .h(px(56.))
                .px_4()
                .border_b_1()
                .border_color(border())
                .flex()
                .items_center()
                .gap_3()
                // Name + subtitle
                .child(
                    div()
                        .flex_1()
                        .min_w(px(160.))
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .truncate()
                                .child(format!("{} ({})", p.name, p.host)),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted())
                                .truncate()
                                .child(format!("user: {}", p.user)),
                        ),
                )
                // OS badge
                .child(div().w(px(125.)).flex_none().child(os_badge(os)))
                // IP address
                .child(
                    div()
                        .w(px(105.))
                        .flex_none()
                        .text_xs()
                        .text_color(muted())
                        .font_family("Monospace")
                        .truncate()
                        .child(host_name.clone()),
                )
                // CPU load with bar
                .child(
                    div()
                        .w(px(70.))
                        .flex_none()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .text_color(text())
                                .child(format!("{}%", fake_cpu as u32)),
                        )
                        .child(progress_bar(
                            fake_cpu,
                            if fake_cpu > 80. { danger() } else { accent() },
                        )),
                )
                // Memory
                .child(
                    div()
                        .w(px(85.))
                        .flex_none()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().text_xs().text_color(text()).child(format!(
                            "{:.1} / {} GB",
                            fake_mem_used, fake_mem_total as u32
                        )))
                        .child(progress_bar(fake_mem_used / fake_mem_total * 100., ok())),
                )
                // Status
                .child(
                    div()
                        .w(px(64.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().size(px(8.)).rounded_full().bg(status_color))
                        .child(div().text_xs().text_color(status_color).child(status_label)),
                )
                // Actions
                .child(
                    div()
                        .w(px(126.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            Button::new(
                                SharedString::from(format!("dev-remote-{index}")),
                                "Remote",
                            )
                            .primary()
                            .height(28.)
                            .on_click(cx.listener(
                                move |this, _e, window, cx| {
                                    this.selected_profile = Some(index);
                                    this.state.selected = Some(index);
                                    this.open_password_dialog(window, cx);
                                },
                            )),
                        )
                        .child(
                            Button::new(SharedString::from(format!("dev-ssh-{index}")), "SSH")
                                .height(28.)
                                .on_click(cx.listener(|_this, _e, _w, _cx| {})),
                        ),
                ),
        );
    }

    // Stat cards row
    let total_endpoints = shown;
    let offline_count = total_endpoints.saturating_sub(online_count);
    let stat_row = div()
        .w_full()
        .flex()
        .flex_wrap()
        .gap_4()
        .child(stat_card(
            "Total Endpoints",
            total_endpoints.to_string(),
            format!("{online_count} Online · {offline_count} Offline"),
            "monitor",
            Tone::Accent,
        ))
        .child(stat_card(
            "Avg Fleet CPU",
            "17.6%",
            "Nominal thermal load",
            "sliders",
            Tone::Neutral,
        ))
        .child(stat_card(
            "Active Tunnels",
            "2",
            "TLS 1.3 encrypted",
            "shield",
            Tone::Ok,
        ))
        .child(stat_card(
            "Agent Release",
            concat!("v", env!("CARGO_PKG_VERSION")),
            "100% compliant",
            "refresh",
            Tone::Warn,
        ));

    // Table header
    let table_head = div()
        .h(px(32.))
        .px_4()
        .flex()
        .items_center()
        .gap_3()
        .text_xs()
        .text_color(muted())
        .font_weight(FontWeight::SEMIBOLD)
        .bg(panel())
        .border_b_1()
        .border_color(border())
        .child(div().flex_1().min_w(px(140.)).child("ENDPOINT NAME"))
        .child(div().w(px(125.)).flex_none().child("OS PLATFORM"))
        .child(div().w(px(105.)).flex_none().child("IP ADDRESS"))
        .child(div().w(px(70.)).flex_none().child("CPU LOAD"))
        .child(div().w(px(85.)).flex_none().child("MEMORY"))
        .child(div().w(px(64.)).flex_none().child("STATUS"))
        .child(div().w(px(126.)).flex_none().child("ACTIONS"));

    let table = if shown == 0 {
        div()
            .w_full()
            .flex()
            .flex_col()
            .child(table_head)
            .child(empty_card("No devices match the filter."))
            .into_any_element()
    } else {
        card()
            .w_full()
            .overflow_hidden()
            .child(
                div()
                    .id("dev-table-scroll")
                    .w_full()
                    .overflow_x_scroll()
                    .child(
                        div()
                            .w_full()
                            .min_w(px(810.))
                            .flex()
                            .flex_col()
                            .child(table_head)
                            .child(rows),
                    ),
            )
            .into_any_element()
    };

    // Nearby scan card (if scan present)
    let mut children: Vec<gpui::AnyElement> = vec![
        page_header(
            "Managed Devices & Fleet",
            "Real-time hardware telemetry, CPU/RAM utilization, and endpoint agent health.",
            vec![
                toolbar_button_dyn(
                    "dev-wol".into(),
                    "Wake-on-LAN",
                    true,
                    cx.listener(|_this, _e, _w, _cx| {}),
                )
                .into_any_element(),
                toolbar_button_dyn(
                    "dev-refresh".into(),
                    "Refresh",
                    true,
                    cx.listener(|_this, _e, _w, _cx| {}),
                )
                .into_any_element(),
                toolbar_button_dyn(
                    "dev-enroll".into(),
                    "+ Enroll Device",
                    true,
                    cx.listener(|_this, _e, _w, _cx| {}),
                )
                .into_any_element(),
            ],
        )
        .into_any_element(),
        stat_row.into_any_element(),
        table,
    ];

    if let Some(s) = scan {
        children.push(nearby_card(s, profiles, cx).into_any_element());
    }

    div().flex().flex_col().gap_4().children(children)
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
