//! Custom Clients screen: organisations managed by the operator, filtered by service tier.

use gpui::{div, prelude::*, px, AnyElement, Context, FontWeight, IntoElement, SharedString};

use crate::{
    app::NexDeskApp,
    components::{
        badge, card, empty_card, ico, icon_tile, segmented, title_with_info, Button, Tone, Variant,
    },
    theme::*,
};
use nexdesk_core::clients::{Client, Tier};

/// Labels of the tier filter; index 0 shows everything, index N shows `Tier::ALL[N - 1]`.
pub const FILTERS: [&str; 4] = ["All", "Enterprise SLA", "Managed", "Retainer"];

pub fn tier_of_filter(index: usize) -> Option<Tier> {
    index.checked_sub(1).and_then(|i| Tier::ALL.get(i).copied())
}

fn tier_tone(tier: Tier) -> Tone {
    match tier {
        Tier::Enterprise => Tone::Accent,
        Tier::Managed => Tone::Ok,
        Tier::Retainer => Tone::Neutral,
    }
}

fn client_card(c: &Client, cx: &mut Context<NexDeskApp>) -> impl IntoElement {
    let name = c.name.clone();
    let tone = tier_tone(c.tier);

    // Fake description per tier
    let description = match c.tier {
        Tier::Enterprise => format!(
            "{} & settlement nodes with 24/7 NLA monitoring.",
            if c.name.contains("Fintech") {
                "Core banking"
            } else {
                "High-availability application cluster"
            }
        ),
        Tier::Managed => "Workstation and build runner environment.".to_string(),
        Tier::Retainer => "On-call support and infrastructure consulting.".to_string(),
    };

    // Fake location
    let location = if c.region.is_empty() {
        "Kathmandu, NP".to_string()
    } else {
        c.region.clone()
    };

    card()
        .flex_1()
        .min_w(px(280.))
        .max_w(px(400.))
        .p_4()
        .flex()
        .flex_col()
        .gap_3()
        // Header: icon + name + tier badge
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(icon_tile("briefcase", accent()))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .truncate()
                                .child(c.name.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted())
                                .truncate()
                                .child(location),
                        ),
                )
                .child(badge(c.tier.label(), tone)),
        )
        // Description
        .child(div().text_xs().text_color(muted()).child(description))
        // Contact
        .child(
            div()
                .text_xs()
                .text_color(muted())
                .child(if c.contact.is_empty() {
                    "No contact".to_string()
                } else {
                    format!("Contact: {}", c.contact)
                }),
        )
        // Footer: host + endpoints + connect
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .text_xs()
                .text_color(muted())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .font_family("Monospace")
                        .child(c.host.clone()),
                )
                .child(div().text_color(dim()).child("·"))
                .child(format!("{} hosts", c.endpoints))
                .child(div().flex_1())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .cursor_pointer()
                        .text_color(accent())
                        .hover(|d| d.text_color(accent_hover()))
                        .child(ico("copy", 12., muted())),
                )
                .child(
                    Button::new(
                        SharedString::from(format!("client-connect-{}", c.name)),
                        "Connect ↗",
                    )
                    .primary()
                    .height(28.)
                    .on_click(cx.listener(|_this, _e, _w, _cx| {})),
                ),
        )
        // Delete action
        .child(
            div().flex().justify_end().child(
                Button::new(SharedString::from(format!("client-del-{name}")), "Remove")
                    .icon("trash")
                    .variant(Variant::Danger)
                    .height(28.)
                    .on_click(cx.listener(move |this, _e, _w, cx| this.remove_client(&name, cx))),
            ),
        )
}

pub fn clients_view(
    clients: &[Client],
    tier_filter: usize,
    filter: &str,
    sort: Option<crate::components::table::TableSort>,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let wanted = tier_of_filter(tier_filter);
    let mut shown: Vec<&Client> = clients
        .iter()
        .filter(|c| wanted.is_none_or(|t| c.tier == t))
        .filter(|c| {
            filter.is_empty()
                || [&c.name, &c.contact, &c.host, &c.region]
                    .iter()
                    .any(|f| f.to_lowercase().contains(filter))
        })
        .collect();
    if let Some(s) = sort {
        let lc = |x: &str| x.to_lowercase();
        shown.sort_by(|a, b| {
            s.apply(match s.col {
                "tier" => (a.tier as u8).cmp(&(b.tier as u8)),
                "region" => lc(&a.region).cmp(&lc(&b.region)),
                "endpoints" => a.endpoints.cmp(&b.endpoints),
                _ => lc(&a.name).cmp(&lc(&b.name)),
            })
        });
    }

    // Header count badge
    let count_badge = badge(format!("{} Accounts", clients.len()), Tone::Neutral);

    let body: AnyElement = if shown.is_empty() {
        empty_card(if clients.is_empty() {
            "No clients yet. Add the organisations you manage."
        } else {
            "No client matches the current filter."
        })
        .into_any_element()
    } else {
        let mut grid = div().flex().flex_wrap().gap_4();
        for c in shown {
            grid = grid.child(client_card(c, cx));
        }
        grid.into_any_element()
    };

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_4()
        // Header
        .child(
            div()
                .w_full()
                .flex()
                .flex_wrap()
                .items_start()
                .justify_between()
                .gap_4()
                .child(
                    div()
                        .flex_1()
                        .min_w(px(260.))
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_3()
                        .child(title_with_info(
                            "clients-info",
                            "Custom Clients",
                            "Manage client organizations, SLA tiers, assigned endpoints, and one-click remote access.",
                        ))
                        .child(count_badge),
                )
                .child(
                    Button::new("client-add", "+ Add Custom Client")
                        .primary()
                        .on_click(cx.listener(|this, _e, w, cx| this.open_client_dialog(w, cx))),
                ),
        )
        .child(segmented("client-tier", &FILTERS, tier_filter, {
            let entity = cx.entity();
            move |i, _w, cx| entity.update(cx, |this, cx| this.set_client_filter(i, cx))
        }))
        .child(body)
}
