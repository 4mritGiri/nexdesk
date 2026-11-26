//! Vault screen: connection passwords held in the encrypted vault.
//! Secrets are never rendered; the page only shows which connections have one saved.

use gpui::{div, prelude::*, px, AnyElement, Context, FontWeight, IntoElement, SharedString};

use crate::{
    app::{NexDeskApp, VaultDlg, VaultStatus},
    components::{badge, card, empty_card, ico, icon_button, icon_tile, page_header, Button, Tone},
    theme::*,
};

/// A saved password, identified by the connection it belongs to.
pub struct VaultEntry {
    pub name: String,
    pub host: String,
    pub user: String,
}

fn entry_card(e: VaultEntry, cx: &mut Context<NexDeskApp>) -> impl IntoElement {
    let name = e.name.clone();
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
                .child(badge("RDP / Windows", Tone::Neutral)),
        )
        .child(
            div()
                .h(px(40.))
                .px_3()
                .flex()
                .items_center()
                .gap_2()
                .rounded(px(10.))
                .bg(input_bg())
                .border_1()
                .border_color(border())
                .text_color(dim())
                .child(ico("lock", 14., ok()))
                .child(div().flex_1().child("\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}"))
                .child(badge("Encrypted", Tone::Ok)),
        )
        .child(
            div().flex().justify_end().child(
                Button::new(SharedString::from(format!("vault-forget-{name}")), "Forget")
                    .icon("trash")
                    .variant(crate::components::Variant::Danger)
                    .on_click(cx.listener(move |this, _e, _w, cx| {
                        this.forget_password_of(&name, cx)
                    })),
            ),
        )
}

pub fn vault_view(
    status: VaultStatus,
    entries: Vec<VaultEntry>,
    filter: &str,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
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
        (true, true) => vec![icon_button(
            "vault-lock",
            "lock",
            "Lock vault",
            false,
            true,
            cx.listener(|this, _e, _w, cx| this.lock_vault(cx)),
        )
        .into_any_element()],
    };

    let mut grid = div().flex().flex_wrap().gap_4();
    let shown: Vec<VaultEntry> = entries
        .into_iter()
        .filter(|e| {
            filter.is_empty()
                || [&e.name, &e.host, &e.user]
                    .iter()
                    .any(|f| f.to_lowercase().contains(filter))
        })
        .collect();
    let any = !shown.is_empty();
    for e in shown {
        grid = grid.child(entry_card(e, cx));
    }

    let body: AnyElement = if !status.exists {
        empty_card("No vault yet. Set one up to keep connection passwords encrypted.")
            .into_any_element()
    } else if !status.unlocked {
        empty_card("The vault is locked. Unlock it to manage saved passwords.").into_any_element()
    } else if !any {
        empty_card("No saved passwords match. Tick \"Save password\" when connecting to store one.")
            .into_any_element()
    } else {
        grid.into_any_element()
    };

    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(page_header(
            "Password Vault",
            "Passwords saved for your connections, encrypted with XChaCha20-Poly1305 and an Argon2id master key.",
            actions,
        ))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(badge(
                    if status.unlocked { "Unlocked" } else { "Locked" },
                    if status.unlocked { Tone::Ok } else { Tone::Warn },
                ))
                .child(
                    div()
                        .text_xs()
                        .text_color(muted())
                        .child(format!("{} saved password(s)", status.count)),
                ),
        )
        .child(body)
}
