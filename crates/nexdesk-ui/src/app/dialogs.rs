//! Modal dialogs: shortcuts, about, password prompt and connection editor.

use super::*;
use crate::components::{
    form_error, form_field, form_footer, form_icon_checkbox, form_icon_field, form_icon_select,
    form_modal, form_modal_titled, form_panel, form_row, form_select, form_select_option,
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
                ("Ctrl+K", "Command palette (search connections and actions)"),
                ("Ctrl+N", "New connection"),
                ("Ctrl+L", "Quick connect (user@host, not saved)"),
                ("Ctrl+I", "Import .rdp files"),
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
    (save_label, none_hint): (&'static str, &'static str),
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
                    .child(div().text_sm().child(save_label))
                    .into_any_element(),
                None => div()
                    .text_xs()
                    .text_color(muted())
                    .child(none_hint)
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

pub(super) fn editor_dialog(
    ed: &Editor,
    books: &AddressBooks,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let (title, subtitle) = if ed.original.is_some() {
        (
            "Edit Remote Connection",
            "Update endpoint credentials, display stream, and session hooks",
        )
    } else {
        (
            "New Remote Connection",
            "Configure endpoint credentials, display stream, and session hooks",
        )
    };

    let violet = gpui::rgb(0xa78bfa);
    let keychain = if cfg!(target_os = "macos") {
        "Save password in macOS Keychain"
    } else {
        "Save password in Keychain Vault"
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

    let depth_label = |d: u8| match d {
        0 => "By quality preset".to_string(),
        16 => "16-bit (fastest)".to_string(),
        _ => "32-bit (best)".to_string(),
    };
    let depth_options: Vec<gpui::AnyElement> = std::iter::once(0u8)
        .chain(nexdesk_core::profiles::COLOR_DEPTHS)
        .map(|d| {
            form_select_option(
                format!("depth-{d}"),
                depth_label(d),
                ed.color_depth == d,
                Box::new(cx.listener(move |this, _e, _w, cx| {
                    this.set_editor_number("depth", d, cx);
                })),
            )
        })
        .collect();
    let opt_options: Vec<gpui::AnyElement> = nexdesk_core::profiles::Optimize::ALL
        .into_iter()
        .map(|o| {
            form_select_option(
                format!("opt-{}", o.cli()),
                o.label(),
                ed.optimize == o,
                Box::new(cx.listener(move |this, _e, _w, cx| {
                    this.set_editor_optimize(o, cx);
                })),
            )
        })
        .collect();
    let fps_label = |f: u8| match f {
        0 => "No limit".to_string(),
        f => format!("{f} FPS"),
    };
    let fps_options: Vec<gpui::AnyElement> = std::iter::once(0u8)
        .chain(nexdesk_core::profiles::FPS_CAPS)
        .map(|f| {
            form_select_option(
                format!("fps-{f}"),
                fps_label(f),
                ed.max_fps == f,
                Box::new(cx.listener(move |this, _e, _w, cx| {
                    this.set_editor_number("fps", f, cx);
                })),
            )
        })
        .collect();

    let vpn_label = if ed.vpn.is_empty() {
        "None (connect directly)".to_string()
    } else {
        ed.vpns
            .iter()
            .find(|v| v.uuid == ed.vpn)
            .map_or_else(|| "Unknown VPN (removed?)".to_string(), |v| v.name.clone())
    };
    let mut vpn_options: Vec<gpui::AnyElement> = vec![form_select_option(
        "vpn-none",
        "None (connect directly)",
        ed.vpn.is_empty(),
        Box::new(cx.listener(|this, _e, _w, cx| this.set_editor_vpn(String::new(), cx))),
    )];
    for v in &ed.vpns {
        let uuid = v.uuid.clone();
        vpn_options.push(form_select_option(
            format!("vpn-{}", v.uuid),
            if v.kind == "wireguard" {
                format!("{} (WireGuard)", v.name)
            } else {
                v.name.clone()
            },
            ed.vpn == v.uuid,
            Box::new(cx.listener(move |this, _e, _w, cx| this.set_editor_vpn(uuid.clone(), cx))),
        ));
    }

    let mut group_options: Vec<gpui::AnyElement> = vec![form_select_option(
        "group-none",
        "No group",
        ed.group.is_none(),
        Box::new(cx.listener(|this, _e, _w, cx| this.set_editor_group(None, cx))),
    )];
    for (i, book) in books.books.iter().enumerate() {
        let name = book.name.clone();
        group_options.push(form_select_option(
            format!("group-{i}"),
            book.name.clone(),
            ed.group.as_deref() == Some(book.name.as_str()),
            Box::new(cx.listener(move |this, _e, _w, cx| {
                this.set_editor_group(Some(name.clone()), cx);
            })),
        ));
    }
    let group_label = ed.group.clone().unwrap_or_else(|| "No group".to_string());

    let keychain_hint = ed.store_hint;

    let body = div()
        .flex()
        .flex_col()
        .gap_4()
        .child(
            form_row()
                .child(form_icon_field(
                    "ed-name",
                    "tag",
                    accent(),
                    "Display Name",
                    None,
                    "Label shown in your connection list. Defaults to the host when left empty.",
                    "monitor",
                    ed.name.clone(),
                ))
                .child(
                    form_icon_field(
                        "ed-domain",
                        "globe",
                        muted(),
                        "Domain",
                        Some("(optional)"),
                        "Windows domain or workgroup used to sign in, for example CORP.",
                        "briefcase",
                        ed.domain.clone(),
                    )
                    .flex_none()
                    .w(px(230.)),
                ),
        )
        .child(
            form_row()
                .child(form_icon_field(
                    "ed-host",
                    "network",
                    ok(),
                    "Host / IP Address",
                    None,
                    "Name or address of the remote computer. Add :port if it is not the default 3389.",
                    "connections",
                    ed.host.clone(),
                ))
                .child(form_icon_field(
                    "ed-user",
                    "user",
                    violet,
                    "Username",
                    None,
                    "Account used to sign in on the remote computer.",
                    "user",
                    ed.user.clone(),
                )),
        )
        .child(
            form_row()
                .child(form_icon_select(
                    "ed-proto",
                    "shield",
                    accent(),
                    "Protocol",
                    "Connection protocol. RDP is the one supported for saved connections today.",
                    "RDP",
                    false,
                    Box::new(|_e, _w, _cx| {}),
                    vec![],
                ))
                .child(form_icon_select(
                    "ed-res",
                    "maximize",
                    accent_hover(),
                    "Resolution",
                    "Size of the remote desktop. Pick a preset or set a custom size under Advanced.",
                    res_label,
                    ed.open_dropdown == Some("res"),
                    Box::new(cx.listener(|this, _e, _w, cx| {
                        this.toggle_editor_dropdown("res", cx);
                    })),
                    res_options,
                ))
                .child(form_icon_select(
                    "ed-speed",
                    "sparkles",
                    warn(),
                    "Quality",
                    "Trades visual effects for speed. Use Slow network on VPN or mobile links.",
                    ed.speed.label(),
                    ed.open_dropdown == Some("speed"),
                    Box::new(cx.listener(|this, _e, _w, cx| {
                        this.toggle_editor_dropdown("speed", cx);
                    })),
                    speed_options,
                ))
                .child(form_icon_select(
                    "ed-group",
                    "layers",
                    ok(),
                    "Group",
                    "Address book this connection is filed under. Manage books on the Books page.",
                    group_label,
                    ed.open_dropdown == Some("group"),
                    Box::new(cx.listener(|this, _e, _w, cx| {
                        this.toggle_editor_dropdown("group", cx);
                    })),
                    group_options,
                )),
        )
        .child(
            form_panel().child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_5()
                            .child(form_icon_checkbox(
                                "ed-clipboard",
                                "clipboard",
                                accent(),
                                "Redirect clipboard",
                                if ed.zero_trust {
                                    "Off: this connection is zero-trust (no clipboard or files)."
                                } else {
                                    "Share copy and paste between this computer and the remote desktop."
                                },
                                ed.clipboard && !ed.zero_trust,
                                !ed.zero_trust,
                                Box::new(cx.listener(|this, _e, _w, cx| {
                                    this.toggle_editor_flag("clipboard", cx);
                                })),
                            ))
                            .child(form_icon_checkbox(
                                "ed-fullscreen",
                                "maximize",
                                accent(),
                                "Start in full screen",
                                "Open the session full screen. Ctrl+Alt+Break toggles it later.",
                                ed.fullscreen,
                                true,
                                Box::new(cx.listener(|this, _e, _w, cx| {
                                    this.toggle_editor_flag("fullscreen", cx);
                                })),
                            ))
                            .child(form_icon_checkbox(
                                "ed-multimon",
                                "monitor",
                                accent(),
                                "Use all my monitors",
                                "Spread the remote desktop over every screen of this computer, \
                                 full screen.",
                                ed.multimon,
                                true,
                                Box::new(cx.listener(|this, _e, _w, cx| {
                                    this.toggle_editor_flag("multimon", cx);
                                })),
                            ))
                            // "Leave on the remote computer" (mstsc audiomode 1) is kept for
                            // imported files but not offered: IronRDP does not send the flag
                            // for it yet, so it would play nowhere; unticking means Off.
                            .child(form_icon_checkbox(
                                "ed-audio",
                                "volume",
                                accent(),
                                "Sound",
                                "Hear the remote computer's sound on this computer. Untick to \
                                 save bandwidth.",
                                ed.audio == nexdesk_core::profiles::Audio::Here,
                                true,
                                Box::new(cx.listener(|this, _e, _w, cx| {
                                    this.toggle_editor_flag("audio", cx);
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
            ),
        )
        .when(ed.advanced, |d| {
            d.child(
                form_panel()
                    .child(
                        form_row()
                            .child(form_icon_field(
                                "ed-width",
                                "move-horizontal",
                                muted(),
                                "Custom Width",
                                None,
                                "Desktop width in pixels (minimum 200).",
                                "move-horizontal",
                                ed.width.clone(),
                            ))
                            .child(form_icon_field(
                                "ed-height",
                                "move-vertical",
                                muted(),
                                "Custom Height",
                                None,
                                "Desktop height in pixels (minimum 200).",
                                "move-vertical",
                                ed.height.clone(),
                            )),
                    )
                    .child(
                        form_row()
                            .child(form_icon_select(
                                "ed-optimize",
                                "monitor",
                                accent_hover(),
                                "Picture",
                                "Sharp text sends every pixel exactly (best for code, documents \
                                 and spreadsheets, uses more bandwidth). Smooth motion uses a \
                                 lossy codec for video and fast scrolling.",
                                ed.optimize.label(),
                                ed.open_dropdown == Some("optimize"),
                                Box::new(cx.listener(|this, _e, _w, cx| {
                                    this.toggle_editor_dropdown("optimize", cx);
                                })),
                                opt_options,
                            ))

                            .child(form_icon_select(
                                "ed-depth",
                                "palette",
                                violet,
                                "Colour depth",
                                "Fewer colours send less data. Leave it to the quality preset \
                                 unless the picture is too slow or too coarse.",
                                depth_label(ed.color_depth),
                                ed.open_dropdown == Some("depth"),
                                Box::new(cx.listener(|this, _e, _w, cx| {
                                    this.toggle_editor_dropdown("depth", cx);
                                })),
                                depth_options,
                            ))
                            .child(form_icon_select(
                                "ed-fps",
                                "zap",
                                accent(),
                                "Frame rate limit",
                                "Draw at most this many pictures a second. Lower saves CPU \
                                 and battery; the server still sends what changes.",
                                fps_label(ed.max_fps),
                                ed.open_dropdown == Some("fps"),
                                Box::new(cx.listener(|this, _e, _w, cx| {
                                    this.toggle_editor_dropdown("fps", cx);
                                })),
                                fps_options,
                            )),
                    )
                    .child(
                        form_row()
                            .child(form_icon_select(
                                "ed-vpn",
                                "shield",
                                ok(),
                                "VPN",
                                if ed.vpns.is_empty() {
                                    "No VPN found in NetworkManager. Add one in Settings → \
                                     Network, then reopen this dialog."
                                } else {
                                    "Connect this NetworkManager VPN first and wait until the \
                                     computer answers. If the VPN fails, NexDesk does not connect."
                                },
                                vpn_label,
                                ed.open_dropdown == Some("vpn"),
                                Box::new(cx.listener(|this, _e, _w, cx| {
                                    this.toggle_editor_dropdown("vpn", cx);
                                })),
                                vpn_options,
                            ))
                            .child(form_icon_checkbox(
                                "ed-vpn-down",
                                "plug-off",
                                muted(),
                                "Disconnect VPN afterwards",
                                "After the last session using it closes, and only if NexDesk \
                                 connected it.",
                                ed.vpn_down_after && !ed.vpn.is_empty(),
                                !ed.vpn.is_empty(),
                                Box::new(cx.listener(|this, _e, _w, cx| {
                                    this.toggle_editor_flag("vpn-down", cx);
                                })),
                            )),
                    )
                    .child(
                        form_row()
                            .child(form_icon_field(
                                "ed-ssh",
                                "terminal",
                                ok(),
                                "SSH jump host",
                                Some("(optional)"),
                                "Reach the computer through an SSH server: [user@]host[:port]. \
                                 Uses your SSH keys or agent; run ssh to that host once in a \
                                 terminal first so its key is known.",
                                "terminal",
                                ed.ssh.clone(),
                            ))
                            .child(form_icon_field(
                                "ed-mac",
                                "power",
                                warn(),
                                "MAC address",
                                Some("(Wake-on-LAN)"),
                                "Network card address used to wake this computer. Filled in \
                                 automatically while it is online on this network; needed \
                                 because the address is forgotten soon after it switches off.",
                                "power",
                                ed.mac.clone(),
                            )),
                    )
                    .child(
                        form_row()
                            .child(form_icon_field(
                                "ed-pre",
                                "terminal",
                                ok(),
                                "Before connect",
                                None,
                                "Program run before connecting, for example to start a VPN. \
                                 If it fails, the connection is not started.",
                                "terminal",
                                ed.pre_cmd.clone(),
                            ))
                            .child(form_icon_field(
                                "ed-post",
                                "plug-off",
                                danger(),
                                "After disconnect",
                                None,
                                "Program run after the session ends, for example to stop a VPN.",
                                "plug-off",
                                ed.post_cmd.clone(),
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_5()
                            .child(form_icon_checkbox(
                                "ed-dynamic-resize",
                                "maximize",
                                accent(),
                                "Resize with the window",
                                "Change the remote resolution when the session window is resized.",
                                ed.dynamic_resize,
                                true,
                                Box::new(cx.listener(|this, _e, _w, cx| {
                                    this.toggle_editor_flag("dynamic-resize", cx);
                                })),
                            ))
                            .child(form_icon_checkbox(
                                "ed-require-nla",
                                "shield",
                                ok(),
                                "Require NLA",
                                "Refuse servers without Network Level Authentication, so you never \
                                 reach a login screen before proving who you are.",
                                ed.require_nla || ed.zero_trust,
                                !ed.zero_trust,
                                Box::new(cx.listener(|this, _e, _w, cx| {
                                    this.toggle_editor_flag("require-nla", cx);
                                })),
                            ))
                            .child(form_icon_checkbox(
                                "ed-zero-trust",
                                "lock",
                                warn(),
                                "Zero trust",
                                "Nothing crosses the connection: no clipboard text, images or \
                                 files in either direction. Also requires NLA.",
                                ed.zero_trust,
                                true,
                                Box::new(cx.listener(|this, _e, _w, cx| {
                                    this.toggle_editor_flag("zero-trust", cx);
                                })),
                            )),
                    ),
            )
        })
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_3()
                .child(form_icon_checkbox(
                    "ed-save-password",
                    "key",
                    warn(),
                    keychain,
                    keychain_hint,
                    ed.save_password,
                    ed.vault_unlocked,
                    Box::new(cx.listener(|this, _e, _w, cx| {
                        this.toggle_editor_flag("save-password", cx);
                    })),
                ))
                .child(
                    div()
                        .font_family("Monospace")
                        .text_xs()
                        .text_color(if ed.vault_unlocked && ed.save_password {
                            ok()
                        } else {
                            dim()
                        })
                        .child("XChaCha20 Protected"),
                ),
        )
        .when(!ed.policy.is_empty(), |d| {
            d.child(
                div()
                    .px_3()
                    .py_2()
                    .rounded(px(8.))
                    .bg(warn().opacity(0.12))
                    .border_1()
                    .border_color(warn().opacity(0.35))
                    .text_xs()
                    .text_color(warn())
                    .child(format!(
                        "Set by your administrator for every connection: {}.",
                        ed.policy.join(", ")
                    )),
            )
        })
        .when_some(ed.error.clone(), |d, err| d.child(form_error(err)));

    modal_overlay(form_modal_titled(
        "editor-modal",
        660.,
        "monitor",
        title,
        subtitle,
        Box::new(cx.listener(|this, _e, _w, cx| this.cancel_editor(cx))),
        body,
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                Button::new("editor-cancel", "Cancel")
                    .height(36.)
                    .on_click(cx.listener(|this, _e, _w, cx| this.cancel_editor(cx))),
            )
            .child(
                Button::new("editor-save", "Save Profile")
                    .icon("check-circle")
                    .primary()
                    .height(36.)
                    .on_click(cx.listener(|this, _e, _w, cx| this.save_editor(cx))),
            ),
    ))
}

/// "Add Secret" / "Edit Secret": a password, token or 2FA key stored encrypted in the vault.
pub(super) fn item_dialog(ed: &ItemEditor, cx: &mut Context<NexDeskApp>) -> impl IntoElement {
    let violet = gpui::rgb(0xa78bfa);
    let editing = ed.id.is_some();
    let category_options: Vec<gpui::AnyElement> = SECRET_CATEGORIES
        .iter()
        .enumerate()
        .map(|(i, name)| {
            form_select_option(
                format!("secret-cat-{i}"),
                *name,
                ed.category == i,
                Box::new(cx.listener(move |this, _e, _w, cx| this.set_item_category(i, cx))),
            )
        })
        .collect();

    let body = div()
        .flex()
        .flex_col()
        .gap_4()
        .child(
            form_row()
                .child(form_icon_field(
                    "sec-title",
                    "tag",
                    accent(),
                    "Title",
                    None,
                    "How this secret is listed, for example Work email or GitHub.",
                    "key",
                    ed.title.clone(),
                ))
                .child(
                    form_icon_select(
                        "sec-category",
                        "layers",
                        ok(),
                        "Category",
                        "Groups secrets under the tabs on the Vault page.",
                        SECRET_CATEGORIES[ed.category.min(SECRET_CATEGORIES.len() - 1)],
                        ed.open_dropdown,
                        Box::new(cx.listener(|this, _e, _w, cx| this.toggle_item_dropdown(cx))),
                        category_options,
                    )
                    .flex_none()
                    .w(px(200.)),
                ),
        )
        .child(
            form_row()
                .child(form_icon_field(
                    "sec-user",
                    "user",
                    violet,
                    "Username",
                    Some("(optional)"),
                    "Account name or e-mail address the password belongs to.",
                    "user",
                    ed.username.clone(),
                ))
                .child(form_icon_field(
                    "sec-url",
                    "globe",
                    muted(),
                    "Site / Host",
                    Some("(optional)"),
                    "Where it is used: a web address, server name or app.",
                    "network",
                    ed.url.clone(),
                )),
        )
        .child(
            div()
                .flex()
                .items_end()
                .gap_2()
                .child(form_icon_field(
                    "sec-secret",
                    "key",
                    warn(),
                    "Password / Secret",
                    None,
                    "The password, token or key to keep. It is stored encrypted and never shown until you ask.",
                    "lock",
                    ed.secret.clone(),
                ))
                .child(
                    Button::new("sec-eye", if ed.reveal { "Hide" } else { "Show" })
                        .icon(if ed.reveal { "eye-off" } else { "eye" })
                        .height(40.)
                        .on_click(cx.listener(|this, _e, _w, cx| this.toggle_item_reveal(cx))),
                )
                .child(
                    Button::new("sec-generate", "Generate")
                        .icon("sparkles")
                        .height(40.)
                        .on_click(
                            cx.listener(|this, _e, _w, cx| this.generate_item_password(cx)),
                        ),
                ),
        )
        .child(
            form_row()
                .child(form_icon_field(
                    "sec-totp",
                    "shield",
                    ok(),
                    "2FA key",
                    Some("(optional)"),
                    "The setup key from the site's two-factor page, or its otpauth:// link. The vault then shows the live 6-digit code.",
                    "lock",
                    ed.totp.clone(),
                ))
                .child(form_icon_field(
                    "sec-notes",
                    "tag",
                    muted(),
                    "Notes",
                    Some("(optional)"),
                    "Anything else worth keeping with this secret. Stored encrypted too.",
                    "terminal",
                    ed.notes.clone(),
                )),
        )
        .when_some(ed.error.clone(), |d, err| d.child(form_error(err)));

    modal_overlay(form_modal_titled(
        "secret-modal",
        660.,
        "key",
        if editing { "Edit Secret" } else { "Add Secret" },
        "Stored in your encrypted vault (XChaCha20-Poly1305)",
        Box::new(cx.listener(|this, _e, _w, cx| this.cancel_item_editor(cx))),
        body,
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                Button::new("secret-cancel", "Cancel")
                    .height(36.)
                    .on_click(cx.listener(|this, _e, _w, cx| this.cancel_item_editor(cx))),
            )
            .child(
                Button::new("secret-save", "Save Secret")
                    .icon("check-circle")
                    .primary()
                    .height(36.)
                    .on_click(cx.listener(|this, _e, _w, cx| this.save_item_editor(cx))),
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

// ============================================================================
// Confirmation alert
// ============================================================================

/// Destructive-action alert: warning icon, title, message, the affected names and
/// Cancel / confirm buttons. Esc cancels; Enter deliberately does nothing here.
pub(super) fn confirm_dialog(d: &ConfirmDialog, cx: &mut Context<NexDeskApp>) -> impl IntoElement {
    const W: f32 = 420.;
    const SHOW: usize = 5;
    let more = d.items.len().saturating_sub(SHOW);

    let has_items = !d.items.is_empty();
    let mut list = div()
        .w_full()
        .max_h(px(170.))
        .p(px(6.))
        .rounded(px(10.))
        .bg(panel_2())
        .border_1()
        .border_color(border())
        .flex()
        .flex_col()
        .gap(px(2.));
    for name in d.items.iter().take(SHOW) {
        list = list.child(
            div()
                .h(px(28.))
                .px(px(8.))
                .flex()
                .items_center()
                .gap_2()
                .child(ico(d.item_icon, 13., muted()))
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(text())
                        .truncate()
                        .child(name.clone()),
                ),
        );
    }
    if more > 0 {
        list = list.child(
            div()
                .px(px(8.))
                .py(px(4.))
                .text_size(px(11.))
                .text_color(dim())
                .child(format!("and {more} more")),
        );
    }

    let cancel = div()
        .id("confirm-cancel")
        .h(px(34.))
        .px(px(16.))
        .flex()
        .items_center()
        .rounded(px(8.))
        .bg(panel_2())
        .border_1()
        .border_color(border())
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(text())
        .cursor_pointer()
        .hover(|s| s.bg(hover()))
        .on_click(cx.listener(|this, _e, w, cx| this.cancel_confirm(w, cx)))
        .child("Cancel");
    let accept = div()
        .id("confirm-accept")
        .h(px(34.))
        .px(px(16.))
        .flex()
        .items_center()
        .gap_2()
        .rounded(px(8.))
        .bg(danger())
        .text_size(px(13.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(gpui::white())
        .cursor_pointer()
        .hover(|s| s.opacity(0.9))
        .on_click(cx.listener(|this, _e, w, cx| this.accept_confirm(w, cx)))
        .child(ico(d.confirm_icon, 14., gpui::white().into()))
        .child(d.confirm_label.clone());

    modal_overlay(
        modal_card(W, popover(), 16.)
            .font_family(crate::components::table::UI_FONT)
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_4()
                    .child(
                        div()
                            .flex_none()
                            .size(px(44.))
                            .rounded_full()
                            .bg(danger_soft())
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(ico("log-alarm", 20., danger())),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(
                                div()
                                    .text_size(px(16.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(text())
                                    .child(d.title.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .line_height(px(18.))
                                    .text_color(muted())
                                    .child(d.message.clone()),
                            ),
                    ),
            )
            .when(has_items, |d| d.child(list))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(dim())
                            .child("Esc to cancel"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(cancel)
                            .child(accept),
                    ),
            ),
    )
}

/// First start: where should connection passwords be saved?
pub(super) fn store_wizard_dialog(cx: &mut Context<NexDeskApp>) -> impl IntoElement {
    use nexdesk_core::settings::PasswordStore as S;
    let width = 560.;
    let option = |id: &'static str,
                  icon: &'static str,
                  tint: gpui::Rgba,
                  title: &'static str,
                  badge: Option<&'static str>,
                  desc: &'static str,
                  to: S,
                  cx: &mut Context<NexDeskApp>| {
        div()
            .id(id)
            .w_full()
            .p_4()
            .flex()
            .items_start()
            .gap_3()
            .rounded(px(12.))
            .border_1()
            .border_color(border())
            .bg(panel_2())
            .cursor_pointer()
            .hover(|s| s.border_color(accent()).bg(row_hover()))
            .on_click(cx.listener(move |this, _e, w, cx| this.set_password_store(to, w, cx)))
            .child(
                div()
                    .size(px(36.))
                    .flex_none()
                    .rounded(px(10.))
                    .bg(input_bg())
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(ico(icon, 18., tint)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(title),
                            )
                            .when_some(badge, |d, b| {
                                d.child(
                                    div()
                                        .px_2()
                                        .rounded_full()
                                        .bg(ok_soft())
                                        .text_xs()
                                        .text_color(ok())
                                        .child(b),
                                )
                            }),
                    )
                    .child(div().text_xs().text_color(muted()).child(desc)),
            )
    };
    modal_overlay(
        modal_card(width, popover(), 14.0)
            .child(popup_header(
                width,
                popup_close("pc-store", cx, |this, _w, cx| {
                    this.store_wizard = false;
                    cx.notify();
                }),
                Some("key"),
                "Welcome to NexDesk",
            ))
            .child(
                div()
                    .text_sm()
                    .text_color(muted())
                    .child("Where should NexDesk keep the passwords of your connections?"),
            )
            .child(option(
                "store-vault",
                "shield",
                ok(),
                "NexDesk vault",
                Some("Recommended"),
                "Encrypted with a master password you choose (Argon2id + XChaCha20-Poly1305). \
                 Only NexDesk can open it, and it locks itself when idle or when the screen locks.",
                S::Vault,
                cx,
            ))
            .child(option(
                "store-keyring",
                "key",
                accent(),
                "Desktop keyring",
                None,
                "GNOME Keyring or KWallet, unlocked with your login. No extra password, but any \
                 program running in your session can read an unlocked keyring.",
                S::Keyring,
                cx,
            ))
            .child(option(
                "store-off",
                "lock",
                muted(),
                "Don't save passwords",
                None,
                "NexDesk asks for the password every time you connect.",
                S::Off,
                cx,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted())
                            .child("You can change this any time in Settings → Saved passwords."),
                    )
                    .child(
                        Button::new("store-later", "Decide later")
                            .height(32.)
                            .on_click(cx.listener(|this, _e, _w, cx| {
                                this.store_wizard = false;
                                cx.notify();
                            })),
                    ),
            ),
    )
}

/// Result of the pre-connection security check.
pub(super) fn security_check_dialog(
    name: &str,
    host: &str,
    findings: Option<&[SecFinding]>,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let width = 560.;
    let mut body = div().flex().flex_col().gap_2();
    match findings {
        None => {
            body = body.child(div().py_4().text_sm().text_color(muted()).child(format!(
                "Checking {host}… (RDP greeting and TLS handshake, no sign-in)"
            )))
        }
        Some(list) => {
            let bad = list.iter().filter(|f| f.0 == "BAD").count();
            let warns = list.iter().filter(|f| f.0 == "WARN").count();
            let (summary, tint) = if bad > 0 {
                (format!("{bad} problem(s) found"), danger())
            } else if warns > 0 {
                (format!("{warns} thing(s) to improve"), warn())
            } else {
                ("Looks good".to_string(), ok())
            };
            body = body.child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tint)
                    .child(summary),
            );
            for (level, title, detail) in list {
                let (glyph, color) = match level.as_str() {
                    "OK" => ("check-circle", ok()),
                    "WARN" => ("info", warn()),
                    "BAD" => ("close", danger()),
                    _ => ("info", muted()),
                };
                body = body.child(
                    div()
                        .flex()
                        .items_start()
                        .gap_3()
                        .py(px(6.))
                        .child(div().pt(px(2.)).child(ico(glyph, 15., color)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(div().text_sm().text_color(text()).child(title.clone()))
                                .when(!detail.is_empty(), |d| {
                                    d.child(
                                        div().text_xs().text_color(muted()).child(detail.clone()),
                                    )
                                }),
                        ),
                );
            }
        }
    }
    modal_overlay(
        modal_card(width, popover(), 14.0)
            .max_h(px(640.))
            .child(popup_header(
                width,
                popup_close("pc-sec", cx, |this, _w, cx| {
                    this.sec_check = None;
                    cx.notify();
                }),
                Some("shield"),
                format!("Security check · {name}"),
            ))
            .child(
                div()
                    .id("sec-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .child(body),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_xs().text_color(dim()).child(
                        "Only the RDP greeting and TLS handshake are used; no password is sent.",
                    ))
                    .child(
                        Button::new("sec-close", "Close")
                            .height(32.)
                            .on_click(cx.listener(|this, _e, _w, cx| {
                                this.sec_check = None;
                                cx.notify();
                            })),
                    ),
            ),
    )
}
