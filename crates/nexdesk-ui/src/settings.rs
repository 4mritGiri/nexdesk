//! Settings screen: preferences groups, vault status, and theme/speed controls.

use gpui::{
    div, px, ClipboardItem, Context, Entity, FontWeight, IntoElement, SharedString, Window,
};

use crate::{
    app::{NexDeskApp, TextInput, VaultDlg, VaultStatus},
    header::popup_close,
    primitives::{popup_header, pref_group, pref_row, toolbar_button_dyn},
    theme::*,
};
use gpui::prelude::*;
use nexdesk_core::{
    profiles::Speed,
    settings::{Settings, Theme, TlsMode},
};

/// Toggle switch for settings.
pub fn switch(
    id: &'static str,
    on: bool,
    cx: &mut Context<NexDeskApp>,
    f: fn(&mut Settings, bool),
) -> impl IntoElement {
    div()
        .id(id)
        .flex_none()
        .w(px(44.))
        .h(px(24.))
        .rounded_full()
        .p(px(2.))
        .flex()
        .when(on, |d| d.justify_end())
        .bg(if on { accent() } else { hover() })
        .cursor_pointer()
        .on_click(cx.listener(move |this, _e, _w, cx| this.update_settings(cx, |s| f(s, !on))))
        .child(div().size(px(20.)).rounded_full().bg(gpui::rgb(0xffffff)))
}

/// Segmented button for settings.
pub fn seg_btn(
    id: String,
    label: &'static str,
    on: bool,
    cx: &mut Context<NexDeskApp>,
    f: impl Fn(&mut Settings) + 'static,
) -> impl IntoElement {
    div()
        .id(SharedString::from(id))
        .px_3()
        .h(px(30.))
        .flex()
        .items_center()
        .text_sm()
        .rounded(px(7.))
        .bg(if on { accent() } else { panel_2() })
        .text_color(if on { on_accent() } else { text() })
        .cursor_pointer()
        .when(!on, |d| d.hover(|s| s.bg(hover())))
        .on_click(cx.listener(move |this, _e, _w, cx| this.update_settings(cx, |s| f(s))))
        .child(label)
}

pub fn settings_view(
    p: &Settings,
    vs: VaultStatus,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let theme_ctl = div().flex().gap_1().children(Theme::ALL.map(|t| {
        seg_btn(
            format!("pref-theme-{}", t.label()),
            t.label(),
            p.theme == t,
            cx,
            move |s| s.theme = t,
        )
        .into_any_element()
    }));
    let speed_ctl = div().flex().gap_1().children(Speed::ALL.map(|v| {
        seg_btn(
            format!("pref-speed-{}", v.label()),
            v.label(),
            p.default_speed == v,
            cx,
            move |s| s.default_speed = v,
        )
        .into_any_element()
    }));
    let tls_ctl = div().flex().gap_1().children(TlsMode::ALL.map(|m| {
        seg_btn(
            format!("pref-tls-{}", m.label()),
            m.label(),
            p.tls == m,
            cx,
            move |s| s.tls = m,
        )
        .into_any_element()
    }));

    div()
        .w_full()
        .max_w(px(820.))
        .flex()
        .flex_col()
        .gap_5()
        .child(pref_group(
            "APPEARANCE",
            vec![
                pref_row("Theme", "Graphite is neutral dark, Midnight is darker, Light is for bright rooms.", theme_ctl).into_any_element(),
                pref_row("Start with the sidebar collapsed", "Icons only; toggle any time with the button in the header.", switch("pref-sidebar", p.sidebar_collapsed, cx, |s, v| s.sidebar_collapsed = v)).into_any_element(),
            ],
        ))
        .child(pref_group(
            "NEW CONNECTIONS",
            vec![pref_row("Default connection speed", "Slow network turns off wallpaper, themes and uses 16-bit colour.", speed_ctl).into_any_element()],
        ))
        .child(pref_group(
            "SESSION WINDOW",
            vec![
                pref_row("Open sessions in full screen", "Applies to every connection.", switch("pref-fs", p.start_fullscreen, cx, |s, v| s.start_fullscreen = v)).into_any_element(),
                pref_row("Send Super and Alt+Tab to the remote", "In full screen, shortcuts go to the remote computer instead of this desktop.", switch("pref-keys", p.key_capture, cx, |s, v| s.key_capture = v)).into_any_element(),
                pref_row("Paste automatically after dropping files", "Presses Ctrl+V on the remote after you drop files on the session window.", switch("pref-drop", p.drop_paste, cx, |s, v| s.drop_paste = v)).into_any_element(),
                pref_row("Use the system title bar", "Turn on if the custom header bar misbehaves with your window manager.", switch("pref-frame", p.native_frame, cx, |s, v| s.native_frame = v)).into_any_element(),
            ],
        ))
        .child(pref_group("PASSWORD VAULT", vault_rows(vs, cx)))
        .child(pref_group(
            "SECURITY",
            vec![
                pref_row("Server certificates", "Ask: confirm unknown and changed certificates. Accept new: pin silently, still refuse changes. Strict: only already-trusted servers.", tls_ctl).into_any_element(),
                pref_row("Passwords", "Never saved. They are passed to the session through a private environment variable.", div().text_xs().text_color(muted()).child("Always")).into_any_element(),
            ],
        ))
        .child(div().text_xs().text_color(muted()).child("Preferences are saved in ~/.config/nexdesk/settings and apply to the next session you start."))
}

pub fn vault_rows(vs: VaultStatus, cx: &mut Context<NexDeskApp>) -> Vec<gpui::AnyElement> {
    let btn = |id: &str,
               label: &'static str,
               cx: &mut Context<NexDeskApp>,
               f: fn(&mut NexDeskApp, &mut Window, &mut Context<NexDeskApp>)| {
        toolbar_button_dyn(
            id.to_string(),
            label,
            true,
            cx.listener(move |this, _e, w, cx| f(this, w, cx)),
        )
        .into_any_element()
    };
    let mut rows: Vec<gpui::AnyElement> = Vec::new();
    if !vs.exists {
        rows.push(
            pref_row(
                "Save passwords securely",
                "Protect saved passwords with one master password (Argon2id + XChaCha20-Poly1305). Without a vault, passwords are asked each time.",
                btn("vault-setup", "Set up vault", cx, |this, w, cx| this.open_vault_dialog(VaultDlg::Setup, w, cx)),
            )
            .into_any_element(),
        );
    } else if !vs.unlocked {
        rows.push(
            pref_row(
                "Vault is locked",
                "Unlock it to use and save passwords.",
                div()
                    .flex()
                    .gap_2()
                    .child(btn("vault-unlock", "Unlock", cx, |this, w, cx| {
                        this.open_vault_dialog(VaultDlg::Unlock, w, cx)
                    }))
                    .child(btn(
                        "vault-recover",
                        "Use recovery key",
                        cx,
                        |this, w, cx| this.open_vault_dialog(VaultDlg::UseRecovery, w, cx),
                    )),
            )
            .into_any_element(),
        );
    } else {
        rows.push(
            pref_row(
                "Vault is unlocked",
                if vs.count == 1 {
                    "1 saved password. Connections with a saved password connect without asking."
                } else {
                    "Connections with a saved password connect without asking."
                },
                div()
                    .flex()
                    .gap_2()
                    .child(btn("vault-lock", "Lock now", cx, |this, _w, cx| {
                        this.lock_vault(cx)
                    })),
            )
            .into_any_element(),
        );
        rows.push(
            pref_row(
                "Master password",
                "Your recovery key keeps working after you change it.",
                btn("vault-change", "Change…", cx, |this, w, cx| {
                    this.open_vault_dialog(VaultDlg::ChangeMaster, w, cx)
                }),
            )
            .into_any_element(),
        );
        rows.push(
            pref_row(
                "Saved passwords",
                "Remove every password from the vault (the vault itself stays).",
                btn(
                    "vault-wipe",
                    if vs.confirm_wipe {
                        "Click again to confirm"
                    } else {
                        "Delete all"
                    },
                    cx,
                    |this, _w, cx| this.wipe_vault_passwords(cx),
                ),
            )
            .into_any_element(),
        );
    }
    rows
}

pub fn vault_dialog_view(
    kind: VaultDlg,
    inputs: [Entity<TextInput>; 3],
    error: Option<String>,
    new_key: Option<String>,
    vault_exists: bool,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let [pw1, pw2, rec] = inputs;
    let field = |input: Entity<TextInput>| {
        div()
            .p_3()
            .rounded(px(8.))
            .bg(input_bg())
            .border_1()
            .border_color(border())
            .line_height(px(24.))
            .child(input)
    };
    let (title, blurb): (&str, &str) = match kind {
        VaultDlg::Setup => ("Set up the password vault", "Choose a master password (at least 8 characters). Saved connection passwords are encrypted with it. NexDesk cannot recover it for you; you will get a recovery key next."),
        VaultDlg::Unlock => ("Unlock the password vault", "Enter your master password to use saved passwords."),
        VaultDlg::UseRecovery => ("Unlock with the recovery key", "Type the recovery key you saved when the vault was created. You will then choose a new master password."),
        VaultDlg::ChangeMaster => ("Choose a new master password", "At least 8 characters. The recovery key stays the same."),
        VaultDlg::ShowRecoveryKey => ("Save your recovery key", "This is the ONLY way to open the vault if you forget the master password. Store it somewhere safe and offline (password manager, printed copy). It is shown only now."),
    };
    let mut body = div().flex().flex_col().gap_3();
    match kind {
        VaultDlg::Setup | VaultDlg::ChangeMaster => {
            body = body.child(field(pw1)).child(field(pw2));
        }
        VaultDlg::Unlock => body = body.child(field(pw1)),
        VaultDlg::UseRecovery => body = body.child(field(rec)),
        VaultDlg::ShowRecoveryKey => {
            let key = new_key.clone().unwrap_or_default();
            let copy = key.clone();
            body = body
                .child(
                    div()
                        .p_4()
                        .rounded(px(10.))
                        .bg(input_bg())
                        .border_1()
                        .border_color(warn())
                        .font_family("Monospace")
                        .text_sm()
                        .child(key),
                )
                .child(toolbar_button_dyn(
                    "vault-copy-key".into(),
                    "Copy to clipboard",
                    true,
                    cx.listener(move |this, _e, _w, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                        this.state.status = "Recovery key copied. Paste it somewhere safe, then clear your clipboard.".into();
                        cx.notify();
                    }),
                ));
        }
    }
    let primary = match kind {
        VaultDlg::Setup => "Create vault",
        VaultDlg::Unlock => "Unlock",
        VaultDlg::UseRecovery => "Unlock",
        VaultDlg::ChangeMaster => "Change password",
        VaultDlg::ShowRecoveryKey => "I have saved the key",
    };
    div()
        .absolute()
        .inset_0()
        .occlude() // nothing behind the popup may react to the mouse
        .bg(scrim())
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .w(px(520.))
                .p_6()
                .rounded(px(16.))
                .bg(popover())
                .border_1()
                .border_color(border())
                .shadow_lg()
                .flex()
                .flex_col()
                .gap_4()
                .child(popup_header(
                    520.,
                    div().when(kind != VaultDlg::ShowRecoveryKey, |d| {
                        // The recovery key must be acknowledged, so that popup has no close dot.
                        d.child(popup_close("pc-vault", cx, move |this, w, cx| {
                            if kind == VaultDlg::UseRecovery && vault_exists {
                                this.open_vault_dialog(VaultDlg::Unlock, w, cx)
                            } else {
                                this.close_vault_dialog(cx)
                            }
                        }))
                    }),
                    Some("shield"),
                    title,
                ))
                .child(div().text_sm().text_color(muted()).child(blurb))
                .child(body)
                .when_some(error, |d, e| {
                    d.child(div().text_sm().text_color(danger()).child(e))
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(div().flex().gap_2().when(kind == VaultDlg::Unlock, |d| {
                            d.child(toolbar_button_dyn(
                                "vault-use-recovery".into(),
                                "Use recovery key",
                                true,
                                cx.listener(|this, _e, w, cx| {
                                    this.open_vault_dialog(VaultDlg::UseRecovery, w, cx)
                                }),
                            ))
                        }))
                        .child(
                            div()
                                .flex()
                                .gap_2()
                                .when(kind != VaultDlg::ShowRecoveryKey, |d| {
                                    d.child(toolbar_button_dyn(
                                        "vault-cancel".into(),
                                        if kind == VaultDlg::Unlock {
                                            "Skip"
                                        } else {
                                            "Cancel"
                                        },
                                        true,
                                        cx.listener(move |this, _e, w, cx| {
                                            if kind == VaultDlg::UseRecovery && vault_exists {
                                                this.open_vault_dialog(VaultDlg::Unlock, w, cx)
                                            } else {
                                                this.close_vault_dialog(cx)
                                            }
                                        }),
                                    ))
                                })
                                .child(
                                    div()
                                        .id("vault-primary")
                                        .px_5()
                                        .h(px(34.))
                                        .flex()
                                        .items_center()
                                        .rounded(px(8.))
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .bg(accent())
                                        .text_color(on_accent())
                                        .cursor_pointer()
                                        .hover(|s| s.bg(accent_hover()))
                                        .on_click(
                                            cx.listener(|this, _e, w, cx| this.vault_submit(w, cx)),
                                        )
                                        .child(primary),
                                ),
                        ),
                ),
        )
}
