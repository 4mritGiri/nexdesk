//! Settings screen: preferences groups, vault status, and theme/speed controls.

use gpui::{
    div, px, ClipboardItem, Context, CursorStyle, Entity, FontWeight, IntoElement, MouseButton,
    SharedString, Window,
};

use crate::{
    app::{NexDeskApp, TextInput, VaultDlg, VaultStatus},
    components::{
        form_error, ico, info_hint, modal_card, modal_overlay, pref_group, pref_row,
        toolbar_button_dyn, Button,
    },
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
        .child(pref_group("SAVED PASSWORDS", store_rows(vs, cx)))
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

/// Where connection passwords are saved: NexDesk's vault, the desktop keyring, or nowhere.
pub fn store_rows(vs: VaultStatus, cx: &mut Context<NexDeskApp>) -> Vec<gpui::AnyElement> {
    use nexdesk_core::settings::PasswordStore as S;
    const STORES: [(S, &str); 3] = [
        (S::Vault, "NexDesk vault"),
        (S::Keyring, "Desktop keyring"),
        (S::Off, "Don't save"),
    ];
    let active = STORES.iter().position(|(s, _)| *s == vs.store).unwrap_or(0);
    let entity = cx.entity();
    let mut rows = vec![pref_row(
        "Save connection passwords in",
        "Saved passwords connect without asking. Passwords already saved move with you when \
         you switch (the vault must be unlocked for that).",
        crate::components::segmented(
            "pw-store",
            &STORES.map(|(_, l)| l),
            active,
            move |i, w, cx| {
                let to = STORES[i].0;
                entity.update(cx, |this, cx| this.set_password_store(to, w, cx));
            },
        ),
    )
    .into_any_element()];
    if vs.store == S::Keyring {
        let (title, detail) = match vs.keyring {
            Some((_, _, true)) => (
                "Keyring not available",
                "NexDesk could not reach the desktop keyring (GNOME Keyring, KWallet). Check that \
                 it is running and unlocked, or use the NexDesk vault."
                    .to_string(),
            ),
            Some((false, _, _)) | None => (
                "Opening the keyring…",
                "Your desktop may ask you to unlock it.".to_string(),
            ),
            Some((true, n, false)) => (
                "Keyring in use",
                format!(
                    "{n} connection password{} saved. Note: any program running in your desktop \
                     session can read an unlocked keyring; the NexDesk vault cannot be read that way.",
                    if n == 1 { "" } else { "s" }
                ),
            ),
        };
        rows.push(pref_row(title, detail, div()).into_any_element());
    }
    rows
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
        // Idle auto-lock: minutes without input in the manager window.
        const LOCK_AFTER: [(u32, &str); 5] = [
            (0, "Never"),
            (5, "5 min"),
            (15, "15 min"),
            (30, "30 min"),
            (60, "1 hour"),
        ];
        let active = LOCK_AFTER
            .iter()
            .position(|(m, _)| *m == vs.autolock_min)
            .unwrap_or(2);
        let entity = cx.entity();
        rows.push(
            pref_row(
                "Lock automatically",
                "Lock the vault when this window has had no mouse or keyboard input for a while.",
                crate::components::segmented(
                    "vault-autolock",
                    &LOCK_AFTER.map(|(_, l)| l),
                    active,
                    move |i, _w, cx| {
                        let minutes = LOCK_AFTER[i].0;
                        entity.update(cx, |this, cx| {
                            this.update_settings(cx, |s| s.vault_autolock_min = minutes);
                            this.state.status = match minutes {
                                0 => "The vault no longer locks itself.".into(),
                                _ => format!("The vault now locks after {} idle.", LOCK_AFTER[i].1),
                            };
                        });
                    },
                ),
            )
            .into_any_element(),
        );
        rows.push(
            pref_row(
                "Lock with the screen",
                "Lock the vault as soon as this computer's screen locks.",
                switch("vault-screenlock", vs.lock_on_screen_lock, cx, |s, v| {
                    s.vault_lock_on_screen_lock = v
                }),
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
                btn("vault-wipe", "Delete all", cx, |this, _w, cx| {
                    this.ask_wipe_vault_passwords(cx)
                }),
            )
            .into_any_element(),
        );
    }
    rows
}

const MASTER_HINT: &str = "The master password unlocks the vault on this computer. It is never stored; only a key derived from it is used.";
const CONFIRM_HINT: &str = "Type the same password again so a typo cannot lock you out.";
const RECOVERY_HINT: &str = "The recovery key shown once when the vault was created. Use it if you forgot the master password.";

pub fn vault_dialog_view(
    kind: VaultDlg,
    inputs: [Entity<TextInput>; 3],
    error: Option<String>,
    new_key: Option<String>,
    verify: [usize; 3],
    reveal: bool,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let [pw1, pw2, rec] = inputs;

    // Styled secret field: lock icon, text, eye button that shows or hides what is typed.
    let pw_field = |label: &'static str,
                    hint: &'static str,
                    input: Entity<TextInput>,
                    cx: &mut Context<NexDeskApp>| {
        let handle = input.read(cx).focus_handle.clone();
        div()
            .flex()
            .flex_col()
            .gap_1p5()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(muted())
                            .child(label),
                    )
                    .child(info_hint(
                        SharedString::from(format!("vault-hint-{label}")),
                        hint,
                    )),
            )
            .child(
                div()
                    .h(px(44.))
                    .px_3()
                    .rounded(px(10.))
                    .bg(input_bg())
                    .border_1()
                    .border_color(accent())
                    .flex()
                    .items_center()
                    .gap_2()
                    .cursor(CursorStyle::IBeam)
                    .on_mouse_down(MouseButton::Left, move |_e, window, cx| {
                        window.focus(&handle, cx);
                    })
                    .child(ico("lock", 15., muted()))
                    .child(div().flex_1().min_w_0().child(input))
                    .child(
                        div()
                            .id(SharedString::from(format!("vault-eye-{label}")))
                            .flex_none()
                            .size(px(28.))
                            .rounded(px(7.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(hover()))
                            // Keep the click away from the field's focus handler above.
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(|this, _e, _w, cx| this.toggle_vault_reveal(cx)))
                            .child(ico(if reveal { "eye-off" } else { "eye" }, 15., dim())),
                    ),
            )
    };

    let (title, subtitle, blurb, icon_name): (&str, &str, &str, &str) = match kind {
        VaultDlg::Setup => (
            "Set up Keychain Vault",
            "XChaCha20-Poly1305 · Argon2id",
            "Choose a master password (at least 8 characters). Saved connection passwords are encrypted locally; a recovery key will be generated next.",
            "shield",
        ),
        VaultDlg::Unlock => (
            "Unlock Keychain Vault",
            "XChaCha20-Poly1305 · Encrypted local store",
            "Enter your master password to unlock saved connection credentials and 2FA secrets.",
            "lock",
        ),
        VaultDlg::UseRecovery => (
            "Unlock Keychain Vault",
            "XChaCha20-Poly1305 · Encrypted local store",
            "Enter the recovery key saved when you created the vault. You will then choose a new master password.",
            "lock",
        ),
        VaultDlg::ChangeMaster => (
            "Change Master Password",
            "Update vault encryption passphrase",
            "Enter a new master password (at least 8 characters). Your existing recovery key remains valid.",
            "key",
        ),
        VaultDlg::ShowRecoveryKey => (
            "Save Your Recovery Key",
            "One-time offline backup",
            "This is the ONLY way to recover the vault if you forget your master password. Store it somewhere safe and offline.",
            "shield",
        ),
        VaultDlg::VerifyRecoveryKey => (
            "Confirm Your Recovery Key",
            "Three groups from the key you saved",
            "Type the groups below from the copy you saved (not from the screen). This makes sure the key was written down correctly before you rely on it.",
            "key",
        ),
    };

    let mut body = div().flex().flex_col().gap_3();
    match kind {
        VaultDlg::Setup | VaultDlg::ChangeMaster => {
            body = body
                .child(pw_field("MASTER PASSWORD", MASTER_HINT, pw1, cx))
                .child(pw_field("CONFIRM PASSWORD", CONFIRM_HINT, pw2, cx));
        }
        VaultDlg::Unlock => {
            body = body.child(pw_field("MASTER PASSWORD", MASTER_HINT, pw1, cx));
        }
        VaultDlg::UseRecovery => {
            body = body.child(pw_field("RECOVERY KEY", RECOVERY_HINT, rec, cx));
        }
        VaultDlg::VerifyRecoveryKey => {
            let mut row = div().flex().gap_3();
            for (g, input) in verify.into_iter().zip([pw1, pw2, rec]) {
                let handle = input.read(cx).focus_handle.clone();
                row = row.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(muted())
                                .child(format!("GROUP {} OF 13", g + 1)),
                        )
                        .child(
                            div()
                                .h(px(44.))
                                .px_3()
                                .rounded(px(10.))
                                .bg(input_bg())
                                .border_1()
                                .border_color(accent())
                                .flex()
                                .items_center()
                                .font_family("Monospace")
                                .cursor(CursorStyle::IBeam)
                                .on_mouse_down(MouseButton::Left, move |_e, window, cx| {
                                    window.focus(&handle, cx);
                                })
                                .child(div().w_full().child(input)),
                        ),
                );
            }
            body =
                body.child(row)
                    .child(div().text_xs().text_color(dim()).child(
                        "Groups are the 4-character blocks between dashes, counted from the left.",
                    ));
        }
        VaultDlg::ShowRecoveryKey => {
            let key = new_key.clone().unwrap_or_default();
            let copy = key.clone();
            // two lines that break between groups, never inside one
            let groups: Vec<&str> = key.split('-').collect();
            let half = groups.len().div_ceil(2);
            let lines = [groups[..half].join("-"), groups[half..].join("-")];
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
                        .text_color(text())
                        .flex()
                        .flex_col()
                        .gap_1()
                        .children(lines.into_iter().filter(|l| !l.is_empty())),
                )
                .child(
                    Button::new("vault-copy-key", "Copy Recovery Key")
                        .icon("copy")
                        .on_click(cx.listener(move |this, _e, _w, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                            this.state.status = "Recovery key copied. Paste it somewhere safe, then clear your clipboard.".into();
                            cx.notify();
                        })),
                );
        }
    }

    let primary = match kind {
        VaultDlg::Setup => "Create Vault",
        VaultDlg::Unlock | VaultDlg::UseRecovery => "Unlock Vault",
        VaultDlg::ChangeMaster => "Update Password",
        VaultDlg::ShowRecoveryKey => "I have saved the key",
        VaultDlg::VerifyRecoveryKey => "Confirm",
    };

    let gated = matches!(
        kind,
        VaultDlg::ShowRecoveryKey | VaultDlg::VerifyRecoveryKey
    );
    let icon_bg_tint = if kind == VaultDlg::ShowRecoveryKey {
        warn_soft()
    } else {
        accent_soft()
    };
    let icon_fg_tint = if kind == VaultDlg::ShowRecoveryKey {
        warn()
    } else {
        accent()
    };

    // === New design matching reference ===
    modal_overlay(
        modal_card(460., popover(), 20.0)
            // Header: icon tile + title + subtitle + close X
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .flex_none()
                            .size(px(44.))
                            .rounded(px(13.))
                            .bg(icon_bg_tint)
                            .border_1()
                            .border_color(border_strong())
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(ico(icon_name, 22., icon_fg_tint)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_base()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(text())
                                            .truncate()
                                            .child(title),
                                    )
                                    .child(info_hint("vault-title-hint", blurb)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_family("Monospace")
                                    .text_color(muted())
                                    .child(subtitle),
                            ),
                    )
                    .when(!gated, |d| {
                        d.child(
                            div()
                                .id("vault-dlg-close")
                                .flex_none()
                                .size(px(28.))
                                .rounded(px(8.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(hover()))
                                .on_click(
                                    cx.listener(|this, _e, _w, cx| this.close_vault_dialog(cx)),
                                )
                                .child(ico("close", 14., muted())),
                        )
                    }),
            )
            // Blurb (Unlock and recovery carry it in the title's info tooltip instead)
            .when(
                !matches!(kind, VaultDlg::Unlock | VaultDlg::UseRecovery),
                |d| d.child(div().text_sm().text_color(muted()).child(blurb)),
            )
            // Form body
            .child(body)
            // Error banner
            .when_some(error, |d, e| d.child(form_error(e)))
            // Footer actions
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        // Left: switch between master password and recovery key
                        div()
                            .flex()
                            .gap_2()
                            .when(kind == VaultDlg::Unlock, |d| {
                                d.child(
                                    Button::new("vault-use-recovery", "Use recovery key")
                                        .icon("key")
                                        .on_click(cx.listener(|this, _e, w, cx| {
                                            this.open_vault_dialog(VaultDlg::UseRecovery, w, cx)
                                        })),
                                )
                            })
                            .when(kind == VaultDlg::VerifyRecoveryKey, |d| {
                                d.child(
                                    Button::new("vault-show-key-again", "Show key again")
                                        .icon("eye")
                                        .on_click(cx.listener(|this, _e, w, cx| {
                                            this.open_vault_dialog(VaultDlg::ShowRecoveryKey, w, cx)
                                        })),
                                )
                            })
                            .when(kind == VaultDlg::UseRecovery, |d| {
                                d.child(
                                    Button::new("vault-use-master", "Use master password")
                                        .icon("key")
                                        .on_click(cx.listener(|this, _e, w, cx| {
                                            this.open_vault_dialog(VaultDlg::Unlock, w, cx)
                                        })),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            // Skip / Cancel
                            .when(!gated, |d| {
                                d.child(
                                    Button::new(
                                        "vault-cancel",
                                        if matches!(kind, VaultDlg::Unlock | VaultDlg::UseRecovery)
                                        {
                                            "Skip"
                                        } else {
                                            "Cancel"
                                        },
                                    )
                                    .on_click(
                                        cx.listener(|this, _e, _w, cx| this.close_vault_dialog(cx)),
                                    ),
                                )
                            })
                            // Primary submit
                            .child(
                                Button::new("vault-primary", primary).primary().on_click(
                                    cx.listener(|this, _e, w, cx| this.vault_submit(w, cx)),
                                ),
                            ),
                    ),
            ),
    )
}
