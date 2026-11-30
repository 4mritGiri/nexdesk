//! Quick connect (header ⚡ or Ctrl+L): type `user@host[:port]` and connect without saving a
//! connection. A matching saved connection is used instead when there is one.

use nexdesk_core::quick::{self, Quick};

use super::*;

impl NexDeskApp {
    pub fn toggle_quick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.quick_open = !self.quick_open;
        self.menu_open = false;
        self.sort_menu_open = false;
        self.quick_error = None;
        if self.quick_open {
            let fh = self.quick_input.read(cx).focus_handle.clone();
            window.focus(&fh, cx);
        } else {
            window.focus(&self.root_focus, cx);
        }
        cx.notify();
    }

    /// Saved connection for `q`: same host (port ignored when the saved one has none) and,
    /// when a user was typed, the same user.
    fn saved_for(&self, q: &Quick) -> Option<usize> {
        let host = q.host.to_lowercase();
        let bare = q.bare_host().to_lowercase();
        self.state.profiles.iter().position(|p| {
            let ph = p.host.trim().to_lowercase();
            (ph == host || ph == bare)
                && (q.user.is_empty() || p.user.trim().eq_ignore_ascii_case(q.user.trim()))
        })
    }

    /// Connect to what is typed in the quick-connect box.
    pub fn quick_connect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.quick_input.read(cx).value().to_string();
        self.quick_connect_to(&typed, window, cx);
    }

    pub fn quick_connect_to(&mut self, typed: &str, window: &mut Window, cx: &mut Context<Self>) {
        let q = match quick::parse(typed) {
            Ok(q) => q,
            Err(e) => {
                self.quick_error = Some(e);
                cx.notify();
                return;
            }
        };
        if let Some(i) = self.saved_for(&q) {
            self.remember_quick(&q);
            self.quick_open = false;
            self.quick_input.update(cx, |i, cx| i.set_value("", cx));
            self.selected_profile = Some(i);
            self.state.selected = Some(i);
            self.state.status = format!(
                "Using the saved connection \"{}\".",
                self.state.profiles[i].name
            );
            self.open_password_dialog(window, cx);
            return;
        }
        if q.user.is_empty() {
            self.quick_error = Some(format!(
                "Add the user name, for example administrator@{}",
                q.host
            ));
            cx.notify();
            return;
        }
        let (domain, user) = match q.user.split_once('\\') {
            Some((d, u)) => (d.to_string(), u.to_string()),
            None => (String::new(), q.user.clone()),
        };
        let profile = Profile {
            name: q.text(),
            host: q.host.clone(),
            user,
            domain,
            speed: self.prefs.default_speed,
            fullscreen: self.prefs.start_fullscreen,
            ..Profile::default()
        };
        self.remember_quick(&q);
        self.quick_open = false;
        self.quick_input.update(cx, |i, cx| i.set_value("", cx));
        self.quick_profile = Some(profile);
        self.password_input.update(cx, |i, cx| i.reset(cx));
        self.password_error = None;
        self.password_dialog = true;
        let fh = self.password_input.read(cx).focus_handle.clone();
        window.focus(&fh, cx);
        cx.notify();
    }

    fn remember_quick(&mut self, q: &Quick) {
        let mut recent = self.prefs.quick_recent.clone();
        quick::remember(&mut recent, &q.text());
        self.prefs.quick_recent = recent;
        if let Err(e) = self.prefs.save() {
            self.state.status = format!("Could not save preferences: {e}");
        }
    }

    /// Drop a recent quick-connect entry.
    pub fn forget_quick(&mut self, entry: &str, cx: &mut Context<Self>) {
        self.prefs.quick_recent.retain(|r| r != entry);
        let _ = self.prefs.save();
        cx.notify();
    }

    /// "Save as connection": the editor with the typed address and user filled in.
    pub fn quick_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.quick_input.read(cx).value().to_string();
        let q = match quick::parse(&typed) {
            Ok(q) => q,
            Err(e) => {
                self.quick_error = Some(e);
                cx.notify();
                return;
            }
        };
        self.quick_open = false;
        self.open_editor_new(window, cx);
        if let Some(ed) = self.editor.as_mut() {
            ed.host.update(cx, |i, cx| i.set_value(&q.host, cx));
            if !q.user.is_empty() {
                ed.user.update(cx, |i, cx| i.set_value(&q.user, cx));
            }
        }
        cx.notify();
    }
}
