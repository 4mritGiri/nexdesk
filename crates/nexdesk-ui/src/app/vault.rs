//! Password vault: unlock, create, lock and per-connection secrets.

use super::*;

impl NexDeskApp {
    pub(super) fn vault_file() -> Option<std::path::PathBuf> {
        nexdesk_core::vault::default_path()
    }

    pub(super) fn vault_exists() -> bool {
        Self::vault_file()
            .map(|p| Vault::exists(&p))
            .unwrap_or(false)
    }

    pub fn open_vault_dialog(
        &mut self,
        kind: VaultDlg,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for i in [&self.vault_pw1, &self.vault_pw2, &self.vault_rec] {
            i.update(cx, |i, cx| i.reset(cx));
        }
        self.set_vault_reveal(false, cx);
        self.vault_error = None;
        self.vault_dialog = Some(kind);
        let first = match kind {
            VaultDlg::UseRecovery => self.vault_rec.read(cx).focus_handle.clone(),
            _ => self.vault_pw1.read(cx).focus_handle.clone(),
        };
        window.focus(&first, cx);
        cx.notify();
    }

    pub fn close_vault_dialog(&mut self, cx: &mut Context<Self>) {
        self.vault_dialog = None;
        self.vault_error = None;
        self.vault_new_key = None;
        for i in [&self.vault_pw1, &self.vault_pw2, &self.vault_rec] {
            i.update(cx, |i, cx| i.reset(cx));
        }
        self.set_vault_reveal(false, cx);
        cx.notify();
    }

    fn set_vault_reveal(&mut self, reveal: bool, cx: &mut Context<Self>) {
        self.vault_reveal = reveal;
        for i in [&self.vault_pw1, &self.vault_pw2, &self.vault_rec] {
            i.update(cx, |i, cx| i.set_masked(!reveal, cx));
        }
    }

    /// Eye button of the vault dialog: show or hide what is typed.
    pub fn toggle_vault_reveal(&mut self, cx: &mut Context<Self>) {
        self.set_vault_reveal(!self.vault_reveal, cx);
        cx.notify();
    }

    pub(super) fn vault_err(&mut self, e: VaultError, cx: &mut Context<Self>) {
        self.vault_error = Some(e.to_string());
        cx.notify();
    }

    pub fn vault_submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(kind) = self.vault_dialog else {
            return;
        };
        let pw1 = self.vault_pw1.read(cx).value().to_string();
        let pw2 = self.vault_pw2.read(cx).value().to_string();
        let rec = self.vault_rec.read(cx).value().to_string();
        let Some(path) = Self::vault_file() else {
            self.vault_error = Some("No config directory available on this system.".into());
            cx.notify();
            return;
        };
        match kind {
            VaultDlg::Setup => {
                if pw1 != pw2 {
                    self.vault_error = Some("The two passwords do not match.".into());
                    cx.notify();
                    return;
                }
                match Vault::create(&path, &pw1, KdfParams::DEFAULT) {
                    Ok((v, key)) => {
                        self.vault = Some(v);
                        self.finish_keyring_move();
                        self.vault_new_key = Some(key);
                        logs::alarm(LogLevel::Info, "Password vault created", "", "");
                        self.open_vault_dialog(VaultDlg::ShowRecoveryKey, window, cx);
                    }
                    Err(e) => self.vault_err(e, cx),
                }
            }
            VaultDlg::Unlock => match Vault::unlock(&path, &pw1) {
                Ok(v) => {
                    self.state.status = format!("Vault unlocked ({} saved password(s)).", v.len());
                    self.vault = Some(v);
                    self.finish_keyring_move();
                    self.close_vault_dialog(cx);
                }
                Err(e) => {
                    if matches!(e, VaultError::WrongKey) {
                        logs::alarm(LogLevel::Warn, "Wrong vault master password", "", "");
                    }
                    self.vault_err(e, cx)
                }
            },
            VaultDlg::UseRecovery => match Vault::unlock_with_recovery(&path, &rec) {
                Ok(v) => {
                    logs::alarm(
                        LogLevel::Warn,
                        "Vault unlocked with the recovery key",
                        "",
                        "choose a new master password",
                    );
                    self.vault = Some(v);
                    self.finish_keyring_move();
                    self.open_vault_dialog(VaultDlg::ChangeMaster, window, cx);
                }
                Err(e) => self.vault_err(e, cx),
            },
            VaultDlg::ChangeMaster => {
                if pw1 != pw2 {
                    self.vault_error = Some("The two passwords do not match.".into());
                    cx.notify();
                    return;
                }
                let res = self.vault.as_mut().map(|v| v.change_master(&pw1));
                match res {
                    Some(Ok(())) => {
                        self.state.status = "Master password changed.".into();
                        self.close_vault_dialog(cx);
                    }
                    Some(Err(e)) => self.vault_err(e, cx),
                    None => self.close_vault_dialog(cx),
                }
            }
            VaultDlg::ShowRecoveryKey => self.close_vault_dialog(cx),
        }
    }

    pub fn lock_vault(&mut self, cx: &mut Context<Self>) {
        self.vault = None;
        self.vault_revealed.clear();
        self.item_editor = None;
        self.state.status = "Vault locked.".into();
        cx.notify();
    }

    /// Remove every saved password. Only called after the confirmation alert.
    pub fn wipe_vault_passwords(&mut self, cx: &mut Context<Self>) {
        if let Some(v) = self.vault.as_mut() {
            match v.clear() {
                Ok(()) => self.state.status = "All saved passwords were deleted.".into(),
                Err(e) => self.state.status = e.to_string(),
            }
        }
        cx.notify();
    }

    pub fn forget_saved_password(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = self.selected_profile_cloned() {
            let _ = self.pw_remove(&p.name);
            self.state.status = format!("Saved password for \"{}\" removed.", p.name);
        }
        cx.notify();
    }

    /// Remove the saved password of one connection (Vault screen).
    pub fn forget_password_of(&mut self, name: &str, cx: &mut Context<Self>) {
        match self.pw_remove(name) {
            Ok(()) => self.state.status = format!("Saved password for \"{name}\" removed."),
            Err(e) => self.state.status = format!("Could not remove password: {e}"),
        }
        cx.notify();
    }

    pub(super) fn vault_status(&self) -> VaultStatus {
        VaultStatus {
            exists: Self::vault_exists(),
            unlocked: self.vault.is_some(),
            count: self.vault.as_ref().map(|v| v.len()).unwrap_or(0),
            autolock_min: self.prefs.vault_autolock_min,
            lock_on_screen_lock: self.prefs.vault_lock_on_screen_lock,
            store: self.pw_store(),
            keyring: self
                .keyring
                .as_ref()
                .map(|k| (k.is_loaded(), k.len(), k.error().is_some())),
        }
    }
}
