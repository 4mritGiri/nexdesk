//! Window root: layout of shell, active screen and overlays.

use super::{
    dialogs::{client_dialog, editor_dialog, info_dialog, password_dialog},
    *,
};

impl Render for NexDeskApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.state.sessions.remove_finished();

        let profiles = self.state.profiles.clone();
        let sessions = self.state.sessions.list();
        let active_sessions = sessions.len();

        let status: SharedString = self.state.status.clone().into();

        let filter = self.search_input.read(cx).value().trim().to_lowercase();
        let has_saved_pw = match (
            &self.vault,
            self.selected_profile
                .and_then(|i| self.state.profiles.get(i)),
        ) {
            (Some(v), Some(p)) => v.has(&p.name),
            _ => false,
        };
        if self.poll_remote(cx) {
            window.request_animation_frame(); // keep polling the helper processes
        }
        if self.scan.as_ref().map(|s| !s.is_done()).unwrap_or(false) {
            window.request_animation_frame(); // keep repainting while the scan runs
        }
        let content = match self.nav.screen {
            Screen::Connections => connection_view(
                profiles,
                self.selected_profile,
                self.pending_delete,
                self.grid_view,
                filter,
                has_saved_pw,
                cx,
            )
            .into_any_element(),

            Screen::Sessions => session_view(sessions, cx).into_any_element(),

            Screen::Devices => devices_view(
                &self.state.profiles,
                &self.conn_log,
                &filter,
                self.scan.as_ref(),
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
                cx,
            )
            .into_any_element(),

            Screen::AddressBooks => books_view(
                &self.books,
                self.book_sel,
                &self.state.profiles,
                self.book_input.clone(),
                cx,
            )
            .into_any_element(),

            Screen::Logs(kind) => {
                logs_view(kind, &self.log_entries, &filter, self.confirm_clear, cx)
                    .into_any_element()
            }

            Screen::Clients => clients_view(
                &self.clients.items,
                self.client_filter,
                self.pending_client_delete.as_deref(),
                &filter,
                cx,
            )
            .into_any_element(),

            Screen::Vault => vault_view(self.vault_status(), self.vault_entries(), &filter, cx)
                .into_any_element(),

            Screen::Settings => {
                settings_view(&self.prefs, self.vault_status(), cx).into_any_element()
            }
        };

        let content = match self.nav.screen.page_heading() {
            Some((title, subtitle)) => div()
                .flex()
                .flex_col()
                .gap_4()
                .child(page_header(title, subtitle, Vec::new()))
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
        };

        let client = matches!(window.window_decorations(), Decorations::Client { .. });
        let rounded = client && !window.is_maximized();

        let body = div()
            .flex_1()
            .flex()
            .min_h_0()
            .child(sidebar_view(
                SidebarState {
                    active: self.nav.screen,
                    collapsed: self.sidebar_collapsed,
                    logs_open: self.logs_open,
                    counts: Counts {
                        connections: self.state.profiles.len(),
                        devices: self.state.profiles.len(),
                        clients: self.clients.items.len(),
                        vault: self.vault.as_ref().map_or(0, |v| v.len()),
                        active_sessions: active_sessions,
                    },
                    user: std::env::var("USER").unwrap_or_else(|_| "operator".into()),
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
                            .child(content),
                    )
                    .child(
                        div()
                            .h(px(30.))
                            .px_4()
                            .flex()
                            .items_center()
                            .text_xs()
                            .text_color(muted())
                            .child(status),
                    ),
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
        if let Some(ed) = self.editor.as_ref() {
            main = main.child(editor_dialog(ed, cx));
        } else if self.password_dialog {
            main = main.child(password_dialog(
                self.selected_profile
                    .and_then(|i| self.state.profiles.get(i))
                    .map(|p| p.name.clone())
                    .unwrap_or_else(|| "Connection".into()),
                self.password_input.clone(),
                self.password_error.clone(),
                if self.vault.is_some() {
                    Some(self.save_pw)
                } else {
                    None
                },
                Self::vault_exists(),
                cx,
            ));
        }

        if self.menu_open {
            main = main.child(menu_popover(cx));
        }
        if let Some(d) = self.info_dialog {
            main = main.child(info_dialog(d, cx));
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
            main = main.child(remote_dialog(
                "Allow remote control?",
                vec![
                    "A computer wants to see this screen".to_string() + if self.share_view_only { " (view only)." } else { " and control it." },
                    "Its fingerprint:".into(),
                    fp,
                    "Only allow it if you expect this connection and the fingerprint matches what the other person tells you.".into(),
                ],
                "Allow",
                "Deny",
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
                Self::vault_exists(),
                cx,
            ));
        }

        // Client-side decorations need their own resize handles.
        div()
            .size_full()
            .relative()
            .key_context("NexDesk")
            .track_focus(&self.root_focus)
            .on_action(cx.listener(|this, _: &AppEscape, window, cx| this.escape(window, cx)))
            .on_action(cx.listener(|this, _: &AppConfirm, window, cx| this.confirm(window, cx)))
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

pub(super) fn menu_popover(cx: &mut Context<NexDeskApp>) -> impl IntoElement {
    div()
        .id("menu-backdrop")
        .absolute()
        .inset_0()
        .occlude()
        .on_click(cx.listener(|this, _e, _w, cx| {
            this.menu_open = false;
            cx.notify();
        }))
        .child(
            div()
                .absolute()
                .top(px(54.))
                .right(px(12.))
                .w(px(250.))
                .p_1()
                .rounded(px(12.))
                .bg(popover())
                .border_1()
                .border_color(border())
                .shadow_lg()
                .flex()
                .flex_col()
                .child(menu_item("m-prefs", "Preferences", "", cx, |this, cx| {
                    this.navigate(Screen::Settings, cx)
                }))
                .child(menu_item(
                    "m-keys",
                    "Keyboard Shortcuts",
                    "",
                    cx,
                    |this, _| this.info_dialog = Some(InfoDialog::Shortcuts),
                ))
                .child(div().h(px(1.)).my_1().mx_2().bg(border()))
                .child(menu_item("m-about", "About NexDesk", "", cx, |this, _| {
                    this.info_dialog = Some(InfoDialog::About)
                })),
        )
}
