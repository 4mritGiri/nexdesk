//! Starting sessions: password prompt, launch and disconnect.

use super::*;

impl NexDeskApp {
    /// Start the session; on success optionally remember the password in the vault.
    pub(super) fn launch(
        &mut self,
        profile: Profile,
        password: Secret,
        save: bool,
        cx: &mut Context<Self>,
    ) -> Result<u64, String> {
        let name = profile.name.clone();
        match self.state.sessions.start(profile, password.clone()) {
            Ok((id, _)) => {
                if save {
                    if let Err(e) = self.pw_set(&name, password) {
                        self.state.status =
                            format!("Connected, but the password could not be saved: {e}");
                    }
                }
                self.nav.screen = Screen::Sessions;
                cx.notify();
                Ok(id)
            }
            Err(e) => Err(e.to_string()),
        }
    }

    pub fn open_password_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.selected_profile else {
            self.state.status = "Select a connection first.".into();
            cx.notify();
            return;
        };

        if index >= self.state.profiles.len() {
            self.selected_profile = None;
            self.state.selected = None;
            self.state.status = "The selected connection no longer exists.".into();
            cx.notify();
            return;
        }

        // A saved password (unlocked vault or keyring) skips the prompt.
        if let Some(saved) = self.pw_get(&self.state.profiles[index].name) {
            let profile = self.state.profiles[index].clone();
            match self.launch(profile, saved, false, cx) {
                Ok(id) => {
                    self.state.status = format!("Session #{id} is connecting (saved password)...");
                    self.connecting_status = Some(id);
                }
                Err(e) => self.state.status = format!("Unable to start the RDP session: {e}"),
            }
            cx.notify();
            return;
        }

        self.password_input.update(cx, |input, cx| {
            input.reset(cx);
        });

        self.save_pw = self.pw_ready();
        self.password_error = None;
        self.password_dialog = true;

        let focus_handle = self.password_input.read(cx).focus_handle.clone();

        window.focus(&focus_handle, cx);

        cx.notify();
    }

    /// Select the saved connection called `name` and ask for its password (or connect at once
    /// when the unlocked vault holds it). This is what `nexdesk --connect <name>` does, so a
    /// launcher can start a saved connection while NexDesk itself still asks for the password.
    pub fn connect_to_profile(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        // A manager that has been open for a while may not know connections saved since.
        if let Some(store) = self.state.store.as_ref() {
            self.state.profiles = store.list();
        }

        let wanted = name.trim().to_lowercase();
        let found = self
            .state
            .profiles
            .iter()
            .position(|p| p.name.to_lowercase() == wanted);

        self.nav.screen = Screen::Connections;

        let Some(index) = found else {
            self.selected_profile = None;
            self.state.selected = None;
            self.state.status = format!("No saved connection named \"{}\".", name.trim());
            cx.notify();
            return;
        };

        self.selected_profile = Some(index);
        self.state.selected = Some(index);
        self.open_password_dialog(window, cx);
    }

    /// Reopen the connections that were open when NexDesk was cut off. Those with a saved password
    /// connect at once; the first one that needs a password asks for it, the rest are named.
    pub fn resume_sessions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let names = std::mem::take(&mut self.resume_offer);
        let mut need_password = Vec::new();
        let mut started = 0;
        for name in &names {
            let Some(p) = self
                .state
                .profiles
                .iter()
                .find(|p| &p.name == name)
                .cloned()
            else {
                continue;
            };
            match self.pw_get(&p.name) {
                Some(saved) => match self.launch(p, saved, false, cx) {
                    Ok(_) => started += 1,
                    Err(e) => {
                        self.state.status = format!("Could not reopen \"{name}\": {e}");
                    }
                },
                None => need_password.push(name.clone()),
            }
        }
        if let Some(first) = need_password.first().cloned() {
            self.connect_to_profile(&first, window, cx);
            if need_password.len() > 1 {
                let rest = need_password[1..].join(", ");
                self.state.status = if started > 0 {
                    format!("Reopened {started}. After this one, also open: {rest}")
                } else {
                    format!("After this one, also open: {rest}")
                };
            }
        } else if started > 0 {
            self.state.status = format!(
                "Reopened {started} connection{}.",
                if started == 1 { "" } else { "s" }
            );
        }
        cx.notify();
    }

    pub(super) fn cancel_password_dialog(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.password_input.update(cx, |input, cx| {
            input.reset(cx);
        });

        self.password_error = None;
        self.password_dialog = false;
        self.quick_profile = None;

        cx.notify();
    }

    pub(super) fn connect_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(profile) = self.quick_profile.clone() {
            let password = self.password_input.read(cx).value();
            if password.is_empty() {
                self.password_error = Some("Password is required.".into());
                cx.notify();
                return;
            }
            // never saved: there is no connection to file it under
            match self.launch(profile, Secret::new(password.to_string()), false, cx) {
                Ok(id) => {
                    self.password_input.update(cx, |i, cx| i.reset(cx));
                    self.password_dialog = false;
                    self.quick_profile = None;
                    self.state.status = format!("Quick connect: session #{id} is connecting...");
                    self.connecting_status = Some(id);
                }
                Err(e) => self.password_error = Some(e),
            }
            cx.notify();
            return;
        }
        let Some(index) = self.selected_profile else {
            self.state.status = "Select a connection first.".into();
            cx.notify();
            return;
        };

        let Some(profile) = self.state.profiles.get(index).cloned() else {
            self.state.status = "Selected connection was not found.".into();
            self.selected_profile = None;
            self.state.selected = None;
            cx.notify();
            return;
        };

        let password = self.password_input.read(cx).value();

        if password.is_empty() {
            self.password_error = Some("Password is required.".into());

            let focus_handle = self.password_input.read(cx).focus_handle.clone();

            window.focus(&focus_handle, cx);
            cx.notify();
            return;
        }

        let save = self.save_pw && self.pw_ready();
        match self.launch(profile, Secret::new(password.to_string()), save, cx) {
            Ok(id) => {
                self.password_input.update(cx, |input, cx| {
                    input.reset(cx);
                });
                self.password_error = None;
                self.password_dialog = false;
                self.state.status = format!("Session #{id} is connecting...");
                self.connecting_status = Some(id);
                cx.notify();
            }
            Err(error) => {
                self.password_error = Some(error);
                self.state.status = "Unable to start the RDP session.".into();
                let focus_handle = self.password_input.read(cx).focus_handle.clone();
                window.focus(&focus_handle, cx);
                cx.notify();
            }
        }
    }
}
