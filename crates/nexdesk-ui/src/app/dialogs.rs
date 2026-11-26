//! Modal dialogs: shortcuts, about, password prompt and connection editor.

use super::*;
use crate::components::{
    form_checkbox, form_error, form_field, form_footer, form_modal, form_row, form_select,
    form_select_option,
};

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

const RES_PRESETS: [(u16, u16, &str); 4] = [
    (1920, 1080, "1920×1080"),
    (2560, 1440, "2560×1440"),
    (1600, 900, "1600×900"),
    (1280, 720, "1280×720"),
];

pub(super) fn editor_dialog(ed: &Editor, cx: &mut Context<NexDeskApp>) -> impl IntoElement {
    let title = if ed.original.is_some() {
        "Edit Remote Connection"
    } else {
        "New Remote Connection"
    };

    let w_val = ed.width.read(cx).value().trim().to_string();
    let h_val = ed.height.read(cx).value().trim().to_string();
    let res_label = if w_val.is_empty() || h_val.is_empty() {
        "1920×1080".to_string()
    } else {
        format!("{w_val}×{h_val}")
    };

    let res_options: Vec<gpui::AnyElement> = RES_PRESETS
        .iter()
        .map(|&(w, h, label)| {
            let selected = w_val == w.to_string() && h_val == h.to_string();
            form_select_option(
                format!("res-{w}x{h}"),
                label,
                selected,
                Box::new(cx.listener(move |this, _e, _w, cx| {
                    this.set_editor_resolution(w, h, cx);
                })),
            )
        })
        .collect();

    let speed_options: Vec<gpui::AnyElement> = [Speed::Lan, Speed::Balanced, Speed::Slow]
        .into_iter()
        .map(|sp| {
            form_select_option(
                format!("speed-{sp:?}"),
                sp.label(),
                ed.speed == sp,
                Box::new(cx.listener(move |this, _e, _w, cx| {
                    this.set_editor_speed(sp, cx);
                })),
            )
        })
        .collect();

    let body = div()
        .flex()
        .flex_col()
        .gap_3p5()
        .child(
            form_row()
                .child(form_field("Display Name", ed.name.clone()))
                .child(
                    form_field("Domain (optional)", ed.domain.clone())
                        .flex_none()
                        .w(px(170.)),
                ),
        )
        .child(
            form_row()
                .child(form_field("Host / IP Address", ed.host.clone()))
                .child(form_field("Username", ed.user.clone())),
        )
        .child(
            form_row()
                .child(form_select(
                    "ed-proto",
                    "Protocol",
                    "RDP",
                    false,
                    Box::new(|_e, _w, _cx| {}),
                    vec![],
                ))
                .child(form_select(
                    "ed-res",
                    "Resolution",
                    res_label,
                    ed.open_dropdown == Some("res"),
                    Box::new(cx.listener(|this, _e, _w, cx| {
                        this.toggle_editor_dropdown("res", cx);
                    })),
                    res_options,
                ))
                .child(form_select(
                    "ed-speed",
                    "Quality",
                    ed.speed.label(),
                    ed.open_dropdown == Some("speed"),
                    Box::new(cx.listener(|this, _e, _w, cx| {
                        this.toggle_editor_dropdown("speed", cx);
                    })),
                    speed_options,
                )),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_3()
                .pt_1()
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_4()
                        .child(form_checkbox(
                            "clipboard",
                            "Redirect clipboard",
                            ed.clipboard,
                            Box::new(cx.listener(|this, _e, _w, cx| {
                                this.toggle_editor_flag("clipboard", cx);
                            })),
                        ))
                        .child(form_checkbox(
                            "fullscreen",
                            "Start in full screen",
                            ed.fullscreen,
                            Box::new(cx.listener(|this, _e, _w, cx| {
                                this.toggle_editor_flag("fullscreen", cx);
                            })),
                        )),
                )
                .child(
                    div()
                        .id("ed-advanced-toggle")
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_xs()
                        .text_color(muted())
                        .cursor_pointer()
                        .hover(|s| s.text_color(text()))
                        .on_click(cx.listener(|this, _e, _w, cx| {
                            this.toggle_editor_advanced(cx);
                        }))
                        .child(if ed.advanced {
                            "Hide advanced"
                        } else {
                            "Advanced"
                        })
                        .child(ico(
                            if ed.advanced {
                                "chevron-down"
                            } else {
                                "chevron-right"
                            },
                            12.,
                            muted(),
                        )),
                ),
        )
        .when(ed.advanced, |d| {
            d.child(
                div()
                    .pt_2()
                    .border_t_1()
                    .border_color(border())
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        form_row()
                            .child(form_field("Custom Width", ed.width.clone()))
                            .child(form_field("Custom Height", ed.height.clone())),
                    )
                    .child(
                        form_row()
                            .child(form_field("Before connect", ed.pre_cmd.clone()))
                            .child(form_field("After disconnect", ed.post_cmd.clone())),
                    ),
            )
        })
        .when_some(ed.error.clone(), |d, err| d.child(form_error(err)));

    modal_overlay(form_modal(
        "editor-modal",
        520.,
        "monitor",
        title,
        Box::new(cx.listener(|this, _e, _w, cx| this.cancel_editor(cx))),
        body,
        form_footer(
            "editor",
            "Save Profile",
            |this, _w, cx| this.cancel_editor(cx),
            |this, _w, cx| this.save_editor(cx),
            cx,
        ),
    ))
}

// ============================================================================
// Custom Client form dialog
// ============================================================================

/// "Add client" dialog using shared reusable form components.
pub(super) fn client_dialog(
    f: &super::ClientForm,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let tier_options: Vec<gpui::AnyElement> = nexdesk_core::clients::Tier::ALL
        .into_iter()
        .map(|t| {
            form_select_option(
                format!("tier-{}", t.label()),
                t.label(),
                f.tier == t,
                Box::new(cx.listener(move |this, _e, _w, cx| this.set_client_tier(t, cx))),
            )
        })
        .collect();

    let body = div()
        .flex()
        .flex_col()
        .gap_3p5()
        .child(
            form_row()
                .child(form_field("Client Name", f.name.clone()))
                .child(form_select(
                    "client-tier",
                    "SLA Tier",
                    f.tier.label(),
                    f.tier_open,
                    Box::new(cx.listener(|this, _e, _w, cx| this.toggle_client_tier_menu(cx))),
                    tier_options,
                )),
        )
        .child(
            form_row()
                .child(form_field("Primary Contact", f.contact.clone()))
                .child(form_field("Region", f.region.clone())),
        )
        .child(
            form_row()
                .child(form_field("Primary Host", f.host.clone()))
                .child(
                    form_field("Endpoints", f.endpoints.clone())
                        .flex_none()
                        .w(px(120.)),
                ),
        )
        .when_some(f.error.clone(), |d, e| d.child(form_error(e)));

    modal_overlay(form_modal(
        "client-modal",
        520.,
        "briefcase",
        "Add Custom Client",
        Box::new(cx.listener(|this, _e, _w, cx| this.close_client_dialog(cx))),
        body,
        form_footer(
            "client",
            "Save Client",
            |this, _w, cx| this.close_client_dialog(cx),
            |this, _w, cx| this.save_client(cx),
            cx,
        ),
    ))
}
