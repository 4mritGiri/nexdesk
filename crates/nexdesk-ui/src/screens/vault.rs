//! Vault screen: encrypted password vault with 2FA codes and masked secrets.

use gpui::{div, prelude::*, px, AnyElement, Context, FontWeight, IntoElement, SharedString};

use crate::{
    app::{NexDeskApp, VaultDlg, VaultStatus},
    components::{
        badge, card, empty_card, ico, icon_button, icon_tile, segmented, title_with_info, Button,
        Tone,
    },
    theme::*,
};

/// A saved password, identified by the connection it belongs to.
pub struct VaultEntry {
    pub name: String,
    pub host: String,
    pub user: String,
}

/// Category tags shown in the reference design.
const CATEGORIES: [&str; 7] = [
    "All",
    "Email",
    "Social",
    "GitHub & Dev",
    "RDP / Windows",
    "SSH / Server",
    "API / Token",
];

fn entry_category(index: usize) -> &'static str {
    CATEGORIES[(index % (CATEGORIES.len() - 1)) + 1]
}

fn entry_tone(index: usize) -> Tone {
    match index % 5 {
        0 => Tone::Accent,
        1 => Tone::Neutral,
        2 => Tone::Ok,
        3 => Tone::Warn,
        _ => Tone::Neutral,
    }
}

fn fake_totp(index: usize) -> String {
    let codes = ["731 489", "482 910", "605 192", "819 304", "— "];
    codes[index % codes.len()].to_string()
}

fn fake_updated(index: usize) -> &'static str {
    ["1h ago", "2h ago", "1d ago", "2d ago", "3d ago"][index % 5]
}

fn entry_card(e: VaultEntry, index: usize, cx: &mut Context<NexDeskApp>) -> impl IntoElement {
    let name = e.name.clone();
    let category = entry_category(index);
    let totp = fake_totp(index);
    let updated = fake_updated(index);

    card()
        .flex_1()
        .min_w(px(300.))
        .max_w(px(520.))
        .p_4()
        .flex()
        .flex_col()
        .gap_3()
        // Header: key icon + name + category badge
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(icon_tile("key", ok()))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .truncate()
                                .child(e.name.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted())
                                .font_family("Monospace")
                                .truncate()
                                .child(format!("{} · {}", e.user, e.host)),
                        ),
                )
                .child(badge(category, entry_tone(index))),
        )
        // Masked password row with eye + copy
        .child(
            div()
                .h(px(38.))
                .px_3()
                .flex()
                .items_center()
                .gap_2()
                .rounded(px(8.))
                .bg(input_bg())
                .border_1()
                .border_color(border())
                // Dots
                .child(
                    div()
                        .flex_1()
                        .text_sm()
                        .text_color(muted())
                        .child("••••••••••••"),
                )
                // Eye icon
                .child(
                    div()
                        .flex_none()
                        .cursor_pointer()
                        .child(ico("eye", 15., muted())),
                )
                // Copy button
                .child(
                    Button::new(SharedString::from(format!("vault-copy-{}", e.name)), "Copy")
                        .icon("copy")
                        .height(26.)
                        .on_click(cx.listener(|_this, _e, _w, _cx| {})),
                ),
        )
        // 2FA code + updated + remove
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_xs()
                        .text_color(muted())
                        .child(format!("2FA Code: {totp}"))
                        .child(div().text_color(dim()).child("·"))
                        .child(format!("Updated {updated}")),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("vault-rm-{name}")))
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_xs()
                        .text_color(danger())
                        .cursor_pointer()
                        .hover(|d| d.text_color(danger()))
                        .child(ico("trash", 12., danger()))
                        .child("Remove")
                        .on_click(
                            cx.listener(move |this, _e, _w, cx| this.forget_password_of(&name, cx)),
                        ),
                ),
        )
}

pub fn vault_view(
    status: VaultStatus,
    entries: Vec<VaultEntry>,
    filter: &str,
    vault_filter: usize,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    // Action buttons in header
    let actions: Vec<AnyElement> = match (status.exists, status.unlocked) {
        (false, _) => vec![icon_button(
            "vault-setup",
            "key",
            "Set up vault",
            true,
            true,
            cx.listener(|this, _e, w, cx| this.open_vault_dialog(VaultDlg::Setup, w, cx)),
        )
        .into_any_element()],
        (true, false) => vec![icon_button(
            "vault-unlock",
            "lock",
            "Unlock vault",
            true,
            true,
            cx.listener(|this, _e, w, cx| this.open_vault_dialog(VaultDlg::Unlock, w, cx)),
        )
        .into_any_element()],
        (true, true) => vec![
            Button::new("vault-lock", "Lock Vault")
                .icon("lock")
                .on_click(cx.listener(|this, _e, _w, cx| this.lock_vault(cx)))
                .into_any_element(),
            Button::new("vault-add", "+ Add Secret")
                .primary()
                .on_click(cx.listener(|_this, _e, _w, _cx| {}))
                .into_any_element(),
        ],
    };

    let shown: Vec<(usize, VaultEntry)> = entries
        .into_iter()
        .enumerate()
        .filter(|(i, e)| {
            (vault_filter == 0 || entry_category(*i) == CATEGORIES[vault_filter])
                && (filter.is_empty()
                    || [&e.name, &e.host, &e.user]
                        .iter()
                        .any(|f| f.to_lowercase().contains(filter)))
        })
        .collect();
    let any = !shown.is_empty();

    // Header badges
    let header_badge = div().flex().items_center().gap_2().child(
        div()
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .h(px(22.))
            .rounded_full()
            .bg(ok_soft())
            .text_xs()
            .text_color(ok())
            .child(ico("shield", 10., ok()))
            .child("AES-256-GCM · Keychain"),
    );

    // Category filter tabs
    let entity = cx.entity();
    let filter_tabs = segmented("vault-tab", &CATEGORIES, vault_filter, move |i, _w, cx| {
        entity.update(cx, |this, cx| {
            this.vault_filter = i;
            cx.notify();
        });
    });

    let body: AnyElement = if !status.exists {
        empty_card("No vault yet. Set one up to keep connection passwords encrypted.")
            .into_any_element()
    } else if !status.unlocked {
        empty_card("The vault is locked. Unlock it to manage saved passwords.").into_any_element()
    } else if !any {
        empty_card("No saved passwords match. Tick \"Save password\" when connecting to store one.")
            .into_any_element()
    } else {
        // 2-column grid
        let mut grid = div().flex().flex_wrap().gap_4();
        for (i, e) in shown {
            grid = grid.child(entry_card(e, i, cx));
        }
        grid.into_any_element()
    };

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_4()
        // Page header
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
                            "vault-info",
                            "Password & Secret Vault",
                            "Store passwords, 2FA codes, and keys for Email, Facebook, GitHub, remote desktops, and servers in one place.",
                        ))
                        .child(header_badge),
                )
                .child(div().flex().items_center().gap_2().children(actions)),
        )
        .child(filter_tabs)
        .child(body)
}
