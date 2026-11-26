//! Modal dialogs: shortcuts, about, password prompt and connection editor.

use super::*;

pub(super) fn shortcut_sections() -> Vec<(&'static str, Vec<(&'static str, &'static str)>)> {
    vec![
        (
            "Anywhere in NexDesk",
            vec![
                (
                    "Esc",
                    "Close the open window or menu (a connection request is refused)",
                ),
                (
                    "Enter",
                    "Confirm in a text field; closes this information window",
                ),
                ("Tab / Shift+Tab", "Move between fields"),
            ],
        ),
        (
            "Editing text",
            vec![
                ("Shift+Left / Shift+Right", "Select one character"),
                ("Ctrl+Left / Ctrl+Right", "Move one word"),
                ("Ctrl+Shift+Left / Ctrl+Shift+Right", "Select one word"),
                ("Home / End", "Start or end of the text"),
                ("Shift+Home / Shift+End", "Select to the start or end"),
                ("Ctrl+A", "Select all"),
                ("Ctrl+C / Ctrl+X / Ctrl+V", "Copy, cut, paste"),
                ("Ctrl+Backspace / Ctrl+Delete", "Delete a word"),
            ],
        ),
        (
            "In a remote desktop (RDP) window",
            vec![
                ("Ctrl+Alt+Break", "Full screen on or off"),
                ("Ctrl+Alt+End", "Send Ctrl+Alt+Del to the remote computer"),
                (
                    "Ctrl+Alt+PageDown / Ctrl+Alt+PageUp",
                    "Next or previous tab",
                ),
                ("Middle-click a tab", "Close that tab"),
                ("Mouse to the top edge", "Show the toolbar in full screen"),
            ],
        ),
        (
            "In a NexDesk Remote Control window",
            vec![
                ("Ctrl+Alt+Pause", "Full screen on or off"),
                ("Ctrl+Alt+End", "Send Ctrl+Alt+Del"),
                ("Ctrl+Alt+C", "Open or close the chat"),
                (
                    "Drop files on the window",
                    "Send them to the other computer",
                ),
            ],
        ),
    ]
}

pub(super) fn info_dialog(d: InfoDialog, cx: &mut Context<NexDeskApp>) -> impl IntoElement {
    let (title, width): (&str, f32) = match d {
        InfoDialog::Shortcuts => ("Keyboard Shortcuts", 700.),
        InfoDialog::About => ("About NexDesk", 560.),
    };
    let mut body = div().flex().flex_col().gap_4();
    match d {
        InfoDialog::Shortcuts => {
            for (section, rows) in shortcut_sections() {
                let mut group = div().flex().flex_col().gap_2().child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(accent_hover())
                        .child(section.to_uppercase()),
                );
                for (k, v) in rows {
                    group = group.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_4()
                            .child(div().w(px(290.)).flex_none().child(keys(k)))
                            .child(div().flex_1().text_sm().text_color(muted()).child(v)),
                    );
                }
                body = body.child(group);
            }
        }
        InfoDialog::About => {
            for (k, v) in [
                ("Version", env!("CARGO_PKG_VERSION")),
                ("Protocol engine", "IronRDP (Rust)"),
                ("Interface", "GPUI"),
                ("Data", "~/.config/nexdesk and ~/.local/share/nexdesk"),
            ] {
                body = body.child(
                    div()
                        .flex()
                        .gap_4()
                        .child(
                            div()
                                .w(px(160.))
                                .flex_none()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(k),
                        )
                        .child(div().flex_1().text_sm().text_color(muted()).child(v)),
                );
            }
        }
    }
    modal_overlay(
        modal_card(width, popover(), 16.0)
            .max_h(px(640.))
            .child(popup_header(
                width,
                popup_close("pc-info", cx, |this, _w, cx| {
                    this.info_dialog = None;
                    cx.notify();
                }),
                None,
                title,
            ))
            .child(
                div()
                    .id("info-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .child(body),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted())
                            .child("Press Esc or Enter to close"),
                    )
                    .child(toolbar_button_dyn(
                        "info-close".into(),
                        "Close",
                        true,
                        cx.listener(|this, _e, _w, cx| {
                            this.info_dialog = None;
                            cx.notify();
                        }),
                    )),
            ),
    )
}

// ============================================================================
// Password dialog
// ============================================================================

pub(super) fn password_dialog(
    profile_name: String,
    password_input: Entity<TextInput>,
    error: Option<String>,
    save_choice: Option<bool>,
    vault_exists: bool,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let password_empty = password_input.read(cx).value().is_empty();

    modal_overlay(
        modal_card(440., panel(), 16.0)
            .child(popup_header(
                440.,
                popup_close("pc-password", cx, |this, w, cx| {
                    this.cancel_password_dialog(w, cx)
                }),
                None,
                "Connect",
            ))
            .child(
                div()
                    .text_sm()
                    .text_color(muted())
                    .child(format!("Enter the password for {profile_name}.")),
            )
            .child(
                div()
                    .p_3()
                    .rounded(px(8.))
                    .border_2()
                    .border_color(accent())
                    .bg(input_bg())
                    .line_height(px(24.))
                    .child(password_input),
            )
            .when_some(error, |element, error| {
                element.child(div().text_sm().text_color(danger()).child(error))
            })
            .child(match save_choice {
                Some(on) => div()
                    .id("save-pw")
                    .flex()
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _e, _w, cx| {
                        this.save_pw = !this.save_pw;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .size(px(18.))
                            .rounded(px(5.))
                            .border_1()
                            .border_color(if on { accent() } else { hover() })
                            .bg(if on { accent() } else { input_bg() })
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(if on {
                                ico("check", 12., on_accent()).into_any_element()
                            } else {
                                div().into_any_element()
                            }),
                    )
                    .child(
                        div()
                            .text_sm()
                            .child("Save this password in the vault (encrypted)"),
                    )
                    .into_any_element(),
                None => div()
                    .text_xs()
                    .text_color(muted())
                    .child(if vault_exists {
                        "The password vault is locked. Unlock it in Preferences to save passwords."
                    } else {
                        "Tip: set up the password vault in Preferences to save passwords securely."
                    })
                    .into_any_element(),
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(Button::new("dialog-cancel", "Cancel").height(36.).on_click(
                        cx.listener(|this, _e, window, cx| this.cancel_password_dialog(window, cx)),
                    ))
                    .child(
                        Button::new("dialog-connect", "Connect")
                            .primary()
                            .height(36.)
                            .enabled(!password_empty)
                            .on_click(cx.listener(|this, _e, window, cx| {
                                this.connect_selected(window, cx)
                            })),
                    ),
            ),
    )
}

// ============================================================================
// Connection editor dialog
// ============================================================================

fn field_row(label: &'static str, input: Entity<TextInput>) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap_3()
        .child(div().w(px(120.)).text_sm().text_color(muted()).child(label))
        .child(
            div()
                .flex_1()
                .p_2()
                .rounded(px(8.))
                .bg(input_bg())
                .child(input),
        )
}

fn checkbox_row(
    id: &'static str,
    label: &'static str,
    checked: bool,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_2()
        .cursor_pointer()
        .on_click(cx.listener(move |this, _event, _window, cx| {
            this.toggle_editor_flag(id, cx);
        }))
        .child(
            div()
                .w(px(18.))
                .h(px(18.))
                .rounded(px(5.))
                .border_1()
                .border_color(if checked { accent() } else { hover() })
                .bg(if checked { accent() } else { input_bg() })
                .flex()
                .items_center()
                .justify_center()
                .text_xs()
                .text_color(on_accent())
                .child(if checked { "✓" } else { "" }),
        )
        .child(div().text_sm().child(label))
}

/// Segmented control: LAN / Balanced / Slow network.
fn speed_row(current: Speed, cx: &mut Context<NexDeskApp>) -> impl IntoElement {
    let seg =
        |id: &'static str, label: &'static str, which: Speed, cx: &mut Context<NexDeskApp>| {
            let on = current == which;
            div()
                .id(id)
                .px_4()
                .h(px(30.))
                .flex()
                .items_center()
                .text_sm()
                .rounded(px(7.))
                .bg(if on { accent() } else { panel_2() })
                .text_color(if on { on_accent() } else { text() })
                .cursor_pointer()
                .when(!on, |d| d.hover(|s| s.bg(hover())))
                .on_click(cx.listener(move |this, _e, _w, cx| this.toggle_editor_flag(id, cx)))
                .child(label)
        };
    div()
        .flex()
        .items_center()
        .gap_3()
        .child(
            div()
                .w(px(120.))
                .text_sm()
                .text_color(muted())
                .child("Connection speed"),
        )
        .child(
            div()
                .flex()
                .gap_1()
                .child(seg("speed-lan", "LAN", Speed::Lan, cx))
                .child(seg("speed-balanced", "Balanced", Speed::Balanced, cx))
                .child(seg("speed-slow", "Slow network", Speed::Slow, cx)),
        )
}

pub(super) fn editor_dialog(ed: &Editor, cx: &mut Context<NexDeskApp>) -> impl IntoElement {
    let title = if ed.original.is_some() {
        "Edit connection"
    } else {
        "New connection"
    };

    modal_overlay(
        modal_card(580., panel(), 12.0)
            .child(popup_header(
                580.,
                popup_close("pc-editor", cx, |this, _w, cx| this.cancel_editor(cx)),
                None,
                title,
            ))
            .child(field_row("Computer", ed.host.clone()))
            .child(field_row("User name", ed.user.clone()))
            .child(field_row("Domain", ed.domain.clone()))
            .child(field_row("Display name", ed.name.clone()))
            .child(field_row("Before connect", ed.pre_cmd.clone()))
            .child(field_row("After disconnect", ed.post_cmd.clone()))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .w(px(120.))
                            .text_sm()
                            .text_color(muted())
                            .child("Desktop size"),
                    )
                    .child(
                        div()
                            .w(px(110.))
                            .p_2()
                            .rounded(px(8.))
                            .bg(input_bg())
                            .child(ed.width.clone()),
                    )
                    .child(div().text_color(muted()).child("×"))
                    .child(
                        div()
                            .w(px(110.))
                            .p_2()
                            .rounded(px(8.))
                            .bg(input_bg())
                            .child(ed.height.clone()),
                    ),
            )
            .child(speed_row(ed.speed, cx))
            .child(
                div()
                    .mt_1()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(checkbox_row(
                        "clipboard",
                        "Redirect clipboard",
                        ed.clipboard,
                        cx,
                    ))
                    .child(checkbox_row(
                        "fullscreen",
                        "Start in full screen",
                        ed.fullscreen,
                        cx,
                    )),
            )
            .when_some(ed.error.clone(), |element, error| {
                element.child(div().text_sm().text_color(danger()).child(error))
            })
            .child(
                div()
                    .mt_2()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        div()
                            .id("editor-cancel")
                            .px_4()
                            .py_2()
                            .rounded(px(8.))
                            .bg(panel_2())
                            .hover(|s| s.bg(hover()))
                            .text_color(text())
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _event, _window, cx| {
                                this.cancel_editor(cx);
                            }))
                            .child("Cancel"),
                    )
                    .child(
                        div()
                            .id("editor-save")
                            .px_4()
                            .py_2()
                            .rounded(px(8.))
                            .bg(accent())
                            .hover(|s| s.bg(accent_hover()))
                            .text_color(on_accent())
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _event, _window, cx| {
                                this.save_editor(cx);
                            }))
                            .child("Save"),
                    ),
            ),
    )
}

// ============================================================================
// Password input state
// ============================================================================

/// "Add client" dialog.
pub(super) fn client_dialog(
    f: &super::ClientForm,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let tiers = nexdesk_core::clients::Tier::ALL.map(|t| {
        let active = f.tier == t;
        div()
            .id(SharedString::from(format!("tier-{}", t.label())))
            .px_3()
            .h(px(28.))
            .flex()
            .items_center()
            .rounded(px(8.))
            .text_sm()
            .cursor_pointer()
            .bg(if active { accent() } else { panel_2() })
            .text_color(if active { on_accent() } else { text() })
            .on_click(cx.listener(move |this, _e, _w, cx| this.set_client_tier(t, cx)))
            .child(t.label())
    });
    modal_overlay(
        modal_card(540., panel(), 12.)
            .child(popup_header(
                540.,
                popup_close("pc-client", cx, |this, _w, cx| this.close_client_dialog(cx)),
                Some("briefcase"),
                "Add custom client",
            ))
            .child(field_row("Client name", f.name.clone()))
            .child(field_row("Contact", f.contact.clone()))
            .child(field_row("Region", f.region.clone()))
            .child(field_row("Primary host", f.host.clone()))
            .child(field_row("Endpoints", f.endpoints.clone()))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .w(px(120.))
                            .text_sm()
                            .text_color(muted())
                            .child("SLA tier"),
                    )
                    .child(div().flex().gap_2().children(tiers)),
            )
            .when_some(f.error.clone(), |d, e| {
                d.child(div().text_sm().text_color(danger()).child(e))
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("client-cancel", "Cancel")
                            .height(36.)
                            .on_click(cx.listener(|this, _e, _w, cx| this.close_client_dialog(cx))),
                    )
                    .child(
                        Button::new("client-save", "Save client")
                            .primary()
                            .height(36.)
                            .on_click(cx.listener(|this, _e, _w, cx| this.save_client(cx))),
                    ),
            ),
    )
}
