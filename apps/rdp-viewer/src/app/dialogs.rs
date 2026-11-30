//! Modal dialogs (certificate prompts, errors, "close all", multi-choice questions) and toasts.

use std::{
    sync::mpsc::Sender,
    time::{Duration, Instant},
};

use winit::{
    event_loop::ActiveEventLoop,
    keyboard::{KeyCode, PhysicalKey},
};

use crate::{
    tls::CertInfo,
    ui::{self, Modal, ModalHit, Toast},
};

use super::App;

/// How long a toast stays up.
const TOAST: Duration = Duration::from_secs(4);

/// Characters per line of an error message.
const ERROR_WRAP: usize = 70;

/// Characters per line of a certificate fingerprint.
const FINGERPRINT_WRAP: usize = 48;

impl App {
    pub(super) fn show_toast(&mut self, text: impl Into<String>) {
        self.toast = Some(Toast {
            text: text.into(),
            until: Instant::now() + TOAST,
        });
        self.redraw();
    }

    /// Show an error box for the visible session; closing it closes the session's tab.
    /// Without a window there is nothing to show it in, so the app exits.
    pub(super) fn show_error(&mut self, el: &ActiveEventLoop, heading: &str, msg: &str) {
        if self.window.is_none() {
            el.exit();
            return;
        }
        self.session.failed = true;
        self.sync_tabs();
        self.session.modal = Some(error_modal(heading, msg));
        self.redraw();
    }

    /// Ask whether to trust an unknown or changed server certificate.
    pub(super) fn show_cert_prompt(&mut self, info: &CertInfo, reply: Sender<bool>) {
        self.session.modal = Some(cert_modal(info, reply));
        if let Some(w) = &self.window {
            w.focus_window();
        }
        self.redraw();
    }

    /// Close the open dialog, answering "no" to whoever waits for it.
    pub(super) fn decline_modal(&mut self) {
        if let Some(reply) = self.session.modal.take().and_then(|m| m.reply) {
            let _ = reply.send(false);
        }
    }

    /// The user accepted or rejected the open dialog.
    pub(super) fn resolve_modal(&mut self, accept: bool, el: &ActiveEventLoop) {
        let Some(modal) = self.session.modal.take() else {
            return;
        };
        let was_error = modal.reply.is_none();
        if let Some(reply) = modal.reply {
            let _ = reply.send(accept);
        }
        if let Some(rx) = self.close_all_rx.take() {
            if rx.try_recv().unwrap_or(false) {
                self.close_all(el);
                return;
            }
        } else if was_error {
            // a plain error box: closing it ends that session's tab
            let id = self.session.id;
            self.close_tab(el, id);
            return;
        }
        self.redraw();
    }

    /// The user picked choice `i` of a multi-choice dialog.
    pub(super) fn resolve_choice(&mut self, i: usize) {
        let Some(modal) = self.session.modal.take() else {
            return;
        };
        if let Some(pick) = modal.pick {
            pick(i);
        }
        self.redraw();
    }

    /// Enter and Escape in a dialog (other keys are ignored while one is open).
    pub(super) fn on_modal_key(&mut self, el: &ActiveEventLoop, key: PhysicalKey) {
        let Some(modal) = &self.session.modal else {
            return;
        };
        let enter = matches!(
            key,
            PhysicalKey::Code(KeyCode::Enter | KeyCode::NumpadEnter)
        );
        let escape = key == PhysicalKey::Code(KeyCode::Escape);
        if !modal.choices.is_empty() {
            let (primary, escape_choice) = (modal.primary, modal.escape);
            if enter {
                self.resolve_choice(primary);
            } else if escape {
                self.resolve_choice(escape_choice);
            }
        } else if enter {
            // Enter only accepts when the dialog has an accept button and the user is not
            // looking at a "changed certificate" warning (those need a click).
            let accept = modal.accept.is_some() && modal.accent != ui::DANGER;
            self.resolve_modal(accept, el);
        } else if escape {
            self.resolve_modal(false, el);
        }
    }

    /// A left click released over the open dialog.
    pub(super) fn on_modal_click(&mut self, el: &ActiveEventLoop) {
        match self.modal_hit() {
            ModalHit::Accept => self.resolve_modal(true, el),
            ModalHit::Reject => self.resolve_modal(false, el),
            ModalHit::Choice(i) => self.resolve_choice(i),
            ModalHit::None => {}
        }
    }
}

/// "Close all sessions?" for a window with `open` sessions.
pub(super) fn close_all_modal(open: usize, reply: Sender<bool>) -> Modal {
    Modal {
        heading: "Close all sessions?".into(),
        lines: vec![
            (
                format!("{open} remote sessions are open in this window."),
                ui::FG,
            ),
            (
                "Closing the window disconnects all of them.".into(),
                ui::DIM,
            ),
        ],
        accent: ui::WARN,
        accept: Some("Close all".into()),
        reject: "Keep open".into(),
        reply: Some(reply),
        ..Default::default()
    }
}

fn error_modal(heading: &str, msg: &str) -> Modal {
    Modal {
        heading: heading.to_owned(),
        lines: ui::wrap_words(msg, ERROR_WRAP)
            .into_iter()
            .map(|l| (l, ui::FG))
            .collect(),
        accent: ui::DANGER,
        accept: None,
        reject: "Close".into(),
        reply: None,
        ..Default::default()
    }
}

fn cert_modal(info: &CertInfo, reply: Sender<bool>) -> Modal {
    let changed = info.pinned.is_some();
    let mut lines: Vec<(String, u32)> = Vec::new();
    if changed {
        lines.push((
            "This computer's certificate is different from the one you trusted before.".into(),
            ui::DANGER,
        ));
        lines.push((
            "Someone may be intercepting the connection. Continue only if the server was reinstalled."
                .into(),
            ui::DANGER,
        ));
    } else {
        lines.push((
            "NexDesk cannot verify who this computer is.".into(),
            ui::WARN,
        ));
        lines.push((
            "Connect only if you recognise the fingerprint below.".into(),
            ui::DIM,
        ));
    }
    lines.push((String::new(), ui::FG));
    lines.push((format!("Computer:  {}", info.host), ui::FG));
    lines.push((format!("Subject:  {}", info.subject), ui::FG));
    lines.push((String::new(), ui::FG));
    lines.push(("Fingerprint (SHA-256):".into(), ui::DIM));
    for l in ui::wrap(&info.fingerprint, FINGERPRINT_WRAP) {
        lines.push((format!("  {l}"), ui::ACCENT));
    }
    if let Some(old) = &info.pinned {
        lines.push((String::new(), ui::FG));
        lines.push(("Previously trusted:".into(), ui::DIM));
        for l in ui::wrap(old, FINGERPRINT_WRAP) {
            lines.push((format!("  {l}"), ui::DIM));
        }
    }
    let (heading, accept, accent) = if changed {
        ("Certificate changed", "Trust new certificate", ui::DANGER)
    } else {
        ("Trust this computer?", "Trust and connect", ui::WARN)
    };
    Modal {
        heading: heading.into(),
        lines,
        accent,
        accept: Some(accept.into()),
        reject: "Cancel".into(),
        reply: Some(reply),
        ..Default::default()
    }
}
