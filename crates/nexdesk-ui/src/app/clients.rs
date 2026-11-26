//! Custom Clients: the add dialog and list actions.

use super::*;
use nexdesk_core::clients::{Client, Tier};

/// State of the "Add client" dialog.
pub struct ClientForm {
    pub(super) name: Entity<TextInput>,
    pub(super) contact: Entity<TextInput>,
    pub(super) region: Entity<TextInput>,
    pub(super) host: Entity<TextInput>,
    pub(super) endpoints: Entity<TextInput>,
    pub(super) tier: Tier,
    pub(super) tier_open: bool,
    pub(super) error: Option<String>,
}

impl NexDeskApp {
    pub fn open_client_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = make_input(cx, "Himalayan FinTech Ltd.", "");
        let form = ClientForm {
            contact: make_input(cx, "Primary contact", ""),
            region: make_input(cx, "Kathmandu, NP", ""),
            host: make_input(cx, "10.1.40.21", ""),
            endpoints: make_input(cx, "3", "3"),
            name: name.clone(),
            tier: Tier::Enterprise,
            tier_open: false,
            error: None,
        };
        for inp in [
            &form.name,
            &form.contact,
            &form.region,
            &form.host,
            &form.endpoints,
        ] {
            cx.subscribe(inp, |this, _, _: &TextInputEvent, cx| {
                this.save_client(cx);
            })
            .detach();
        }
        self.client_form = Some(form);
        let focus = name.read(cx).focus_handle.clone();
        window.focus(&focus, cx);
        cx.notify();
    }

    pub fn close_client_dialog(&mut self, cx: &mut Context<Self>) {
        self.client_form = None;
        cx.notify();
    }

    pub fn set_client_tier(&mut self, tier: Tier, cx: &mut Context<Self>) {
        if let Some(f) = self.client_form.as_mut() {
            f.tier = tier;
            f.tier_open = false;
            cx.notify();
        }
    }

    pub fn toggle_client_tier_menu(&mut self, cx: &mut Context<Self>) {
        if let Some(f) = self.client_form.as_mut() {
            f.tier_open = !f.tier_open;
            cx.notify();
        }
    }

    pub fn set_client_filter(&mut self, index: usize, cx: &mut Context<Self>) {
        self.client_filter = index;
        cx.notify();
    }

    pub fn save_client(&mut self, cx: &mut Context<Self>) {
        let Some(f) = self.client_form.as_ref() else {
            return;
        };
        let client = Client {
            name: f.name.read(cx).value(),
            tier: f.tier,
            contact: f.contact.read(cx).value(),
            region: f.region.read(cx).value(),
            host: f.host.read(cx).value(),
            endpoints: f.endpoints.read(cx).value().trim().parse().unwrap_or(0),
        };
        match self.clients.add(client) {
            Ok(()) => {
                self.state.status = "Client added.".into();
                self.client_form = None;
            }
            Err(e) => {
                if let Some(f) = self.client_form.as_mut() {
                    f.error = Some(e.to_string());
                }
            }
        }
        cx.notify();
    }

    /// First click asks for confirmation, the second removes the client.
    pub fn remove_client(&mut self, name: &str, cx: &mut Context<Self>) {
        if self.pending_client_delete.as_deref() == Some(name) {
            self.clients.remove(name);
            self.pending_client_delete = None;
            self.state.status = format!("Client \"{name}\" removed.");
        } else {
            self.pending_client_delete = Some(name.to_string());
        }
        cx.notify();
    }
}
