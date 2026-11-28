//! Vault screen: encrypted passwords, tokens and 2FA codes.

use gpui::{div, prelude::*, px, AnyElement, Context, FontWeight, IntoElement, SharedString};

use crate::{
    app::{CopyWhat, NexDeskApp, VaultDlg, VaultStatus, SECRET_CATEGORIES},
    components::{
        badge, empty_card, ico, icon_button, icon_tile, segmented_labels, title_with_info, Button,
        Tone,
    },
    screens::connections::relative_age,
    theme::*,
};

/// One entry on the Vault screen: a free-standing secret or a connection's saved password.
pub struct VaultCard {
    /// `i:<id>` for a secret, `c:<connection>` for a connection password.
    pub key: String,
    /// Secret id when the entry can be edited here.
    pub editable: Option<String>,
    pub title: String,
    pub subtitle: String,
    pub category: String,
    /// The password in clear text, only while the eye is on.
    pub revealed: Option<String>,
    /// Current 2FA code and seconds until it changes.
    pub code: Option<(String, u64)>,
    pub updated_ms: Option<u64>,
}

fn category_tone(category: &str) -> Tone {
    match SECRET_CATEGORIES.iter().position(|c| *c == category) {
        Some(0) => Tone::Accent,
        Some(1) => Tone::Neutral,
        Some(2) => Tone::Ok,
        Some(3) => Tone::Warn,
        Some(4) => Tone::Accent,
        _ => Tone::Neutral,
    }
}

fn group_code(code: &str) -> String {
    let half = code.len() / 2;
    format!("{} {}", &code[..half], &code[half..])
}

fn small_link(
    id: SharedString,
    icon: &'static str,
    label: &'static str,
    danger_tone: bool,
) -> gpui::Stateful<gpui::Div> {
    let color = if danger_tone { danger() } else { muted() };
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_1()
        .text_xs()
        .text_color(color)
        .cursor_pointer()
        .hover(|d| d.text_color(if danger_tone { danger() } else { text() }))
        .child(ico(icon, 12., color))
        .child(label)
}

fn entry_card(c: VaultCard, cx: &mut Context<NexDeskApp>) -> impl IntoElement {
    let key = c.key.clone();
    let shown = c.revealed.is_some();
    let dots = "••••••••••••";
    let updated = c
        .updated_ms
        .filter(|t| *t > 0)
        .map(|t| format!("Updated {}", relative_age(t)))
        .unwrap_or_else(|| "Saved with the connection".to_string());

    let (k_eye, k_copy, k_user, k_code, k_rm) = (
        key.clone(),
        key.clone(),
        key.clone(),
        key.clone(),
        key.clone(),
    );
    let title_rm = c.title.clone();

    let mut card = crate::components::card()
        .flex_1()
        .min_w(px(300.))
        .max_w(px(520.))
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
                                .child(c.title.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted())
                                .font_family("Monospace")
                                .truncate()
                                .child(if c.subtitle.is_empty() {
                                    "no user or site".to_string()
                                } else {
                                    c.subtitle.clone()
                                }),
                        ),
                )
                .child(badge(c.category.clone(), category_tone(&c.category))),
        )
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
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .when(shown, |d| d.font_family("Monospace"))
                        .text_color(if shown { text() } else { muted() })
                        .child(c.revealed.clone().unwrap_or_else(|| dots.to_string())),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("vault-eye-{key}")))
                        .flex_none()
                        .size(px(26.))
                        .rounded(px(6.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(hover()))
                        .on_click(cx.listener(move |this, _e, _w, cx| {
                            this.toggle_secret_reveal(&k_eye, cx)
                        }))
                        .child(ico(if shown { "eye-off" } else { "eye" }, 15., muted())),
                )
                .child(
                    Button::new(SharedString::from(format!("vault-copy-{key}")), "Copy")
                        .icon("copy")
                        .height(26.)
                        .on_click(cx.listener(move |this, _e, _w, cx| {
                            this.copy_vault_value(&k_copy, CopyWhat::Password, cx)
                        })),
                ),
        );

    if let Some((code, left)) = c.code.clone() {
        card = card.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .text_xs()
                .child(div().text_color(muted()).child("2FA code"))
                .child(
                    div()
                        .font_family("Monospace")
                        .font_weight(FontWeight::BOLD)
                        .text_sm()
                        .text_color(if left <= 5 { warn() } else { ok() })
                        .child(group_code(&code)),
                )
                .child(div().text_color(dim()).child(format!("{left}s")))
                .child(div().flex_1())
                .child(
                    small_link(
                        SharedString::from(format!("vault-code-{key}")),
                        "copy",
                        "Copy code",
                        false,
                    )
                    .on_click(cx.listener(move |this, _e, _w, cx| {
                        this.copy_vault_value(&k_code, CopyWhat::Code, cx)
                    })),
                ),
        );
    }

    card.child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(div().text_xs().text_color(muted()).child(updated))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        small_link(
                            SharedString::from(format!("vault-user-{key}")),
                            "user",
                            "Copy user",
                            false,
                        )
                        .on_click(cx.listener(move |this, _e, _w, cx| {
                            this.copy_vault_value(&k_user, CopyWhat::Username, cx)
                        })),
                    )
                    .when_some(c.editable.clone(), |d, id| {
                        d.child(
                            small_link(
                                SharedString::from(format!("vault-edit-{key}")),
                                "sliders",
                                "Edit",
                                false,
                            )
                            .on_click(cx.listener(
                                move |this, _e, w, cx| {
                                    this.open_item_editor(Some(id.clone()), w, cx)
                                },
                            )),
                        )
                    })
                    .child(
                        small_link(
                            SharedString::from(format!("vault-rm-{key}")),
                            "trash",
                            "Remove",
                            true,
                        )
                        .on_click(cx.listener(move |this, _e, _w, cx| {
                            this.ask_remove_vault_entry(&k_rm, &title_rm, cx)
                        })),
                    ),
            ),
    )
}

pub fn vault_view(
    status: VaultStatus,
    cards: Vec<VaultCard>,
    filter: &str,
    sort: Option<crate::components::table::TableSort>,
    vault_filter: usize,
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
        (true, true) => vec![
            Button::new("vault-lock", "Lock Vault")
                .icon("lock")
                .on_click(cx.listener(|this, _e, _w, cx| this.lock_vault(cx)))
                .into_any_element(),
            Button::new("vault-add", "+ Add Secret")
                .primary()
                .on_click(cx.listener(|this, _e, w, cx| this.open_item_editor(None, w, cx)))
                .into_any_element(),
        ],
    };

    let total = cards.len();
    let tab_names: Vec<SharedString> = std::iter::once("All")
        .chain(SECRET_CATEGORIES.iter().copied())
        .map(SharedString::from)
        .collect();
    let vault_filter = vault_filter.min(tab_names.len() - 1);

    let mut shown: Vec<VaultCard> = cards
        .into_iter()
        .filter(|c| {
            (vault_filter == 0 || c.category == SECRET_CATEGORIES[vault_filter - 1])
                && (filter.is_empty()
                    || [&c.title, &c.subtitle, &c.category]
                        .iter()
                        .any(|f| f.to_lowercase().contains(filter)))
        })
        .collect();
    if let Some(s) = sort {
        let lc = |x: &str| x.to_lowercase();
        shown.sort_by(|a, b| {
            s.apply(match s.col {
                "category" => lc(&a.category)
                    .cmp(&lc(&b.category))
                    .then_with(|| lc(&a.title).cmp(&lc(&b.title))),
                _ => lc(&a.title).cmp(&lc(&b.title)),
            })
        });
    }

    let header_badge = div()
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
        .child(if status.unlocked {
            format!("XChaCha20-Poly1305 · Argon2id · {total} stored")
        } else {
            "XChaCha20-Poly1305 · Argon2id · locked".to_string()
        });

    let entity = cx.entity();
    let filter_tabs = segmented_labels("vault-tab", tab_names, vault_filter, move |i, _w, cx| {
        entity.update(cx, |this, cx| {
            this.vault_filter = i;
            cx.notify();
        });
    });

    let body: AnyElement = if !status.exists {
        empty_card("No vault yet. Set one up to keep passwords, tokens and 2FA keys encrypted.")
            .into_any_element()
    } else if !status.unlocked {
        empty_card("The vault is locked. Unlock it to see and manage your secrets.")
            .into_any_element()
    } else if shown.is_empty() {
        empty_card(if total == 0 {
            "The vault is empty. Use + Add Secret, or tick Save password when you connect."
        } else {
            "Nothing matches this filter."
        })
        .into_any_element()
    } else {
        let mut grid = div().flex().flex_wrap().gap_4();
        for c in shown {
            grid = grid.child(entry_card(c, cx));
        }
        grid.into_any_element()
    };

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_4()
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
                            "Passwords, API tokens and 2FA keys, encrypted on this computer. Copied secrets are removed from the clipboard after 30 seconds.",
                        ))
                        .child(header_badge),
                )
                .child(div().flex().items_center().gap_2().children(actions)),
        )
        .child(filter_tabs)
        .child(body)
}
