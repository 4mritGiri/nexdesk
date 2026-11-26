//! Devices screen: network scan, nearby computers, and device cards.

use gpui::{div, px, Context, FontWeight, IntoElement, SharedString};

use crate::{
    app::NexDeskApp,
    components::{badge, card, empty_card, page_header, stat_card, toolbar_button_dyn, Tone},
    theme::*,
};
use gpui::prelude::*;
use nexdesk_core::{logs, logs::Level as LogLevel, profiles::Profile};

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

    // One row per computer (several saved connections may point at the same host).
    let mut seen: Vec<String> = Vec::new();
    let mut list = div().w_full().flex().flex_col();
    let mut shown = 0;
    let (mut pinned_count, mut sessions_total) = (0usize, 0usize);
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
        let (name, port) = match p.host.trim().rsplit_once(':') {
            Some((h, port)) if port.parse::<u16>().is_ok() => {
                (h.to_string(), port.parse::<u16>().unwrap_or(3389))
            }
            _ => (p.host.trim().to_string(), 3389),
        };
        let key = nexdesk_core::knownhosts::host_key(&name, port);
        let pinned = known.is_pinned(&key);
        let st = logs::device_stats(conn_log, p.host.trim());
        let last = if st.last_ts_ms == 0 {
            "Never connected".to_string()
        } else {
            format!("{} · {}", logs::format_time(st.last_ts_ms), st.last_event)
        };
        let key2 = key.clone();
        pinned_count += usize::from(pinned);
        sessions_total += st.sessions as usize;
        list = list.child(
            div()
                .id(SharedString::from(format!("dev-{index}")))
                .w_full()
                .h(px(64.))
                .px_4()
                .border_b_1()
                .border_color(border())
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .flex_none()
                        .size(px(10.))
                        .rounded_full()
                        .bg(if st.last_event == "Failed" { danger() } else if st.sessions > 0 { dot_max() } else { dim() }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(p.host.clone()))
                        .child(div().text_xs().text_color(muted()).child(format!("{} · {}", p.name, p.user))),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_xs()
                        .text_color(muted())
                        .child(div().child(last))
                        .child(div().child(format!("{} session(s)", st.sessions))),
                )
                .child(badge(
                    if pinned { "Pinned" } else { "Unverified" },
                    if pinned { Tone::Ok } else { Tone::Neutral },
                ))
                .child(toolbar_button_dyn(
                    format!("dev-connect-{index}"),
                    "Connect",
                    true,
                    cx.listener(move |this, _e, window, cx| {
                        this.selected_profile = Some(index);
                        this.state.selected = Some(index);
                        this.open_password_dialog(window, cx);
                    }),
                ))
                .when(pinned, |d| {
                    d.child(toolbar_button_dyn(
                        format!("dev-forget-{index}"),
                        "Forget key",
                        true,
                        cx.listener(move |this, _e, _w, cx| {
                            if let Some(path) = nexdesk_core::knownhosts::default_path() {
                                let mut k = nexdesk_core::knownhosts::KnownHosts::load(&path);
                                let _ = k.forget(&key2);
                                logs::alarm(LogLevel::Info, "Pinned certificate forgotten", &key2, "removed by user from Devices");
                            }
                            this.state.status = "Pinned certificate removed. You will be asked again on the next connection.".into();
                            cx.notify();
                        }),
                    ))
                }),
        );
    }
    let total = shown;
    if shown == 0 {
        list = list.child(empty_card(
            "No devices yet. Computers appear here once you save a connection.",
        ));
    }
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_4()
        .child(page_header(
            "Managed Devices",
            "Computers you have connections to, with last activity and certificate status.",
            Vec::new(),
        ))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_4()
                .child(stat_card(
                    "Total endpoints",
                    total.to_string(),
                    "From saved connections",
                    "devices",
                    Tone::Accent,
                ))
                .child(stat_card(
                    "Pinned certificates",
                    pinned_count.to_string(),
                    "TLS trust on first use",
                    "shield",
                    Tone::Ok,
                ))
                .child(stat_card(
                    "Sessions logged",
                    sessions_total.to_string(),
                    "Across all devices",
                    "sessions",
                    Tone::Neutral,
                ))
                .child(stat_card(
                    "Release",
                    format!("v{}", env!("CARGO_PKG_VERSION")),
                    "This build",
                    "zap",
                    Tone::Warn,
                )),
        )
        .child(card().w_full().flex().flex_col().child(list))
        .child(nearby_card(scan, profiles, cx))
}

/// "Computers on this network with Remote Desktop enabled", found by probing port 3389.
#[allow(clippy::too_many_arguments)]
pub fn nearby_card(
    scan: Option<&nexdesk_core::discover::Scan>,
    profiles: &[Profile],
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let running = scan.map(|s| !s.is_done()).unwrap_or(false);
    let status = match scan {
        None => {
            "Look for computers on your network that accept Remote Desktop connections (port 3389)."
                .to_string()
        }
        Some(s) if running => {
            let (a, b) = s.progress();
            format!("Scanning your network... {a}/{b}")
        }
        Some(s) if s.total == 0 => "No network connection found.".to_string(),
        Some(s) => format!(
            "Scan finished: {} computer(s) with Remote Desktop found.",
            s.results().len()
        ),
    };
    let mut card = div()
        .w_full()
        .p_4()
        .rounded(px(12.))
        .bg(panel())
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("Nearby computers"),
                        )
                        .child(div().text_xs().text_color(muted()).child(status)),
                )
                .child(toolbar_button_dyn(
                    "scan-network".into(),
                    if running {
                        "Scanning..."
                    } else if scan.is_some() {
                        "Scan again"
                    } else {
                        "Scan network"
                    },
                    !running,
                    cx.listener(|this, _e, _w, cx| {
                        this.scan = Some(nexdesk_core::discover::Scan::start());
                        nexdesk_core::logs::console(
                            LogLevel::Info,
                            "discover",
                            "network scan started (TCP 3389, local subnet)",
                        );
                        cx.notify();
                    }),
                )),
        );
    if let Some(s) = scan {
        for (i, f) in s.results().into_iter().enumerate() {
            let ip = f.ip.to_string();
            let saved = profiles.iter().position(|p| {
                let h = p.host.trim();
                h == ip
                    || h.strip_suffix(":3389") == Some(ip.as_str())
                    || f.name
                        .as_deref()
                        .map(|n| n.eq_ignore_ascii_case(h))
                        .unwrap_or(false)
            });
            let title = f.name.clone().unwrap_or_else(|| ip.clone());
            let sub = match (&f.name, f.is_self) {
                (_, true) => format!("{ip} · this computer"),
                (Some(_), _) => ip.clone(),
                _ => "no name published".to_string(),
            };
            let host = ip.clone();
            card = card.child(
                div()
                    .id(SharedString::from(format!("nearby-{i}")))
                    .w_full()
                    .h(px(48.))
                    .px_3()
                    .rounded(px(8.))
                    .bg(panel_2())
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(div().flex_none().size(px(8.)).rounded_full().bg(dot_max()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .child(div().text_sm().child(title))
                            .child(div().text_xs().text_color(muted()).child(sub)),
                    )
                    .child(match saved {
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
        if !running && s.total > 0 && s.results().is_empty() {
            card = card.child(div().text_xs().text_color(muted()).child(
                "Nothing found. The other computer must be on, awake and on this network, with Remote Desktop enabled (Windows Pro/Enterprise/Server, not Home) and port 3389 allowed in its firewall.",
            ));
        }
    }
    card
}
