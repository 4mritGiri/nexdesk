//! Connection passwords: one front for the two places they can live (Settings → Saved
//! passwords): NexDesk's encrypted vault or the desktop keyring. Also the first-start choice.

use nexdesk_core::settings::PasswordStore;

use super::*;

impl NexDeskApp {
    /// Where connection passwords go right now. An existing vault counts as a choice.
    pub(crate) fn pw_store(&self) -> PasswordStore {
        match self.prefs.password_store {
            PasswordStore::Ask if Self::vault_exists() => PasswordStore::Vault,
            s => s,
        }
    }

    /// Passwords can be saved and read right now (vault unlocked, or keyring in use).
    pub(crate) fn pw_ready(&self) -> bool {
        match self.pw_store() {
            PasswordStore::Keyring => self.keyring.as_ref().is_some_and(|k| k.usable()),
            PasswordStore::Vault | PasswordStore::Ask => self.vault.is_some(),
            PasswordStore::Off => false,
        }
    }

    pub(crate) fn pw_get(&self, name: &str) -> Option<Secret> {
        match self.pw_store() {
            PasswordStore::Keyring => self.keyring.as_ref()?.get(name),
            PasswordStore::Off => None,
            _ => self.vault.as_ref()?.get(name),
        }
    }

    pub(crate) fn pw_has(&self, name: &str) -> bool {
        match self.pw_store() {
            PasswordStore::Keyring => self.keyring.as_ref().is_some_and(|k| k.has(name)),
            PasswordStore::Off => false,
            _ => self.vault.as_ref().is_some_and(|v| v.has(name)),
        }
    }

    pub(crate) fn pw_set(&mut self, name: &str, pw: Secret) -> Result<(), String> {
        match self.pw_store() {
            PasswordStore::Keyring => match self.keyring.as_ref() {
                Some(k) => {
                    k.set(name, pw);
                    Ok(())
                }
                None => Err("the keyring is not available".into()),
            },
            PasswordStore::Off => Err("saving passwords is turned off".into()),
            _ => match self.vault.as_mut() {
                Some(v) => v.set(name, pw).map_err(|e| e.to_string()),
                None => Err("the vault is locked".into()),
            },
        }
    }

    pub(crate) fn pw_remove(&mut self, name: &str) -> Result<(), String> {
        match self.pw_store() {
            PasswordStore::Keyring => {
                if let Some(k) = self.keyring.as_ref() {
                    k.remove(name);
                }
                Ok(())
            }
            PasswordStore::Off => Ok(()),
            _ => match self.vault.as_mut() {
                Some(v) if v.has(name) => v.remove(name).map_err(|e| e.to_string()),
                _ => Ok(()),
            },
        }
    }

    pub(crate) fn pw_rename(&mut self, old: &str, new: &str) {
        match self.pw_store() {
            PasswordStore::Keyring => {
                if let Some(k) = self.keyring.as_ref() {
                    k.rename(old, new);
                }
            }
            PasswordStore::Off => {}
            _ => {
                if let Some(v) = self.vault.as_mut() {
                    let _ = v.rename(old, new);
                }
            }
        }
    }

    /// Password prompt: (label of the "save" checkbox, hint when saving is not possible).
    pub(crate) fn pw_dialog_texts(&self) -> (&'static str, &'static str) {
        match self.pw_store() {
            PasswordStore::Keyring => (
                "Save this password in the desktop keyring",
                "The desktop keyring is not available. See Settings → Saved passwords.",
            ),
            PasswordStore::Off => (
                "",
                "NexDesk does not save passwords (Settings → Saved passwords).",
            ),
            _ if Self::vault_exists() => (
                "Save this password in the vault (encrypted)",
                "The password vault is locked. Unlock it in Preferences to save passwords.",
            ),
            _ => (
                "Save this password in the vault (encrypted)",
                "Tip: set up the password vault in Preferences to save passwords securely.",
            ),
        }
    }

    /// Connection editor: what the "save password" switch does.
    pub(crate) fn pw_editor_hint(&self) -> &'static str {
        match (self.pw_store(), self.pw_ready()) {
            (PasswordStore::Keyring, true) => {
                "Keep this connection's password in the desktop keyring, so you are not asked \
                 for it every time. Turn off to remove a password already saved for it."
            }
            (PasswordStore::Keyring, false) => {
                "The desktop keyring is not available. See Settings → Saved passwords."
            }
            (PasswordStore::Off, _) => {
                "NexDesk does not save passwords. Change this in Settings → Saved passwords."
            }
            (_, true) => {
                "Offer to keep this connection's password in the encrypted vault, so you are not \
                 asked for it every time. Turn off to remove a password already saved for it."
            }
            (_, false) => {
                "The vault is locked. Unlock it from the Vault page to store passwords for \
                 connections."
            }
        }
    }

    /// After the vault is unlocked: move passwords still waiting in the keyring (the store was
    /// switched to the vault while it was locked).
    pub(crate) fn finish_keyring_move(&mut self) {
        if self.pw_store() == PasswordStore::Keyring {
            return;
        }
        let (Some(k), Some(v)) = (self.keyring.as_ref(), self.vault.as_mut()) else {
            return;
        };
        if !k.usable() {
            return;
        }
        let mut moved = 0;
        for p in &self.state.profiles {
            if let Some(s) = k.get(&p.name) {
                if v.set(&p.name, s).is_ok() {
                    k.remove(&p.name);
                    moved += 1;
                }
            }
        }
        self.keyring = None;
        if moved > 0 {
            self.state.status =
                format!("Moved {moved} saved password(s) from the keyring into the vault.");
        }
    }

    /// Switch where connection passwords are saved. Passwords that can be read now (unlocked
    /// vault, loaded keyring) move along, so nothing is left behind in the old place.
    pub fn set_password_store(
        &mut self,
        to: PasswordStore,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let from = self.pw_store();
        self.store_wizard = false;
        if from == to {
            if to == PasswordStore::Vault && !Self::vault_exists() {
                self.open_vault_dialog(VaultDlg::Setup, window, cx);
            }
            self.update_settings(cx, |s| s.password_store = to);
            cx.notify();
            return;
        }
        let names: Vec<String> = self.state.profiles.iter().map(|p| p.name.clone()).collect();
        let moving: Vec<(String, Secret)> = names
            .iter()
            .filter_map(|n| self.pw_get(n).map(|s| (n.clone(), s)))
            .collect();
        if to == PasswordStore::Keyring && self.keyring.is_none() {
            self.keyring = Some(crate::keyring::Keyring::open());
        }
        self.update_settings(cx, |s| s.password_store = to);
        let mut moved = 0usize;
        let mut kept = moving.len();
        if to != PasswordStore::Off {
            for (n, s) in &moving {
                if self.pw_set(n, s.clone()).is_ok() {
                    moved += 1;
                }
            }
            kept -= moved;
        }
        // remove the copies from the old place
        match from {
            PasswordStore::Keyring => {
                if let Some(k) = self.keyring.as_ref() {
                    if kept == 0 {
                        for (n, _) in &moving {
                            k.remove(n);
                        }
                    }
                }
                if to != PasswordStore::Keyring {
                    // keep the connection only while something still has to move
                    if kept == 0 {
                        self.keyring = None;
                    }
                }
            }
            PasswordStore::Vault | PasswordStore::Ask if kept == 0 => {
                if let Some(v) = self.vault.as_mut() {
                    for (n, _) in &moving {
                        let _ = v.remove(n);
                    }
                }
            }
            _ => {}
        }
        self.state.status = match to {
            PasswordStore::Keyring => format!(
                "Connection passwords are now saved in the desktop keyring{}.",
                if moved > 0 {
                    format!(" ({moved} moved)")
                } else {
                    String::new()
                }
            ),
            PasswordStore::Vault => {
                if !Self::vault_exists() {
                    self.open_vault_dialog(VaultDlg::Setup, window, cx);
                    "Create the vault to save connection passwords.".to_string()
                } else if kept > 0 {
                    format!("Unlock the vault to move the {kept} saved password(s) into it.")
                } else {
                    format!(
                        "Connection passwords are now saved in the vault{}.",
                        if moved > 0 {
                            format!(" ({moved} moved)")
                        } else {
                            String::new()
                        }
                    )
                }
            }
            PasswordStore::Off => {
                "NexDesk no longer saves connection passwords. Saved ones were left in place."
                    .to_string()
            }
            PasswordStore::Ask => String::new(),
        };
        cx.notify();
    }
}
