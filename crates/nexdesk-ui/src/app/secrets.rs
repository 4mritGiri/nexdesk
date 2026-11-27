//! Vault screen actions: free-standing secrets, reveal, copy with auto-clear, and 2FA codes.

use std::time::{Duration, Instant};

use gpui::ClipboardItem;
use nexdesk_core::{
    credentials::Secret,
    totp,
    vault::{self, Item},
};

use super::*;
use crate::screens::vault::VaultCard;

/// Categories of free-standing secrets. Passwords saved with a connection are "RDP / Windows".
pub const CATEGORIES: [&str; 6] = [
    "Email",
    "Social",
    "GitHub & Dev",
    "RDP / Windows",
    "SSH / Server",
    "API / Token",
];

/// A copied secret is removed from the clipboard after this long (if it is still there).
const CLIPBOARD_CLEAR_AFTER: Duration = Duration::from_secs(30);

/// The "Add Secret" / "Edit Secret" dialog.
pub struct ItemEditor {
    /// `None` while adding a new secret.
    pub id: Option<String>,
    pub title: Entity<TextInput>,
    pub username: Entity<TextInput>,
    pub url: Entity<TextInput>,
    pub secret: Entity<TextInput>,
    pub totp: Entity<TextInput>,
    pub notes: Entity<TextInput>,
    pub category: usize,
    pub open_dropdown: bool,
    pub reveal: bool,
    pub error: Option<String>,
}

/// What a "copy" button puts on the clipboard.
#[derive(Clone, Copy)]
pub enum CopyWhat {
    Password,
    Username,
    Code,
}

fn secret_input(
    cx: &mut Context<NexDeskApp>,
    placeholder: &'static str,
    value: &str,
) -> Entity<TextInput> {
    let input = cx.new(|cx| TextInput::new(cx, true, placeholder));
    input.update(cx, |i, cx| i.set_value(value, cx));
    input
}

impl NexDeskApp {
    pub fn open_item_editor(
        &mut self,
        id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(vault) = self.vault.as_ref() else {
            self.state.status = "Unlock the vault first.".into();
            cx.notify();
            return;
        };
        let item = id.as_deref().and_then(|i| vault.item(i));
        if id.is_some() && item.is_none() {
            self.state.status = "That secret no longer exists.".into();
            cx.notify();
            return;
        }
        let (t, u, l, n) = item.as_ref().map_or_else(
            || (String::new(), String::new(), String::new(), String::new()),
            |i| {
                (
                    i.title.clone(),
                    i.username.clone(),
                    i.url.clone(),
                    i.notes.clone(),
                )
            },
        );
        let title = make_input(cx, "e.g. Work email", &t);
        let username = make_input(cx, "User name or e-mail", &u);
        let url = make_input(cx, "Site, host or app", &l);
        let notes = make_input(cx, "Recovery codes, hints...", &n);
        let secret = secret_input(
            cx,
            "Password or token",
            item.as_ref().map_or("", |i| i.secret.expose()),
        );
        let totp = secret_input(
            cx,
            "Base32 key or otpauth:// link (optional)",
            item.as_ref()
                .and_then(|i| i.totp.as_ref())
                .map_or("", |t| t.expose()),
        );
        let category = item
            .as_ref()
            .and_then(|i| CATEGORIES.iter().position(|c| *c == i.category))
            .unwrap_or(0);
        let first = title.read(cx).focus_handle.clone();
        for input in [&title, &username, &url, &secret, &totp, &notes] {
            cx.subscribe(input, |this, _, _: &TextInputEvent, cx| {
                if this.item_editor.is_some() {
                    this.save_item_editor(cx);
                }
            })
            .detach();
        }
        self.item_editor = Some(ItemEditor {
            id,
            title,
            username,
            url,
            secret,
            totp,
            notes,
            category,
            open_dropdown: false,
            reveal: false,
            error: None,
        });
        window.focus(&first, cx);
        cx.notify();
    }

    pub(super) fn cancel_item_editor(&mut self, cx: &mut Context<Self>) {
        self.item_editor = None;
        cx.notify();
    }

    pub fn toggle_item_dropdown(&mut self, cx: &mut Context<Self>) {
        if let Some(ed) = self.item_editor.as_mut() {
            ed.open_dropdown = !ed.open_dropdown;
        }
        cx.notify();
    }

    pub fn set_item_category(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(ed) = self.item_editor.as_mut() {
            ed.category = index.min(CATEGORIES.len() - 1);
            ed.open_dropdown = false;
        }
        cx.notify();
    }

    /// Show or hide the password and 2FA key typed in the dialog.
    pub fn toggle_item_reveal(&mut self, cx: &mut Context<Self>) {
        if let Some(ed) = self.item_editor.as_mut() {
            ed.reveal = !ed.reveal;
            let masked = !ed.reveal;
            for i in [&ed.secret, &ed.totp] {
                i.update(cx, |i, cx| i.set_masked(masked, cx));
            }
        }
        cx.notify();
    }

    /// Fill the password field with a random password and show it.
    pub fn generate_item_password(&mut self, cx: &mut Context<Self>) {
        if let Some(ed) = self.item_editor.as_mut() {
            let pw = vault::generate_password(20);
            ed.secret.update(cx, |i, cx| i.set_value(&pw, cx));
            ed.reveal = true;
            ed.secret.update(cx, |i, cx| i.set_masked(false, cx));
            ed.totp.update(cx, |i, cx| i.set_masked(false, cx));
        }
        cx.notify();
    }

    pub fn save_item_editor(&mut self, cx: &mut Context<Self>) {
        let Some(ed) = self.item_editor.as_ref() else {
            return;
        };
        let title = ed.title.read(cx).value().trim().to_string();
        let secret = ed.secret.read(cx).value();
        let totp_text = ed.totp.read(cx).value().trim().to_string();
        let error = if title.is_empty() {
            Some("Give the secret a title.")
        } else if secret.is_empty() {
            Some("Enter the password or token to store.")
        } else if !totp_text.is_empty() && !totp::is_valid_key(&totp_text) {
            Some("The 2FA key is not valid base32 (letters A-Z and digits 2-7).")
        } else {
            None
        };
        if let Some(msg) = error {
            if let Some(ed) = self.item_editor.as_mut() {
                ed.error = Some(msg.to_string());
            }
            cx.notify();
            return;
        }
        let id = ed.id.clone();
        let category = CATEGORIES[ed.category.min(CATEGORIES.len() - 1)];
        let username = ed.username.read(cx).value().trim().to_string();
        let url = ed.url.read(cx).value().trim().to_string();
        let notes = ed.notes.read(cx).value().trim().to_string();

        let Some(v) = self.vault.as_mut() else {
            self.state.status = "The vault is locked.".into();
            self.item_editor = None;
            cx.notify();
            return;
        };
        let mut item = id
            .as_deref()
            .and_then(|i| v.item(i))
            .unwrap_or_else(|| Item::new(category));
        item.category = category.to_string();
        item.title = title.clone();
        item.username = username;
        item.url = url;
        item.notes = notes;
        item.secret = Secret::new(secret);
        item.totp = (!totp_text.is_empty()).then(|| Secret::new(totp_text));
        match v.put_item(item) {
            Ok(()) => {
                self.state.status = format!("Secret \"{title}\" saved.");
                self.item_editor = None;
            }
            Err(e) => {
                if let Some(ed) = self.item_editor.as_mut() {
                    ed.error = Some(format!("Could not save: {e}"));
                }
            }
        }
        cx.notify();
    }

    // ---- cards on the Vault screen

    /// Everything the Vault screen lists: free-standing secrets plus connection passwords.
    pub fn vault_cards(&self) -> Vec<VaultCard> {
        let Some(v) = self.vault.as_ref() else {
            return Vec::new();
        };
        let now = totp::now_secs();
        let mut cards: Vec<VaultCard> = v
            .items()
            .into_iter()
            .map(|i| {
                let key = format!("i:{}", i.id);
                VaultCard {
                    revealed: self
                        .vault_revealed
                        .contains(&key)
                        .then(|| i.secret.expose().to_string()),
                    code: i.totp.as_ref().and_then(|t| {
                        totp::code_at(t.expose(), now).map(|c| (c, totp::seconds_left(now)))
                    }),
                    editable: Some(i.id.clone()),
                    subtitle: [i.username.as_str(), i.url.as_str()]
                        .iter()
                        .filter(|s| !s.is_empty())
                        .copied()
                        .collect::<Vec<_>>()
                        .join(" · "),
                    title: i.title,
                    category: i.category,
                    updated_ms: Some(i.updated_ms),
                    key,
                }
            })
            .collect();
        for p in self.state.profiles.iter().filter(|p| v.has(&p.name)) {
            let key = format!("c:{}", p.name);
            cards.push(VaultCard {
                revealed: self
                    .vault_revealed
                    .contains(&key)
                    .then(|| v.get(&p.name).map(|s| s.expose().to_string()))
                    .flatten(),
                code: None,
                editable: None,
                subtitle: format!("{} · {}", p.user, p.host),
                title: p.name.clone(),
                category: "RDP / Windows".into(),
                updated_ms: None,
                key,
            });
        }
        cards
    }

    pub fn toggle_secret_reveal(&mut self, key: &str, cx: &mut Context<Self>) {
        if !self.vault_revealed.remove(key) {
            self.vault_revealed.insert(key.to_string());
        }
        cx.notify();
    }

    fn put_clipboard(&mut self, value: String, label: &str, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(value.clone()));
        self.clipboard_clear = Some((Instant::now() + CLIPBOARD_CLEAR_AFTER, value));
        self.state.status = format!(
            "{label} copied. The clipboard is cleared in {} s.",
            CLIPBOARD_CLEAR_AFTER.as_secs()
        );
        cx.notify();
    }

    pub fn copy_vault_value(&mut self, key: &str, what: CopyWhat, cx: &mut Context<Self>) {
        let Some(v) = self.vault.as_ref() else {
            return;
        };
        let found: Option<(String, &str)> = if let Some(id) = key.strip_prefix("i:") {
            v.item(id).and_then(|i| match what {
                CopyWhat::Password => Some((i.secret.expose().to_string(), "Password")),
                CopyWhat::Username => {
                    (!i.username.is_empty()).then(|| (i.username.clone(), "User name"))
                }
                CopyWhat::Code => i
                    .totp
                    .as_ref()
                    .and_then(|t| totp::code_at(t.expose(), totp::now_secs()))
                    .map(|c| (c, "2FA code")),
            })
        } else if let Some(name) = key.strip_prefix("c:") {
            match what {
                CopyWhat::Password => v.get(name).map(|s| (s.expose().to_string(), "Password")),
                CopyWhat::Username => self
                    .state
                    .profiles
                    .iter()
                    .find(|p| p.name == name)
                    .map(|p| (p.user.clone(), "User name")),
                CopyWhat::Code => None,
            }
        } else {
            None
        };
        match found {
            Some((value, label)) => self.put_clipboard(value, label, cx),
            None => {
                self.state.status = "Nothing to copy.".into();
                cx.notify();
            }
        }
    }

    /// Called once a second: clears a copied secret from the clipboard when its time is up.
    pub(super) fn clear_expired_clipboard(&mut self, cx: &mut Context<Self>) {
        let due = self
            .clipboard_clear
            .as_ref()
            .is_some_and(|(at, _)| Instant::now() >= *at);
        if !due {
            return;
        }
        if let Some((_, value)) = self.clipboard_clear.take() {
            let still_there = cx
                .read_from_clipboard()
                .and_then(|i| i.text())
                .is_some_and(|t| t == value);
            if still_there {
                cx.write_to_clipboard(ClipboardItem::new_string(String::new()));
                self.state.status = "Clipboard cleared.".into();
                cx.notify();
            }
        }
    }

    /// Remove a vault entry. Only called after the confirmation alert.
    pub fn remove_vault_entry(&mut self, key: &str, cx: &mut Context<Self>) {
        self.vault_revealed.remove(key);
        if let Some(name) = key.strip_prefix("c:") {
            self.forget_password_of(name, cx);
        } else if let Some(id) = key.strip_prefix("i:") {
            if let Some(v) = self.vault.as_mut() {
                self.state.status = match v.remove_item(id) {
                    Ok(()) => "Secret removed.".into(),
                    Err(e) => format!("Could not remove the secret: {e}"),
                };
            }
            cx.notify();
        }
    }
}
