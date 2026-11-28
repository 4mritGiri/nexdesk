//! Confirmation alert for every destructive action: what to ask, and what to do on "yes".
//!
//! Buttons call one of the `ask_*` methods, which fill [`NexDeskApp::confirm_dialog`];
//! the alert (`dialogs::confirm_dialog`) then calls [`NexDeskApp::accept_confirm`].

use gpui::{Context, SharedString, Window};
use nexdesk_core::logs::{self, Kind as LogKind};

use super::NexDeskApp;

/// What happens when the alert is accepted.
pub enum ConfirmAction {
    DeleteProfiles(Vec<String>),
    ForgetPasswords(Vec<String>),
    RemoveClient(String),
    DeleteBook(String),
    /// Vault entry key: `c:<connection>` or `i:<secret id>`.
    RemoveVaultEntry(String),
    WipeVaultPasswords,
    ClearLog(LogKind),
    /// Log entries by their selection key.
    DeleteLogEntries(LogKind, std::collections::HashSet<SharedString>),
    DisconnectSession(u64),
}

/// Content of the alert.
pub struct ConfirmDialog {
    pub title: SharedString,
    pub message: SharedString,
    /// Names listed in the alert so the user sees exactly what is affected.
    pub items: Vec<String>,
    /// Icon shown before each listed name.
    pub item_icon: &'static str,
    pub confirm_label: SharedString,
    pub confirm_icon: &'static str,
    pub action: ConfirmAction,
}

impl ConfirmDialog {
    fn new(
        title: impl Into<SharedString>,
        message: impl Into<SharedString>,
        confirm_label: impl Into<SharedString>,
        action: ConfirmAction,
    ) -> Self {
        Self {
            title: title.into(),
            message: message.into(),
            items: Vec::new(),
            item_icon: "monitor",
            confirm_label: confirm_label.into(),
            confirm_icon: "trash",
            action,
        }
    }

    fn items(mut self, icon: &'static str, items: Vec<String>) -> Self {
        self.item_icon = icon;
        self.items = items;
        self
    }

    fn confirm_icon(mut self, icon: &'static str) -> Self {
        self.confirm_icon = icon;
        self
    }
}

/// "connection" / "3 connections".
fn plural(n: usize, one: &str) -> String {
    if n == 1 {
        one.to_string()
    } else {
        format!("{n} {one}s")
    }
}

impl NexDeskApp {
    fn ask(&mut self, d: ConfirmDialog, cx: &mut Context<Self>) {
        self.card_menu = None;
        self.menu_open = false;
        self.user_menu_open = false;
        self.confirm_dialog = Some(d);
        cx.notify();
    }

    /// Saved connections (single or bulk).
    pub fn ask_delete_profiles(&mut self, names: Vec<String>, cx: &mut Context<Self>) {
        if names.is_empty() {
            return;
        }
        let n = names.len();
        let label = if n == 1 {
            "Delete".to_string()
        } else {
            format!("Delete {n}")
        };
        self.ask(
            ConfirmDialog::new(
                format!("Delete {}?", plural(n, "connection")),
                "The connection settings, their address-book entries and any saved passwords \
                 are removed. This cannot be undone.",
                label,
                ConfirmAction::DeleteProfiles(names.clone()),
            )
            .items("monitor", names),
            cx,
        );
    }

    /// Saved passwords of connections (single or bulk).
    pub fn ask_forget_passwords(&mut self, names: Vec<String>, cx: &mut Context<Self>) {
        if names.is_empty() {
            return;
        }
        let n = names.len();
        self.ask(
            ConfirmDialog::new(
                format!("Forget {}?", plural(n, "saved password")),
                "The passwords are removed from the vault. You will be asked for them the next \
                 time you connect. The connections themselves stay.",
                if n == 1 {
                    "Forget".to_string()
                } else {
                    format!("Forget {n}")
                },
                ConfirmAction::ForgetPasswords(names.clone()),
            )
            .items("key", names)
            .confirm_icon("key"),
            cx,
        );
    }

    pub fn ask_remove_client(&mut self, name: &str, cx: &mut Context<Self>) {
        self.ask(
            ConfirmDialog::new(
                "Remove client?",
                "The client profile and its endpoint list are removed. Saved connections are \
                 not affected.",
                "Remove",
                ConfirmAction::RemoveClient(name.to_string()),
            )
            .items("briefcase", vec![name.to_string()]),
            cx,
        );
    }

    pub fn ask_delete_book(&mut self, name: &str, cx: &mut Context<Self>) {
        if name.is_empty() {
            return;
        }
        self.ask(
            ConfirmDialog::new(
                "Delete address book?",
                "Only the book is removed. The connections in it stay in your saved \
                 connections.",
                "Delete book",
                ConfirmAction::DeleteBook(name.to_string()),
            )
            .items("book", vec![name.to_string()]),
            cx,
        );
    }

    /// `key` is `c:<connection>` or `i:<secret id>`; `title` is what the card shows.
    pub fn ask_remove_vault_entry(&mut self, key: &str, title: &str, cx: &mut Context<Self>) {
        let message = if key.starts_with("c:") {
            "The saved password is removed from the vault. The connection stays; you will be \
             asked for the password next time."
        } else {
            "The secret is permanently removed from the vault. This cannot be undone."
        };
        self.ask(
            ConfirmDialog::new(
                "Remove from vault?",
                message,
                "Remove",
                ConfirmAction::RemoveVaultEntry(key.to_string()),
            )
            .items("lock", vec![title.to_string()]),
            cx,
        );
    }

    pub fn ask_wipe_vault_passwords(&mut self, cx: &mut Context<Self>) {
        let n = self.vault.as_ref().map_or(0, |v| v.len());
        self.ask(
            ConfirmDialog::new(
                "Delete all saved passwords?",
                format!(
                    "{} will be removed from the vault. The vault itself and your other \
                     secrets stay. This cannot be undone.",
                    plural(n, "saved password")
                ),
                "Delete all",
                ConfirmAction::WipeVaultPasswords,
            ),
            cx,
        );
    }

    pub fn ask_clear_log(&mut self, kind: LogKind, cx: &mut Context<Self>) {
        let (title, message, label, icon) = match kind {
            LogKind::Alarm => (
                "Acknowledge all alarms?",
                "Every alarm is marked as seen and removed from this list.",
                "Acknowledge all",
                "check",
            ),
            _ => (
                "Clear this log?",
                "All entries of this log are deleted from disk. This cannot be undone.",
                "Clear log",
                "trash",
            ),
        };
        self.ask(
            ConfirmDialog::new(title, message, label, ConfirmAction::ClearLog(kind))
                .confirm_icon(icon),
            cx,
        );
    }

    /// Selected rows of a log table.
    pub fn ask_delete_log_entries(
        &mut self,
        kind: LogKind,
        keys: Vec<SharedString>,
        cx: &mut Context<Self>,
    ) {
        if keys.is_empty() {
            return;
        }
        let n = keys.len();
        self.ask(
            ConfirmDialog::new(
                format!(
                    "Delete {}?",
                    plural(n, "log entry").replace("entrys", "entries")
                ),
                "The selected entries are removed from the log on disk. This cannot be undone.",
                "Delete",
                ConfirmAction::DeleteLogEntries(kind, keys.into_iter().collect()),
            ),
            cx,
        );
    }

    pub fn ask_disconnect_session(&mut self, id: u64, name: String, cx: &mut Context<Self>) {
        self.ask(
            ConfirmDialog::new(
                "Disconnect session?",
                "The remote desktop window closes. Programs on the remote computer keep running.",
                "Disconnect",
                ConfirmAction::DisconnectSession(id),
            )
            .items("monitor", vec![name])
            .confirm_icon("plug-off"),
            cx,
        );
    }

    /// Run the confirmed action and close the alert.
    pub fn accept_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.confirm_dialog.take() else {
            return;
        };
        match d.action {
            ConfirmAction::DeleteProfiles(names) => {
                self.tables.clear("connections");
                self.delete_profiles(&names, cx);
            }
            ConfirmAction::ForgetPasswords(names) => {
                for n in &names {
                    self.forget_password_of(n, cx);
                }
                if names.len() > 1 {
                    self.state.status = format!("Removed {} saved passwords.", names.len());
                }
            }
            ConfirmAction::RemoveClient(name) => {
                self.clients.remove(&name);
                self.state.status = format!("Client \"{name}\" removed.");
            }
            ConfirmAction::DeleteBook(name) => {
                self.books.delete(&name);
                self.book_sel = None;
                self.state.status = format!("Address book \"{name}\" deleted.");
            }
            ConfirmAction::RemoveVaultEntry(key) => self.remove_vault_entry(&key, cx),
            ConfirmAction::WipeVaultPasswords => self.wipe_vault_passwords(cx),
            ConfirmAction::ClearLog(kind) => {
                logs::clear(kind);
                self.state.status = match kind {
                    LogKind::Alarm => "All alarms acknowledged.".into(),
                    _ => "Log cleared.".into(),
                };
                self.reload_logs();
            }
            ConfirmAction::DeleteLogEntries(kind, keys) => self.delete_log_entries(kind, &keys),
            ConfirmAction::DisconnectSession(id) => self.disconnect_session(id, cx),
        }
        window.focus(&self.root_focus, cx);
        cx.notify();
    }

    pub fn cancel_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.confirm_dialog = None;
        window.focus(&self.root_focus, cx);
        cx.notify();
    }
}
