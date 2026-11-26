//! Connection editor: New / Edit / Duplicate / Delete.

use super::*;

impl NexDeskApp {
    pub(super) fn selected_profile_cloned(&self) -> Option<Profile> {
        self.selected_profile
            .and_then(|i| self.state.profiles.get(i))
            .cloned()
    }

    pub fn open_editor_new(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_editor(None, window, cx);
        let speed = self.prefs.default_speed;
        if let Some(ed) = self.editor.as_mut() {
            ed.speed = speed;
        }
    }

    /// New connection with the host already filled in (from the network scan).
    pub fn add_discovered(&mut self, host: String, window: &mut Window, cx: &mut Context<Self>) {
        self.open_editor_new(window, cx);
        if let Some(ed) = self.editor.as_ref() {
            ed.host.update(cx, |i, cx| i.set_value(&host, cx));
        }
    }

    pub fn open_editor_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.selected_profile_cloned() {
            Some(p) => self.open_editor(Some(p), window, cx),
            None => {
                self.state.status = "Select a connection to edit.".into();
                cx.notify();
            }
        }
    }

    pub(super) fn open_editor(
        &mut self,
        existing: Option<Profile>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pending_delete = None;
        let original = existing.as_ref().map(|p| p.name.clone());
        let p = existing.unwrap_or_default();

        let name = make_input(cx, "Display name (optional)", &p.name);
        let host = make_input(cx, "host or host:port", &p.host);
        let user = make_input(cx, "User name", &p.user);
        let domain = make_input(cx, "Domain (optional)", &p.domain);
        let pre_cmd = make_input(
            cx,
            "e.g. nmcli con up \"Work VPN\"  (optional)",
            &p.pre_command,
        );
        let post_cmd = make_input(
            cx,
            "e.g. nmcli con down \"Work VPN\"  (optional)",
            &p.post_command,
        );
        let width = make_input(cx, "1920", &p.width.to_string());
        let height = make_input(cx, "1080", &p.height.to_string());
        let first = name.read(cx).focus_handle.clone();
        for input in [
            &name, &host, &user, &domain, &pre_cmd, &post_cmd, &width, &height,
        ] {
            cx.subscribe(input, |this, _, _: &TextInputEvent, cx| {
                if this.editor.is_some() {
                    this.save_editor(cx);
                }
            })
            .detach();
        }

        self.editor = Some(Editor {
            original,
            name,
            host,
            user,
            domain,
            pre_cmd,
            post_cmd,
            width,
            height,
            clipboard: p.clipboard,
            fullscreen: p.fullscreen,
            speed: p.speed,
            open_dropdown: None,
            advanced: false,
            error: None,
        });
        window.focus(&first, cx);
        cx.notify();
    }

    /// Esc: close the top-most popup. A connection request is refused, never accepted.
    pub(super) fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.files_request.is_some() {
            self.answer_files(false);
        } else if self.agent_request.is_some() {
            self.answer_request(false);
        } else if self.remote_trust.is_some() {
            self.remote_trust = None;
            self.remote_msg = "Cancelled. Nothing was connected.".into();
        } else if self.info_dialog.is_some() {
            self.info_dialog = None;
        } else if self.command_palette {
            self.command_palette = false;
        } else if self.user_menu_open {
            self.user_menu_open = false;
        } else if self.card_menu.is_some() {
            self.card_menu = None;
        } else if self.menu_open {
            self.menu_open = false;
        } else if self.password_dialog {
            self.cancel_password_dialog(window, cx);
        } else if self.client_form.is_some() {
            self.client_form = None;
        } else if self
            .editor
            .as_ref()
            .is_some_and(|e| e.open_dropdown.is_some())
        {
            if let Some(ed) = self.editor.as_mut() {
                ed.open_dropdown = None;
            }
        } else if self.editor.is_some() {
            self.editor = None;
        } else if self.vault_dialog.is_some()
            && self.vault_dialog != Some(VaultDlg::ShowRecoveryKey)
        {
            self.vault_dialog = None;
        } else {
            return;
        }
        window.focus(&self.root_focus, cx);
        cx.notify();
    }

    /// Enter on a popup with only an informational purpose closes it, and Enter inside a form
    /// submits that form (just like browser form behavior). Questions about letting someone in
    /// are never answered by a stray Enter.
    pub(super) fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.info_dialog.is_some() {
            self.info_dialog = None;
            window.focus(&self.root_focus, cx);
            cx.notify();
        } else if self.vault_dialog.is_some() {
            self.vault_submit(window, cx);
        } else if self.password_dialog {
            self.connect_selected(window, cx);
        } else if self.client_form.is_some() {
            self.save_client(cx);
        } else if self.command_palette {
            self.run_top_palette_command(window, cx);
        } else if self.editor.is_some() {
            self.save_editor(cx);
        }
    }

    pub(super) fn cancel_editor(&mut self, cx: &mut Context<Self>) {
        self.editor = None;
        cx.notify();
    }

    pub(super) fn toggle_editor_flag(&mut self, flag: &str, cx: &mut Context<Self>) {
        if let Some(ed) = self.editor.as_mut() {
            match flag {
                "clipboard" => ed.clipboard = !ed.clipboard,
                "fullscreen" => ed.fullscreen = !ed.fullscreen,
                "speed-lan" => ed.speed = Speed::Lan,
                "speed-balanced" => ed.speed = Speed::Balanced,
                "speed-slow" => ed.speed = Speed::Slow,
                _ => {}
            }
        }
        cx.notify();
    }

    pub(super) fn toggle_editor_dropdown(&mut self, which: &'static str, cx: &mut Context<Self>) {
        if let Some(ed) = self.editor.as_mut() {
            ed.open_dropdown = if ed.open_dropdown == Some(which) {
                None
            } else {
                Some(which)
            };
        }
        cx.notify();
    }

    pub(super) fn set_editor_resolution(&mut self, w: u16, h: u16, cx: &mut Context<Self>) {
        if let Some(ed) = self.editor.as_mut() {
            let ws = w.to_string();
            let hs = h.to_string();
            ed.width.update(cx, |i, cx| i.set_value(&ws, cx));
            ed.height.update(cx, |i, cx| i.set_value(&hs, cx));
            ed.open_dropdown = None;
        }
        cx.notify();
    }

    pub(super) fn set_editor_speed(&mut self, speed: Speed, cx: &mut Context<Self>) {
        if let Some(ed) = self.editor.as_mut() {
            ed.speed = speed;
            ed.open_dropdown = None;
        }
        cx.notify();
    }

    pub(super) fn toggle_editor_advanced(&mut self, cx: &mut Context<Self>) {
        if let Some(ed) = self.editor.as_mut() {
            ed.advanced = !ed.advanced;
        }
        cx.notify();
    }

    /// Read the dialog fields into a validated profile.
    pub(super) fn build_profile(&self, cx: &App) -> Result<Profile, String> {
        let ed = self.editor.as_ref().ok_or("No editor open")?;
        let host = ed.host.read(cx).value().trim().to_string();
        let user = ed.user.read(cx).value().trim().to_string();
        let domain = ed.domain.read(cx).value().trim().to_string();
        let mut name = ed.name.read(cx).value().trim().to_string();
        if name.is_empty() {
            name = host.clone();
        }
        let width: u16 = ed
            .width
            .read(cx)
            .value()
            .trim()
            .parse()
            .map_err(|_| "Width must be a number".to_string())?;
        let height: u16 = ed
            .height
            .read(cx)
            .value()
            .trim()
            .parse()
            .map_err(|_| "Height must be a number".to_string())?;

        let profile = Profile {
            name,
            host,
            user,
            domain,
            width,
            height,
            clipboard: ed.clipboard,
            fullscreen: ed.fullscreen,
            speed: ed.speed,
            pre_command: ed.pre_cmd.read(cx).value().trim().to_string(),
            post_command: ed.post_cmd.read(cx).value().trim().to_string(),
        };
        profile.validate().map_err(str::to_string)?;
        if file_stem_for(&profile.name).is_none() {
            return Err("Connection name is not usable as a file name".into());
        }
        Ok(profile)
    }

    /// Persist `profile`; returns the refreshed list.
    pub(super) fn persist_profile(&self, profile: &Profile) -> Result<Vec<Profile>, String> {
        let store = self
            .state
            .store
            .as_ref()
            .ok_or("No config directory available on this system")?;
        let original = self.editor.as_ref().and_then(|e| e.original.clone());
        let new_stem = file_stem_for(&profile.name);
        let clashes = store
            .list()
            .iter()
            .any(|p| file_stem_for(&p.name) == new_stem && Some(&p.name) != original.as_ref());
        if clashes {
            return Err("A connection with this name already exists".into());
        }
        store
            .save(profile)
            .map_err(|e| format!("Save failed: {e}"))?;
        if let Some(old) = original {
            if file_stem_for(&old) != new_stem {
                let _ = store.delete(&old); // rename: drop the old file
            }
        }
        Ok(store.list())
    }

    pub(super) fn save_editor(&mut self, cx: &mut Context<Self>) {
        let result = self
            .build_profile(cx)
            .and_then(|p| self.persist_profile(&p).map(|list| (p, list)));
        match result {
            Ok((profile, list)) => {
                if let Some(old) = self.editor.as_ref().and_then(|e| e.original.clone()) {
                    if old != profile.name {
                        self.books.rename_connection(&old, Some(&profile.name));
                        if let Some(v) = self.vault.as_mut() {
                            let _ = v.rename(&old, &profile.name);
                        }
                    }
                }
                self.selected_profile = list.iter().position(|p| p.name == profile.name);
                self.state.selected = self.selected_profile;
                self.state.profiles = list;
                self.state.status = format!("Saved \"{}\" (password is never saved)", profile.name);
                self.editor = None;
            }
            Err(message) => {
                if let Some(ed) = self.editor.as_mut() {
                    ed.error = Some(message);
                }
            }
        }
        cx.notify();
    }

    pub fn duplicate_selected(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut p) = self.selected_profile_cloned() else {
            self.state.status = "Select a connection to duplicate.".into();
            cx.notify();
            return;
        };
        p.name = format!("{} (copy)", p.name);
        let result = match self.state.store.as_ref() {
            Some(store) => store
                .save(&p)
                .map(|_| store.list())
                .map_err(|e| e.to_string()),
            None => Err("No config directory available".to_string()),
        };
        match result {
            Ok(list) => {
                self.selected_profile = list.iter().position(|x| x.name == p.name);
                self.state.selected = self.selected_profile;
                self.state.profiles = list;
                self.state.status = format!("Created \"{}\"", p.name);
            }
            Err(e) => self.state.status = format!("Duplicate failed: {e}"),
        }
        cx.notify();
    }

    pub fn delete_selected(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.selected_profile else {
            self.state.status = "Select a connection to delete.".into();
            cx.notify();
            return;
        };
        let Some(profile) = self.state.profiles.get(index).cloned() else {
            return;
        };
        if self.pending_delete != Some(index) {
            self.pending_delete = Some(index);
            self.state.status = format!("Click Delete again to remove \"{}\".", profile.name);
            cx.notify();
            return;
        }
        self.pending_delete = None;
        let result = match self.state.store.as_ref() {
            Some(store) => store
                .delete(&profile.name)
                .map(|_| store.list())
                .map_err(|e| e.to_string()),
            None => Err("No config directory available".to_string()),
        };
        match result {
            Ok(list) => {
                self.books.rename_connection(&profile.name, None);
                if let Some(v) = self.vault.as_mut() {
                    let _ = v.remove(&profile.name);
                }
                self.state.profiles = list;
                self.selected_profile = None;
                self.state.selected = None;
                self.state.status = format!("Deleted \"{}\"", profile.name);
            }
            Err(e) => self.state.status = format!("Delete failed: {e}"),
        }
        cx.notify();
    }
}
