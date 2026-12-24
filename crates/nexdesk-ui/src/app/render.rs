//! Window root: layout of shell, active screen and overlays.

use super::{
    dialogs::{
        client_dialog, confirm_dialog, editor_dialog, info_dialog, item_dialog, password_dialog,
        store_wizard_dialog,
    },
    *,
};
use crate::shell::statusbar::status_bar;

impl Render for NexDeskApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.state.sessions.remove_finished();

        let profiles = self.state.profiles.clone();
        let sessions = self.state.sessions.details();
        let active_sessions = sessions.len();

        let status: SharedString = self.state.status.clone().into();

        let filter = self.search_input.read(cx).value().trim().to_lowercase();
        let has_saved_pw = self
            .selected_profile
            .and_then(|i| self.state.profiles.get(i))
            .is_some_and(|p| self.pw_has(&p.name));
        if self.poll_remote(cx) {
            window.request_animation_frame(); // keep polling the helper processes
        }
        if self.scan.as_ref().map(|s| !s.is_done()).unwrap_or(false) {
            window.request_animation_frame(); // keep repainting while the scan runs
        }
        if self.poll_probes() {
            window.request_animation_frame(); // keep polling until the reachability probes finish
        }
        let online_count = self
            .probes
            .online_among(self.state.profiles.iter().map(|p| p.host.as_str()));
        let saved_pw: std::collections::HashSet<String> = self
            .state
            .profiles
            .iter()
            .filter(|p| self.pw_has(&p.name))
            .map(|p| p.name.clone())
            .collect();
        let conn_extras = crate::screens::connections::ConnExtras {
            books: &self.books,
            saved: &saved_pw,
            vault_unlocked: self.pw_ready(),
            pw_keyring: self.pw_store() == nexdesk_core::settings::PasswordStore::Keyring,
            probes: &self.probes,
            log: &self.conn_log,
            tables: &self.tables,
            card_hover: self.card_hover,
            card_menu_at: self.card_menu_at,
        };
        let content = match self.nav.screen {
            Screen::Connections => div()
                .flex()
                .flex_col()
                .gap_3()
                .child(crate::screens::connections::resume_banner(
                    &self.resume_offer,
                    cx,
                ))
                .child(connection_view(
                    &profiles,
                    self.selected_profile,
                    &filter,
                    self.conn_filter,
                    self.card_menu,
                    self.grid_view,
                    has_saved_pw,
                    online_count,
                    &conn_extras,
                    cx,
                ))
                .into_any_element(),

            Screen::Sessions => session_view(
                sessions,
                &self.session_live,
                self.session_hover,
                self.tables.sort(SESSIONS_SORT, None),
                cx,
            )
            .into_any_element(),

            Screen::Devices => devices_view(
                &self.state.profiles,
                &self.conn_log,
                &filter,
                self.scan.as_ref(),
                &self.probes,
                &saved_pw,
                sessions.len(),
                &self.tables,
                cx,
            )
            .into_any_element(),

            Screen::Remote => remote_view(
                self.remote_addr.clone(),
                &self.remote_msg,
                self.remote_probe.is_some(),
                self.agent.is_some(),
                self.agent_fp.clone(),
                self.relay_input.clone(),
                self.agent_id.clone(),
                self.relay_status.clone(),
                self.share_view_only,
                self.share_clipboard,
                self.viewers.len(),
                self.remote_adv,
                self.chat_log.clone(),
                self.chat_input.clone(),
                &self.state.profiles,
                &self.probes,
                self.remote_mode,
                self.remote_mode_open,
                cx,
            )
            .into_any_element(),

            Screen::AddressBooks => books_view(
                &self.books,
                self.book_sel,
                self.tables.sort(BOOKS_SORT, None),
                &self.state.profiles,
                &saved_pw,
                self.book_input.clone(),
                cx,
            )
            .into_any_element(),

            Screen::Logs(kind) => logs_view(
                kind,
                &self.log_entries,
                &filter,
                self.log_filter,
                self.console_input.clone(),
                self.state
                    .profiles
                    .iter()
                    .find(|p| !p.host.trim().is_empty())
                    .map(|p| (p.name.clone(), p.host.trim().to_string())),
                &self.tables,
                cx,
            )
            .into_any_element(),

            Screen::Clients => clients_view(
                &self.clients.items,
                self.client_filter,
                &filter,
                self.tables.sort(CLIENTS_SORT, None),
                cx,
            )
            .into_any_element(),

            Screen::Vault => vault_view(
                self.vault_status(),
                self.vault_cards(),
                &filter,
                self.tables.sort(VAULT_SORT, None),
                self.vault_filter,
                cx,
            )
            .into_any_element(),

            Screen::Settings => {
                settings_view(&self.prefs, self.vault_status(), cx).into_any_element()
            }
        };

        let content = match self.nav.screen.page_heading() {
            Some((title, subtitle)) => div()
                .w_full()
                .flex()
                .flex_col()
                .gap_4()
                .child(page_header(
                    title,
                    subtitle,
                    if self.nav.screen == Screen::Remote {
                        vec![crate::screens::remote::tunnel_badge()]
                    } else {
                        Vec::new()
                    },
                ))
                .child(content)
                .into_any_element(),
            None => content,
        };

        if matches!(self.nav.screen, Screen::Logs(_) | Screen::Devices)
            && self
                .log_loaded
                .map(|t| t.elapsed().as_secs() >= 3)
                .unwrap_or(true)
        {
            self.refresh_logs();
        }
        let title = self.nav.screen.title();
        let hv = HeaderState {
            title,
            can_back: self.hist_pos > 0,
            can_forward: self.hist_pos + 1 < self.history.len(),
            sidebar_collapsed: self.sidebar_collapsed,
            grid_view: self.grid_view,
            search_open: self.search_open,
            search_input: self.search_input.clone(),
            on_connections: self.nav.screen == Screen::Connections,
            searchable: self.nav.screen.searchable(),
            menu_open: self.menu_open,
            sort_open: self.sort_menu_open,
            quick_open: self.quick_open,
            sortable: sort_spec(self.nav.screen).is_some(),
            sorted: sort_spec(self.nav.screen)
                .is_some_and(|s| self.tables.sort(s.table, None).is_some()),
            selected: self
                .selected_profile
                .and_then(|i| self.state.profiles.get(i))
                .map(|p| (p.name.clone(), p.require_nla || p.zero_trust)),
        };

        let client = matches!(window.window_decorations(), Decorations::Client { .. });
        let rounded = client && !window.is_maximized();

        let body = div()
            .flex_1()
            .flex()
            .min_h_0()
            .child(sidebar_view(
                SidebarState {
                    tree_open: self.tree_open,
                    folders: self.sidebar_folders(),
                    active: self.nav.screen,
                    collapsed: self.sidebar_collapsed,
                    logs_open: self.logs_open,
                    hover: self.sidebar_hover.clone(),
                    counts: Counts {
                        connections: self.state.profiles.len(),
                        devices: self.state.profiles.len(),
                        clients: self.clients.items.len(),
                        vault: self.vault.as_ref().map_or(0, |v| v.len() + v.item_count()),
                        active_sessions,
                    },
                    user: std::env::var("USER").unwrap_or_else(|_| "operator".into()),
                    net_online: online_count,
                    net_total: self.state.profiles.len(),
                    net_avg_ms: self
                        .probes
                        .avg_latency(self.state.profiles.iter().map(|p| p.host.as_str())),
                },
                cx,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id("content-scroll")
                            .flex_1()
                            .min_w_0()
                            .p_6()
                            .overflow_y_scroll()
                            .child(div().w_full().child(content)),
                    )
                    .child(status_bar(status, self.link_security)),
            );

        let mut main = div()
            .size_full()
            .bg(window_bg())
            .text_color(text())
            .flex()
            .flex_col()
            .overflow_hidden()
            .when(rounded, |d| {
                d.rounded(px(12.)).border_1().border_color(border())
            })
            .child(header_view(hv, client, cx))
            .child(body);

        if let Some(f) = self.client_form.as_ref() {
            main = main.child(client_dialog(f, cx));
        }
        if let Some(ed) = self.item_editor.as_ref() {
            main = main.child(item_dialog(ed, cx));
        }
        if let Some(ed) = self.editor.as_ref() {
            main = main.child(editor_dialog(ed, &self.books, cx));
        } else if self.password_dialog {
            let quick = self.quick_profile.as_ref().map(|p| p.name.clone());
            main = main.child(password_dialog(
                quick.clone().unwrap_or_else(|| {
                    self.selected_profile
                        .and_then(|i| self.state.profiles.get(i))
                        .map(|p| p.name.clone())
                        .unwrap_or_else(|| "Connection".into())
                }),
                self.password_input.clone(),
                self.password_error.clone(),
                if self.pw_ready() && quick.is_none() {
                    Some(self.save_pw)
                } else {
                    None
                },
                if quick.is_some() {
                    (
                        "",
                        "Quick connect: the password is not saved. Use \"Save as connection\" to keep it.",
                    )
                } else {
                    self.pw_dialog_texts()
                },
                cx,
            ));
        }

        if self.command_palette {
            main = main.child(command_palette_modal(
                self.palette_input.clone(),
                &profiles,
                cx,
            ));
        }
        if self.menu_open {
            main = main.child(menu_popover(cx));
        }
        if self.quick_open {
            main = main.child(quick_popover(
                self.quick_input.clone(),
                self.quick_error.clone(),
                self.prefs.quick_recent.clone(),
                cx,
            ));
        }
        if self.sort_menu_open {
            if let Some(spec) = sort_spec(self.nav.screen) {
                let picked = self.tables.sort(spec.table, None).is_some();
                let cur = self.tables.sort(spec.table, spec.default);
                main = main.child(sort_popover(spec, cur, picked, cx));
            }
        }
        if self.user_menu_open {
            main = main.child(user_menu_popover(
                std::env::var("USER").unwrap_or_else(|_| "Yaman Admin".into()),
                self.vault.is_some(),
                cx,
            ));
        }
        if let Some(d) = self.info_dialog {
            main = main.child(info_dialog(d, cx));
        }
        if let (true, Some(sel), Screen::AddressBooks) =
            (self.book_picker, self.book_sel, self.nav.screen)
        {
            main = main.child(book_picker_view(&self.books, sel, &self.state.profiles, cx));
        }
        if let Some(d) = self.confirm_dialog.as_ref() {
            main = main.child(confirm_dialog(d, cx));
        }
        if let Some((addr, fp)) = self.remote_trust.clone() {
            main = main.child(remote_dialog(
                "Trust this computer?",
                vec![
                    if nexdesk_network::proto::valid_id(&addr) { format!("First connection to the computer with ID {addr}.") } else { format!("First connection to {addr}.") },
                    "Its fingerprint is:".into(),
                    fp.clone(),
                    "Compare it with the fingerprint shown on that computer (Remote Control > Share this computer). Only continue if they are identical.".into(),
                ],
                "Trust and connect",
                "Cancel",
                cx.listener(move |this, _e, _w, cx| {
                    if let Some((a, f)) = this.remote_trust.take() {
                        let relay = this.pending_relay.clone();
                        this.start_viewer(&a, relay.as_deref(), Some(&f));
                    }
                    cx.notify();
                }),
                cx.listener(|this, _e, _w, cx| {
                    this.remote_trust = None;
                    this.remote_msg = "Cancelled. Nothing was connected.".into();
                    cx.notify();
                }),
            ));
        }
        if let Some((count, bytes, first)) = self.files_request.clone() {
            let size = if bytes >= 1 << 30 {
                format!("{:.1} GB", bytes as f64 / (1u64 << 30) as f64)
            } else {
                format!("{:.1} MB", bytes as f64 / (1u64 << 20) as f64)
            };
            main = main.child(remote_dialog(
                "Receive files?",
                vec![
                    format!("The connected computer wants to send you {count} file(s), {size} in total."),
                    format!("First: {first}"),
                    "They are saved in Downloads/NexDesk. Existing files are never replaced. Only accept files you expect.".into(),
                ],
                "Accept",
                "Decline",
                cx.listener(|this, _e, _w, cx| {
                    this.answer_files(true);
                    cx.notify();
                }),
                cx.listener(|this, _e, _w, cx| {
                    this.answer_files(false);
                    cx.notify();
                }),
            ));
        }
        if let Some(fp) = self.agent_request.clone() {
            let (times, relay) = self.agent_risk.unwrap_or((0, false));
            // the agent can read other windows' titles on X11 only
            let wayland = std::env::var("XDG_SESSION_TYPE")
                .map(|v| v.eq_ignore_ascii_case("wayland"))
                .unwrap_or(false);
            main = main.child(crate::screens::remote::consent_dialog(
                nexdesk_peer::shield::consent_warnings(times, relay, self.agent_helper.as_deref()),
                vec![
                    "A computer wants to see this screen".to_string() + if self.share_view_only { " (view only)." } else { " and control it." },
                    "Its fingerprint:".into(),
                    fp,
                    if wayland {
                        "Only allow it if you expect this connection and the fingerprint matches what the other person tells you.".into()
                    } else {
                        "Only allow it if you expect this connection and the fingerprint matches what the other person tells you. Windows that look like banking, payment or password apps are hidden from it.".into()
                    },
                ],
                self.allow_wait(),
                cx.listener(|this, _e, _w, cx| {
                    this.answer_request(true);
                    cx.notify();
                }),
                cx.listener(|this, _e, _w, cx| {
                    this.answer_request(false);
                    cx.notify();
                }),
            ));
        }
        if let Some(fp) = self.agent_session.clone() {
            main = main.child(crate::screens::remote::controlled_banner(
                &fp,
                self.session_helper.as_deref(),
                self.helper_name.clone(),
                cx,
            ));
        }
        if self.help_open {
            // the ID (through the relay, from anywhere) or this computer's address (same network)
            let relay_set = !self.relay_input.read(cx).value().trim().is_empty();
            let (code, note) = match (&self.agent_id, relay_set) {
                (Some(id), _) => (
                    Some(format!("{} {} {}", &id[..3], &id[3..6], &id[6..])),
                    "This is your computer's number. They type it into NexDesk under Remote Control."
                        .to_string(),
                ),
                (None, true) => (None, "Getting your number from the relay server…".to_string()),
                (None, false) => match nexdesk_peer::local::lan_address() {
                    Some(ip) => (
                        Some(ip.to_string()),
                        "This is your computer's address. It works for a helper on the same network (same Wi-Fi or office). For help over the internet, set a relay server under Remote Control first.".to_string(),
                    ),
                    None => (
                        None,
                        "This computer is not on a network. Connect to the internet or set a relay server under Remote Control.".to_string(),
                    ),
                },
            };
            main = main.child(crate::screens::remote::help_dialog(
                code,
                note,
                self.agent_fp.clone(),
                cx,
            ));
        }
        if let Some((name, host, found)) = &self.sec_check {
            main = main.child(crate::app::dialogs::security_check_dialog(
                name,
                host,
                found.as_deref(),
                cx,
            ));
        }
        if self.store_wizard && self.vault_dialog.is_none() {
            main = main.child(store_wizard_dialog(cx));
        }
        if let Some(k) = self.vault_dialog {
            main = main.child(vault_dialog_view(
                k,
                [
                    self.vault_pw1.clone(),
                    self.vault_pw2.clone(),
                    self.vault_rec.clone(),
                ],
                self.vault_error.clone(),
                self.vault_new_key.clone(),
                self.vault_verify,
                self.vault_reveal,
                cx,
            ));
        }

        // Client-side decorations need their own resize handles.
        div()
            .size_full()
            .relative()
            .key_context("NexDesk")
            .track_focus(&self.root_focus)
            // Any input counts as activity for the vault idle auto-lock (no repaint needed).
            .on_mouse_move(cx.listener(|this, _: &gpui::MouseMoveEvent, _w, _cx| {
                this.last_activity = std::time::Instant::now();
            }))
            .capture_any_mouse_down(cx.listener(|this, _: &gpui::MouseDownEvent, _w, _cx| {
                this.last_activity = std::time::Instant::now();
            }))
            .capture_key_down(cx.listener(|this, _: &gpui::KeyDownEvent, _w, _cx| {
                this.last_activity = std::time::Instant::now();
            }))
            .on_action(cx.listener(|this, _: &AppEscape, window, cx| this.escape(window, cx)))
            .on_action(cx.listener(|this, _: &AppConfirm, window, cx| this.confirm(window, cx)))
            .on_action(cx.listener(|this, _: &AppCommandPalette, window, cx| {
                this.toggle_command_palette(window, cx)
            }))
            .on_action(cx.listener(|this, _: &AppNewConnection, window, cx| {
                this.open_editor_new(window, cx)
            }))
            .on_action(cx.listener(|this, _: &AppImport, _window, cx| this.import_rdp_dialog(cx)))
            .on_action(
                cx.listener(|this, _: &AppQuickConnect, window, cx| this.toggle_quick(window, cx)),
            )
            // Solid layer under everything, so nothing from the desktop shows through the window.
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(bg())
                    .when(rounded, |d| d.rounded(px(12.))),
            )
            .child(main)
            .when(client && !window.is_maximized(), |d| {
                d.children(resize_handles())
            })
    }
}

pub(super) fn resize_handles() -> Vec<gpui::AnyElement> {
    use gpui::CursorStyle as C;
    use ResizeEdge as E;
    const T: f32 = 5.;
    const K: f32 = 12.;
    let mk = |id: &'static str, edge: E, cursor: C| {
        div()
            .id(id)
            .absolute()
            .cursor(cursor)
            .on_mouse_down(MouseButton::Left, move |_, window, _| {
                window.start_window_resize(edge)
            })
    };
    vec![
        mk("rz-t", E::Top, C::ResizeUpDown)
            .top_0()
            .left(px(K))
            .right(px(K))
            .h(px(T))
            .into_any_element(),
        mk("rz-b", E::Bottom, C::ResizeUpDown)
            .bottom_0()
            .left(px(K))
            .right(px(K))
            .h(px(T))
            .into_any_element(),
        mk("rz-l", E::Left, C::ResizeLeftRight)
            .left_0()
            .top(px(K))
            .bottom(px(K))
            .w(px(T))
            .into_any_element(),
        mk("rz-r", E::Right, C::ResizeLeftRight)
            .right_0()
            .top(px(K))
            .bottom(px(K))
            .w(px(T))
            .into_any_element(),
        mk("rz-tl", E::TopLeft, C::ResizeUpLeftDownRight)
            .top_0()
            .left_0()
            .size(px(K))
            .into_any_element(),
        mk("rz-tr", E::TopRight, C::ResizeUpRightDownLeft)
            .top_0()
            .right_0()
            .size(px(K))
            .into_any_element(),
        mk("rz-bl", E::BottomLeft, C::ResizeUpRightDownLeft)
            .bottom_0()
            .left_0()
            .size(px(K))
            .into_any_element(),
        mk("rz-br", E::BottomRight, C::ResizeUpLeftDownRight)
            .bottom_0()
            .right_0()
            .size(px(K))
            .into_any_element(),
    ]
}
pub(super) fn menu_item(
    id: &'static str,
    label: &'static str,
    shortcut: &'static str,
    cx: &mut Context<NexDeskApp>,
    f: fn(&mut NexDeskApp, &mut Context<NexDeskApp>),
) -> impl IntoElement {
    div()
        .id(id)
        .h(px(34.))
        .px_3()
        .rounded(px(8.))
        .flex()
        .items_center()
        .justify_between()
        .text_sm()
        .cursor_pointer()
        .hover(|s| s.bg(row_hover()))
        .on_click(cx.listener(move |this, _e, _w, cx| {
            this.menu_open = false;
            f(this, cx);
            cx.notify();
        }))
        .child(label)
        .child(div().text_xs().text_color(muted()).child(shortcut))
}

/// One row of the header "⋯" menu: icon, label, shortcut.
#[allow(clippy::too_many_arguments)]
fn menu_row(
    id: &'static str,
    icon: &'static str,
    tint: gpui::Rgba,
    label: &'static str,
    label_color: gpui::Rgba,
    shortcut: &'static str,
    cx: &mut Context<NexDeskApp>,
    f: fn(&mut NexDeskApp, &mut Window, &mut Context<NexDeskApp>),
) -> impl IntoElement {
    div()
        .id(id)
        .h(px(36.))
        .px(px(10.))
        .rounded(px(8.))
        .flex()
        .items_center()
        .gap(px(12.))
        .text_size(px(13.5))
        .text_color(label_color)
        .cursor_pointer()
        .hover(|s| s.bg(row_hover()))
        .on_click(cx.listener(move |this, _e, w, cx| {
            this.menu_open = false;
            f(this, w, cx);
            cx.notify();
        }))
        .child(ico(icon, 16., tint))
        .child(div().flex_1().child(label))
        .when(!shortcut.is_empty(), |d| {
            d.child(
                div()
                    .text_size(px(11.5))
                    .font_family("Monospace")
                    .text_color(dim())
                    .child(shortcut),
            )
        })
}

fn menu_divider() -> impl IntoElement {
    div().h(px(1.)).my(px(5.)).mx(px(4.)).bg(border())
}

/// Popover card under a header button (`right` = distance from the window's right edge).
fn header_popover(
    id: &'static str,
    right: f32,
    width: f32,
    cx: &mut Context<NexDeskApp>,
) -> (gpui::Stateful<gpui::Div>, gpui::Div) {
    let backdrop = div()
        .id(id)
        .absolute()
        .inset_0()
        .occlude()
        .on_click(cx.listener(|this, _e, _w, cx| {
            this.menu_open = false;
            this.sort_menu_open = false;
            this.quick_open = false;
            cx.notify();
        }));
    let card = div()
        .absolute()
        .top(px(52.))
        .right(px(right))
        .w(px(width))
        .p(px(6.))
        .rounded(px(12.))
        .bg(popover())
        .border_1()
        .border_color(border())
        .shadow_lg()
        .flex()
        .flex_col();
    (backdrop, card)
}

pub(super) fn menu_popover(cx: &mut Context<NexDeskApp>) -> impl IntoElement {
    let (backdrop, card) = header_popover("menu-backdrop", 12., 236., cx);
    backdrop.child(
        card.child(menu_row(
            "m-cmd",
            "command",
            icon(),
            "Command Palette",
            text(),
            "⌘K",
            cx,
            |this, w, cx| this.toggle_command_palette(w, cx),
        ))
        .child(menu_row(
            "m-new",
            "plus-circle",
            icon(),
            "New Connection",
            text(),
            "⌘N",
            cx,
            |this, w, cx| this.open_editor_new(w, cx),
        ))
        .child(menu_row(
            "m-import",
            "file-import",
            icon(),
            "Import .rdp Profile",
            text(),
            "⌘I",
            cx,
            |this, _w, cx| this.import_rdp_dialog(cx),
        ))
        .child(menu_divider())
        .child(menu_row(
            "m-wol",
            "power",
            warn(),
            "Broadcast Wake-on-LAN",
            warn(),
            "",
            cx,
            |this, _w, cx| this.broadcast_wol(cx),
        ))
        .child(menu_row(
            "m-ping",
            "activity",
            ok(),
            "Ping All Subnets",
            ok(),
            "",
            cx,
            |this, _w, cx| this.ping_all_subnets(cx),
        ))
        .child(menu_divider())
        .child(menu_row(
            "m-prefs",
            "settings",
            icon(),
            "Preferences",
            text(),
            "⌘,",
            cx,
            |this, _w, cx| this.navigate(Screen::Settings, cx),
        ))
        .child(menu_row(
            "m-keys",
            "keyboard",
            icon(),
            "Keyboard Shortcuts",
            text(),
            "",
            cx,
            |this, _w, _cx| this.info_dialog = Some(InfoDialog::Shortcuts),
        ))
        .child(menu_row(
            "m-about",
            "info",
            icon(),
            "About NexDesk",
            text(),
            "",
            cx,
            |this, _w, _cx| this.info_dialog = Some(InfoDialog::About),
        )),
    )
}

/// Header ⚡ button: connect to `user@host[:port]` without saving a connection first.
pub(super) fn quick_popover(
    input: Entity<TextInput>,
    error: Option<String>,
    recent: Vec<String>,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let (backdrop, card) = header_popover("quick-backdrop", 108., 360., cx);
    let handle = input.read(cx).focus_handle.clone();
    let section = |t: &'static str| {
        div()
            .px(px(10.))
            .pt(px(6.))
            .pb(px(6.))
            .text_size(px(11.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(dim())
            .child(t)
    };
    let mut card = card
        // clicks inside must not reach the backdrop, which closes the popover
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(section("QUICK CONNECT"))
        .child(
            div()
                .px(px(6.))
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h(px(36.))
                        .px_3()
                        .rounded(px(9.))
                        .bg(input_bg())
                        .border_1()
                        .border_color(if error.is_some() { danger() } else { accent() })
                        .flex()
                        .items_center()
                        .gap_2()
                        .font_family("Monospace")
                        .text_size(px(13.))
                        .cursor(gpui::CursorStyle::IBeam)
                        .on_mouse_down(MouseButton::Left, move |_e, window, cx| {
                            window.focus(&handle, cx);
                        })
                        .child(ico("zap", 14., accent()))
                        .child(div().flex_1().min_w_0().child(input)),
                )
                .child(
                    Button::new("quick-go", "Connect")
                        .primary()
                        .height(36.)
                        .on_click(cx.listener(|this, _e, w, cx| this.quick_connect(w, cx))),
                ),
        )
        .child(
            div()
                .px(px(10.))
                .pt(px(6.))
                .text_size(px(11.5))
                .text_color(if error.is_some() { danger() } else { dim() })
                .child(error.unwrap_or_else(|| {
                    "user@host or DOMAIN\\user@host:port · Enter connects · nothing is saved"
                        .to_string()
                })),
        )
        .child(
            div().px(px(6.)).pt(px(8.)).pb(px(2.)).child(
                div()
                    .id("quick-save")
                    .h(px(30.))
                    .px(px(10.))
                    .rounded(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .text_size(px(12.5))
                    .text_color(muted())
                    .cursor_pointer()
                    .hover(|s| s.bg(row_hover()).text_color(text()))
                    .on_click(cx.listener(|this, _e, w, cx| this.quick_save(w, cx)))
                    .child(ico("plus-circle", 14., icon()))
                    .child("Save as connection…"),
            ),
        );
    if !recent.is_empty() {
        card = card
            .child(div().h(px(1.)).my(px(4.)).mx(px(6.)).bg(border()))
            .child(section("RECENT"));
        for (i, r) in recent.into_iter().enumerate() {
            let (go, rm) = (r.clone(), r.clone());
            card = card.child(
                div()
                    .id(SharedString::from(format!("quick-recent-{i}")))
                    .h(px(32.))
                    .px(px(10.))
                    .mx(px(0.))
                    .rounded(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .cursor_pointer()
                    .hover(|s| s.bg(row_hover()))
                    .on_click(cx.listener(move |this, _e, w, cx| this.quick_connect_to(&go, w, cx)))
                    .child(ico("monitor", 14., icon()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family("Monospace")
                            .text_size(px(12.5))
                            .text_color(text())
                            .child(r),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("quick-forget-{i}")))
                            .size(px(22.))
                            .rounded(px(6.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .hover(|s| s.bg(hover()))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |this, _e, _w, cx| {
                                cx.stop_propagation();
                                this.forget_quick(&rm, cx)
                            }))
                            .child(ico("close", 11., dim())),
                    ),
            );
        }
    }
    backdrop.child(card)
}

/// Header sort button: how the current screen's list is ordered.
pub(super) fn sort_popover(
    spec: super::sorting::SortSpec,
    current: Option<crate::components::table::TableSort>,
    picked: bool,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let (backdrop, card) = header_popover("sort-backdrop", 62., 230., cx);
    let mut card = card.child(
        div()
            .px(px(10.))
            .pt(px(4.))
            .pb(px(6.))
            .text_size(px(11.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(dim())
            .child(spec.heading),
    );
    for &(col, label, glyph) in spec.by {
        let on = current.filter(|s| s.col == col);
        card = card.child(
            div()
                .id(SharedString::from(format!("sort-{col}")))
                .h(px(34.))
                .px(px(10.))
                .rounded(px(8.))
                .flex()
                .items_center()
                .gap(px(12.))
                .text_size(px(13.5))
                .text_color(if on.is_some() { accent_hover() } else { text() })
                .cursor_pointer()
                .hover(|s| s.bg(row_hover()))
                .on_click(cx.listener(move |this, _e, _w, cx| this.header_sort(col, cx)))
                .child(ico(
                    glyph,
                    16.,
                    if on.is_some() { accent_hover() } else { icon() },
                ))
                .child(div().flex_1().child(label))
                .when_some(on, |d, s| {
                    d.child(ico(
                        if s.asc { "chevron-up" } else { "chevron-down" },
                        14.,
                        accent_hover(),
                    ))
                }),
        );
    }
    if picked {
        card = card
            .child(div().h(px(1.)).my(px(4.)).mx(px(6.)).bg(border()))
            .child(
                div()
                    .id("sort-reset")
                    .h(px(32.))
                    .px(px(10.))
                    .rounded(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .text_size(px(13.))
                    .text_color(muted())
                    .cursor_pointer()
                    .hover(|s| s.bg(row_hover()))
                    .on_click(cx.listener(|this, _e, _w, cx| this.header_sort_reset(cx)))
                    .child(ico("refresh", 15., icon()))
                    .child("Default order"),
            );
    }
    backdrop.child(card)
}

pub(super) fn user_menu_popover(
    user: String,
    vault_unlocked: bool,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    div()
        .id("user-menu-backdrop")
        .absolute()
        .inset_0()
        .occlude()
        .on_click(cx.listener(|this, _e, _w, cx| {
            this.user_menu_open = false;
            cx.notify();
        }))
        .child(
            div()
                .absolute()
                .bottom(px(92.))
                .left(px(12.))
                .w(px(230.))
                .p_2()
                .rounded(px(12.))
                .bg(popover())
                .border_1()
                .border_color(border())
                .shadow_lg()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .px_3()
                        .py_2()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(user.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted())
                                .child(format!("{user}@nexdesk.local")),
                        ),
                )
                .child(div().h(px(1.)).my_1().bg(border()))
                .child(menu_item(
                    "um-prefs",
                    "Preferences",
                    "⌘,",
                    cx,
                    |this, cx| {
                        this.user_menu_open = false;
                        this.navigate(Screen::Settings, cx);
                    },
                ))
                .child(
                    div()
                        .id("um-vault")
                        .h(px(34.))
                        .px_3()
                        .rounded(px(8.))
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_sm()
                        .text_color(warn())
                        .cursor_pointer()
                        .hover(|s| s.bg(row_hover()))
                        .on_click(cx.listener(move |this, _e, w, cx| {
                            this.user_menu_open = false;
                            if vault_unlocked {
                                this.lock_vault(cx);
                            } else {
                                this.open_vault_dialog(VaultDlg::Unlock, w, cx);
                            }
                            cx.notify();
                        }))
                        .child(ico("lock", 14., warn()))
                        .child(if vault_unlocked {
                            "Lock Keychain Vault"
                        } else {
                            "Unlock Keychain Vault"
                        }),
                ),
        )
}

pub(super) fn command_palette_modal(
    input: Entity<TextInput>,
    profiles: &[Profile],
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let q = input.read(cx).value().trim().to_lowercase();
    let handle = input.read(cx).focus_handle.clone();

    let mut list = div()
        .id("cp-list")
        .flex()
        .flex_col()
        .gap_1()
        .max_h(px(340.))
        .overflow_y_scroll();
    let mut count = 0usize;

    // 1. Dynamic "Connect to <Host>" rows from saved profiles, best match first
    let ranked = nexdesk_core::quick::rank(
        &q,
        profiles.iter().map(|p| (p.name.as_str(), p.host.as_str())),
    );
    // an address that is not saved: offer to quick-connect to it
    let typed = input.read(cx).value().trim().to_string();
    if ranked.is_empty() && nexdesk_core::quick::looks_like_address(&typed) {
        count += 1;
        let t = typed.clone();
        list = list.child(
            div()
                .id("cp-quick")
                .h(px(38.))
                .px_3()
                .rounded(px(8.))
                .flex()
                .items_center()
                .justify_between()
                .cursor_pointer()
                .bg(accent_soft())
                .hover(|s| s.bg(row_hover()))
                .on_click(cx.listener(move |this, _e, w, cx| {
                    this.command_palette = false;
                    this.quick_connect_to(&t, w, cx);
                }))
                .child(
                    div()
                        .text_sm()
                        .text_color(text())
                        .truncate()
                        .child(format!("Quick connect to {typed}")),
                )
                .child(div().text_xs().text_color(muted()).child("Enter")),
        );
    }
    for idx in ranked {
        let Some(p) = profiles.get(idx) else { continue };
        let label = format!("Connect to {} ({})", p.name, p.host);
        let is_first = count == 0;
        count += 1;
        list = list.child(
            div()
                .id(SharedString::from(format!("cp-prof-{idx}")))
                .h(px(38.))
                .px_3()
                .rounded(px(8.))
                .flex()
                .items_center()
                .justify_between()
                .cursor_pointer()
                .bg(if is_first {
                    accent_soft()
                } else {
                    command_palette_bg()
                })
                .hover(|s| s.bg(row_hover()))
                .on_click(cx.listener(move |this, _e, w, cx| {
                    this.command_palette = false;
                    this.selected_profile = Some(idx);
                    this.state.selected = Some(idx);
                    this.open_password_dialog(w, cx);
                }))
                .child(div().text_sm().text_color(text()).truncate().child(label))
                .child(
                    div()
                        .flex_none()
                        .px_2()
                        .h(px(20.))
                        .rounded(px(5.))
                        .bg(panel_2())
                        .border_1()
                        .border_color(border())
                        .flex()
                        .items_center()
                        .text_xs()
                        .text_color(muted())
                        .child("RDP"),
                ),
        );
    }

    // 2. Navigation and action commands
    for (id, label, hint) in NexDeskApp::palette_items() {
        if !q.is_empty() && !label.to_lowercase().contains(&q) {
            continue;
        }
        let is_first = count == 0;
        count += 1;
        let id_str = *id;
        list = list.child(
            div()
                .id(SharedString::from(format!("cp-{id_str}")))
                .h(px(38.))
                .px_3()
                .rounded(px(8.))
                .flex()
                .items_center()
                .justify_between()
                .cursor_pointer()
                .bg(if is_first {
                    accent_soft()
                } else {
                    command_palette_bg()
                })
                .hover(|s| s.bg(row_hover()))
                .on_click(cx.listener(move |this, _e, w, cx| {
                    this.execute_palette_item(id_str, w, cx);
                }))
                .child(div().text_sm().text_color(text()).truncate().child(*label))
                .child(
                    div()
                        .flex_none()
                        .px_2()
                        .h(px(20.))
                        .rounded(px(5.))
                        .bg(panel_2())
                        .border_1()
                        .border_color(border())
                        .flex()
                        .items_center()
                        .text_xs()
                        .text_color(muted())
                        .child(*hint),
                ),
        );
    }

    if count == 0 {
        list = list.child(
            div()
                .p_6()
                .flex()
                .justify_center()
                .text_sm()
                .text_color(muted())
                .child("No matching commands or hosts."),
        );
    }

    div()
        .id("cp-backdrop")
        .absolute()
        .inset_0()
        .occlude()
        .bg(scrim_bg())
        .flex()
        .justify_center()
        .pt(px(88.))
        .on_click(cx.listener(|this, _e, w, cx| {
            this.command_palette = false;
            w.focus(&this.root_focus, cx);
            cx.notify();
        }))
        .child(
            div()
                .id("cp-card")
                .w(px(560.))
                .max_h(px(420.))
                .rounded(px(14.))
                .bg(command_palette_bg())
                .border_1()
                .border_color(border_strong())
                .shadow_lg()
                .flex()
                .flex_col()
                .overflow_hidden()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .h(px(48.))
                        .px_4()
                        .border_b_1()
                        .border_color(border())
                        .flex()
                        .items_center()
                        .gap_3()
                        .cursor(CursorStyle::IBeam)
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            window.focus(&handle, cx);
                        })
                        .child(ico("search", 15., accent()))
                        .child(div().flex_1().child(input))
                        .child(
                            div()
                                .id("cp-esc")
                                .flex_none()
                                .px_2()
                                .h(px(22.))
                                .rounded(px(5.))
                                .bg(panel_2())
                                .border_1()
                                .border_color(border())
                                .flex()
                                .items_center()
                                .text_xs()
                                .text_color(muted())
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _e, w, cx| {
                                    this.command_palette = false;
                                    w.focus(&this.root_focus, cx);
                                    cx.notify();
                                }))
                                .child("ESC"),
                        ),
                )
                .child(div().p_2().child(list)),
        )
}

impl NexDeskApp {
    /// The sidebar folder tree: each address book with its connections, then "Other" for
    /// connections in no book. Empty when there are no books (the tree adds nothing then).
    fn sidebar_folders(&self) -> Vec<crate::shell::sidebar::Folder> {
        use crate::shell::sidebar::{Folder, TreeItem};
        if self.books.books.is_empty() {
            return Vec::new();
        }
        let item = |name: &str| {
            let online = self
                .state
                .profiles
                .iter()
                .find(|p| p.name == name)
                .and_then(|p| self.probes.latency_of(&p.host))
                .map(|ms| ms.is_some());
            TreeItem {
                name: name.to_string().into(),
                online,
            }
        };
        let exists = |n: &String| self.state.profiles.iter().any(|p| &p.name == n);
        let mut folders: Vec<Folder> = self
            .books
            .books
            .iter()
            .map(|b| Folder {
                name: b.name.clone().into(),
                open: self.folders_open.contains(&b.name),
                items: b.members.iter().filter(|m| exists(m)).map(|m| item(m)).collect(),
            })
            .collect();
        let other: Vec<TreeItem> = self
            .state
            .profiles
            .iter()
            .filter(|p| !self.books.books.iter().any(|b| b.members.contains(&p.name)))
            .map(|p| item(&p.name))
            .collect();
        if !other.is_empty() {
            folders.push(Folder {
                name: "Other".into(),
                open: self.folders_open.contains("Other"),
                items: other,
            });
        }
        folders
    }
}
