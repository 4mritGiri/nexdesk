//! Custom Clients screen: organisations managed by the operator, filtered by service tier.

use gpui::{div, prelude::*, px, AnyElement, Context, FontWeight, IntoElement, SharedString};

use crate::{
    app::NexDeskApp,
    components::{
        badge, card, empty_card, ico, icon_button, icon_tile, page_header, segmented, Button, Tone,
        Variant,
    },
    theme::*,
};
use nexdesk_core::clients::{Client, Tier};

/// Labels of the tier filter; index 0 shows everything, index N shows `Tier::ALL[N - 1]`.
pub const FILTERS: [&str; 4] = ["All", "Enterprise SLA", "Managed", "Retainer"];

pub fn tier_of_filter(index: usize) -> Option<Tier> {
    index.checked_sub(1).and_then(|i| Tier::ALL.get(i).copied())
}

fn client_card(c: &Client, pending_delete: bool, cx: &mut Context<NexDeskApp>) -> impl IntoElement {
    let name = c.name.clone();
    let tone = if c.tier == Tier::Enterprise {
        Tone::Accent
    } else {
        Tone::Neutral
    };
    card()
        .w(px(420.))
        .flex_none()
        .p_4()
        .flex()
        .flex_col()
        .gap_3()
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
                        .child(div().text_xs().text_color(muted()).truncate().child(
                            if c.contact.is_empty() {
                                "No contact".to_string()
                            } else {
                                c.contact.clone()
                            },
                        )),
                )
                .child(badge(c.tier.label(), tone)),
        )
        .child(
            div()
                .flex()
                .gap_4()
                .text_xs()
                .text_color(muted())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(ico("monitor", 14., icon()))
                        .child(div().font_family("Monospace").child(c.host.clone())),
                )
                .child(div().child(if c.region.is_empty() {
                    "Region not set".into()
                } else {
                    c.region.clone()
                }))
                .child(div().child(format!("{} endpoints", c.endpoints))),
        )
        .child(
            div().flex().justify_end().child(
                Button::new(
                    SharedString::from(format!("client-del-{name}")),
                    if pending_delete {
                        "Confirm delete"
                    } else {
                        "Remove"
                    },
                )
                .icon("trash")
                .variant(Variant::Danger)
                .on_click(cx.listener(move |this, _e, _w, cx| this.remove_client(&name, cx))),
            ),
        )
}

pub fn clients_view(
    clients: &[Client],
    tier_filter: usize,
    pending_delete: Option<&str>,
    filter: &str,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let wanted = tier_of_filter(tier_filter);
    let shown: Vec<&Client> = clients
        .iter()
        .filter(|c| wanted.map_or(true, |t| c.tier == t))
        .filter(|c| {
            filter.is_empty()
                || [&c.name, &c.contact, &c.host, &c.region]
                    .iter()
                    .any(|f| f.to_lowercase().contains(filter))
        })
        .collect();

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
            grid = grid.child(client_card(c, pending_delete == Some(c.name.as_str()), cx));
        }
        grid.into_any_element()
    };

    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(page_header(
            "Custom Clients",
            "Organisations you manage, their service tier, primary host and endpoint count.",
            vec![icon_button(
                "client-add",
                "plus",
                "Add client",
                true,
                true,
                cx.listener(|this, _e, w, cx| this.open_client_dialog(w, cx)),
            )
            .into_any_element()],
        ))
        .child(segmented("client-tier", &FILTERS, tier_filter, {
            let entity = cx.entity();
            move |i, _w, cx| entity.update(cx, |this, cx| this.set_client_filter(i, cx))
        }))
        .child(body)
}
