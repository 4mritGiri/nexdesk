//! Remote Control: NexDesk peer protocol, agent and viewer processes.

use super::*;

impl NexDeskApp {
    /// Collect results of background work; returns true while something is still pending.
    pub(super) fn poll_remote(&mut self, cx: &mut Context<Self>) -> bool {
        use nexdesk_peer::control::AgentEvent;
        let mut changed = false;
        if let Some((addr, rx)) = self.remote_probe.as_ref() {
            match rx.try_recv() {
                Ok(Ok(fp)) => {
                    let addr = addr.clone();
                    let known = nexdesk_peer::store::default_dir()
                        .map(|d| {
                            nexdesk_core::knownhosts::KnownHosts::load(&d.join("known_agents"))
                        })
                        .unwrap_or_else(nexdesk_core::knownhosts::KnownHosts::in_memory);
                    let key = if self.pending_relay.is_some() {
                        nexdesk_core::knownhosts::host_key(
                            &format!("id-{addr}"),
                            nexdesk_peer::DEFAULT_PORT,
                        )
                    } else {
                        let (host, port) = addr
                            .rsplit_once(':')
                            .map(|(h, p)| {
                                (
                                    h.to_string(),
                                    p.parse().unwrap_or(nexdesk_peer::DEFAULT_PORT),
                                )
                            })
                            .unwrap_or((addr.clone(), nexdesk_peer::DEFAULT_PORT));
                        nexdesk_core::knownhosts::host_key(&host, port)
                    };
                    self.remote_probe = None;
                    if matches!(
                        known.lookup(&key, &fp),
                        nexdesk_core::knownhosts::Lookup::Match
                    ) {
                        let relay = self.pending_relay.clone();
                        self.start_viewer(&addr, relay.as_deref(), None);
                    } else {
                        // unknown or changed: the user must compare the fingerprint first
                        self.remote_trust = Some((addr, fp));
                    }
                    changed = true;
                }
                Ok(Err(e)) => {
                    self.remote_msg = format!("Could not reach the agent: {e}");
                    self.remote_probe = None;
                    changed = true;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(_) => {
                    self.remote_probe = None;
                    changed = true;
                }
            }
        }
        let mut exited = false;
        if let Some(a) = self.agent.as_ref() {
            while let Ok(ev) = a.events.try_recv() {
                changed = true;
                match ev {
                    AgentEvent::Identity(f) => self.agent_fp = Some(f),
                    AgentEvent::Id(i) => self.agent_id = Some(i),
                    AgentEvent::Relay(t) => self.relay_status = t,
                    AgentEvent::Risk(times, relay) => self.agent_risk = Some((times, relay)),
                    AgentEvent::Request(f) => {
                        self.agent_helper = nexdesk_peer::store::default_dir()
                            .and_then(|d| nexdesk_peer::shield::load_helpers(&d).remove(&f));
                        self.agent_request = Some(f);
                        self.agent_request_at = Some(std::time::Instant::now());
                        self.nav.screen = Screen::Remote; // make sure the person sees the question
                        #[cfg(unix)]
                        crate::instance::raise(); // and that this window is in front
                    }
                    AgentEvent::Session(f) => {
                        self.session_helper = nexdesk_peer::store::default_dir()
                            .and_then(|d| nexdesk_peer::shield::load_helpers(&d).remove(&f));
                        self.agent_session = Some(f);
                        nexdesk_core::logs::console(
                            LogLevel::Info,
                            "remote",
                            "a viewer is controlling this computer",
                        );
                    }
                    AgentEvent::SessionEnd => self.agent_session = None,
                    AgentEvent::Economy(on) => {
                        self.remote_msg = if on {
                            "The connection is slow: the other person sees a simpler grey picture so it keeps up."
                        } else {
                            "The connection is fast again: full colour is back."
                        }
                        .into();
                    }
                    AgentEvent::Ended(_, blocked) => {
                        self.remote_msg = if blocked {
                            "Session ended and that computer is blocked: it can never connect again."
                        } else {
                            "Session ended."
                        }
                        .into();
                        nexdesk_core::logs::console(
                            LogLevel::Info,
                            "remote",
                            if blocked {
                                "session ended by the user, viewer blocked"
                            } else {
                                "session ended by the user"
                            },
                        );
                    }
                    AgentEvent::Warn(t) => self.remote_msg = t,
                    AgentEvent::Files(c, b, n) => {
                        self.files_request = Some((c, b, n));
                        self.nav.screen = Screen::Remote;
                        #[cfg(unix)]
                        crate::instance::raise();
                    }
                    AgentEvent::Chat(t) => {
                        self.chat_log.push((false, t));
                        if self.chat_log.len() > 100 {
                            self.chat_log.remove(0);
                        }
                        self.nav.screen = Screen::Remote;
                    }
                    AgentEvent::Exited => exited = true,
                }
            }
        }
        if exited {
            self.agent = None;
            self.agent_request = None;
            self.agent_session = None;
            self.files_request = None;
            self.agent_fp = None;
            self.agent_id = None;
            self.relay_status.clear();
            self.remote_msg = "The sharing agent stopped.".into();
        }
        self.viewers
            .retain_mut(|c| !matches!(c.try_wait(), Ok(Some(_))));
        if changed {
            cx.notify();
        }
        self.remote_probe.is_some() || self.agent.is_some()
    }

    pub(super) fn start_viewer(&mut self, addr: &str, relay: Option<&str>, trust: Option<&str>) {
        match nexdesk_peer::control::launch_viewer(addr, relay, trust, true) {
            Ok(c) => {
                self.viewers.push(c);
                self.remote_msg = format!("Opened a remote control window for {addr}.");
                nexdesk_core::logs::console(
                    LogLevel::Info,
                    "remote",
                    &format!(
                        "viewer started for {addr}{}",
                        if relay.is_some() { " (via relay)" } else { "" }
                    ),
                );
            }
            Err(e) => self.remote_msg = e,
        }
    }

    /// The relay server typed in the box, with the default port added; saved for next time.
    pub(super) fn relay_setting(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Result<Option<String>, String> {
        let raw = self.relay_input.read(cx).value().trim().to_string();
        let dir = nexdesk_peer::store::default_dir();
        if raw.is_empty() {
            if let Some(d) = &dir {
                let _ = nexdesk_peer::store::save_relay(d, "");
            }
            return Ok(None);
        }
        if !nexdesk_peer::control::valid_addr(&raw) {
            return Err(
                "The relay server must look like relay.example.com or relay.example.com:21117."
                    .into(),
            );
        }
        if nexdesk_peer::control::is_wildcard_host(&raw) {
            return Err("0.0.0.0 is the address a relay listens on, not where to find it. Enter the real address of the computer that runs nexdesk-relay, for example 192.168.1.20:21117 (the same on every computer). On a local network you can skip the relay and connect to the other computer's address instead.".into());
        }
        if let Some(d) = &dir {
            let _ = nexdesk_peer::store::save_relay(d, &raw);
        }
        Ok(Some(if raw.contains(':') {
            raw
        } else {
            format!("{raw}:{}", nexdesk_network::DEFAULT_RELAY_PORT)
        }))
    }

    pub fn remote_connect(&mut self, cx: &mut Context<Self>) {
        let raw = self.remote_addr.read(cx).value().trim().to_string();
        let compact: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
        let (addr, relay) = if nexdesk_network::proto::valid_id(&compact) {
            match self.relay_setting(cx) {
                Ok(Some(r)) => (compact, Some(r)),
                Ok(None) => {
                    self.remote_msg =
                        "To connect by ID, enter the relay server in the box below first.".into();
                    return;
                }
                Err(e) => {
                    self.remote_msg = e;
                    return;
                }
            }
        } else if nexdesk_peer::control::valid_addr(&raw) {
            (nexdesk_peer::control::with_port(&raw), None)
        } else {
            self.remote_msg =
                "Enter a nine digit ID, or an address like 192.168.1.20 or pc.lan:21118.".into();
            return;
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let (a2, r2) = (addr.clone(), relay.clone());
        std::thread::spawn(move || {
            let _ = tx.send(nexdesk_peer::control::probe(&a2, r2.as_deref()));
        });
        self.pending_relay = relay;
        self.remote_probe = Some((addr, rx));
        self.remote_msg = "Contacting the agent...".into();
    }

    /// "Establish Session": NexDesk peer connection, or RDP to the typed address.
    pub fn establish_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.remote_mode_open = false;
        if self.remote_mode == 0 {
            self.remote_connect(cx);
            cx.notify();
            return;
        }
        let raw = self.remote_addr.read(cx).value().trim().to_string();
        let compact: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
        if raw.is_empty() {
            self.remote_msg = "Enter the computer's address, for example 172.31.203.37.".into();
        } else if nexdesk_network::proto::valid_id(&compact) {
            self.remote_msg =
                "A nine digit ID only works with NexDesk Direct. For RDP enter the address.".into();
        } else if raw.chars().any(|c| c.is_whitespace() || c.is_control()) {
            self.remote_msg = "The address cannot contain spaces.".into();
        } else if let Some(i) = self
            .state
            .profiles
            .iter()
            .position(|p| p.host.trim().eq_ignore_ascii_case(&raw))
        {
            // A saved connection for this address: connect it (saved password or prompt).
            self.selected_profile = Some(i);
            self.state.selected = Some(i);
            self.remote_msg = format!(
                "Connecting to the saved connection \"{}\".",
                self.state.profiles[i].name
            );
            self.open_password_dialog(window, cx);
        } else {
            // RDP needs a user name: open the new-connection form with the address filled in.
            let low = self.remote_mode == 2;
            self.open_editor_new(window, cx);
            if let Some(ed) = self.editor.as_mut() {
                ed.host.update(cx, |i, cx| i.set_value(&raw, cx));
                if low {
                    ed.speed = nexdesk_core::profiles::Speed::Slow;
                    ed.color_depth = 16;
                    ed.max_fps = 30;
                    ed.advanced = true;
                }
            }
            self.remote_msg = "Enter the user name for this computer, then connect.".into();
        }
        cx.notify();
    }

    /// "Fill from saved": the address of the selected (or first) saved connection.
    pub fn fill_remote_from_saved(&mut self, cx: &mut Context<Self>) {
        let p = self
            .selected_profile
            .and_then(|i| self.state.profiles.get(i))
            .or_else(|| self.state.profiles.first());
        match p.map(|p| p.host.clone()) {
            Some(h) => {
                self.remote_addr.update(cx, |i, cx| i.set_value(&h, cx));
                if self.remote_mode == 0 {
                    self.remote_mode = 1; // saved connections are RDP
                }
            }
            None => self.remote_msg = "No saved connections yet.".into(),
        }
        cx.notify();
    }

    pub fn toggle_agent(&mut self, cx: &mut Context<Self>) {
        if let Some(mut a) = self.agent.take() {
            a.stop();
            self.agent_fp = None;
            self.agent_id = None;
            self.relay_status.clear();
            self.agent_request = None;
            self.agent_session = None;
            self.remote_msg = "Sharing stopped.".into();
            nexdesk_core::logs::console(LogLevel::Info, "remote", "screen sharing stopped");
            return;
        }
        let listen = format!("0.0.0.0:{}", nexdesk_peer::DEFAULT_PORT);
        let relay = match self.relay_setting(cx) {
            Ok(r) => r,
            Err(e) => {
                self.remote_msg = e;
                return;
            }
        };
        match nexdesk_peer::control::Agent::start(
            &listen,
            relay.as_deref(),
            self.share_view_only,
            self.share_clipboard,
        ) {
            Ok(a) => {
                self.agent = Some(a);
                self.remote_msg =
                    "Sharing started. Every viewer must be approved here first.".into();
                nexdesk_core::logs::console(
                    LogLevel::Info,
                    "remote",
                    "screen sharing started (consent required per viewer)",
                );
            }
            Err(e) => self.remote_msg = e,
        }
    }

    pub(super) fn answer_files(&mut self, yes: bool) {
        if let Some(a) = self.agent.as_mut() {
            a.answer_files(yes);
        }
        self.files_request = None;
    }

    pub fn send_chat(&mut self, cx: &mut Context<Self>) {
        let text = self.chat_input.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        if let Some(a) = self.agent.as_mut() {
            a.send_chat(&text);
            self.chat_log
                .push((true, nexdesk_peer::wire::clean_chat(&text)));
            if self.chat_log.len() > 100 {
                self.chat_log.remove(0);
            }
        }
        self.chat_input.update(cx, |i, cx| i.set_value("", cx));
    }

    /// Copy this computer's ID (digits only, no spaces) to the clipboard.
    pub fn copy_id(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.agent_id.clone() {
            cx.write_to_clipboard(ClipboardItem::new_string(id));
            self.remote_msg = "ID copied.".into();
        }
    }

    /// Give this computer a new ID. Sharing restarts so the relay learns it; the fingerprint stays the same.
    pub fn new_id(&mut self, cx: &mut Context<Self>) {
        let Some(dir) = nexdesk_peer::store::default_dir() else {
            self.remote_msg = "Cannot find the config directory.".into();
            return;
        };
        if let Err(e) = nexdesk_peer::store::new_id(&dir) {
            self.remote_msg = format!("Could not create a new ID: {e}");
            return;
        }
        if self.agent.is_some() {
            self.toggle_agent(cx); // stop
            self.toggle_agent(cx); // start again with the new ID
        }
        self.remote_msg = "New ID created. The old one no longer reaches this computer.".into();
    }

    pub(super) fn answer_request(&mut self, yes: bool) {
        // a stranger cannot be let in before the warning had time to be read (also not by Enter)
        if yes && self.allow_wait() > 0 {
            return;
        }
        if let Some(a) = self.agent.as_mut() {
            a.answer(yes);
        }
        self.agent_request = None;
        self.agent_risk = None;
        self.agent_helper = None;
        self.agent_request_at = None;
    }

    /// Seconds left before Allow works: 5 for a viewer never allowed before, 0 otherwise.
    pub(super) fn allow_wait(&self) -> u64 {
        const STRANGER_WAIT: u64 = 5;
        let stranger = self.agent_risk.map(|(n, _)| n == 0).unwrap_or(true);
        match (stranger, self.agent_request_at) {
            (true, Some(t)) => STRANGER_WAIT.saturating_sub(t.elapsed().as_secs()),
            _ => 0,
        }
    }

    /// "Help me": start sharing (if it is not running) and show what to read out to the helper.
    pub fn help_me(&mut self, cx: &mut Context<Self>) {
        if self.agent.is_none() {
            self.toggle_agent(cx);
        }
        self.help_open = self.agent.is_some();
        self.nav.screen = Screen::Remote;
        cx.notify();
    }

    /// Close the "Help me" dialog and stop sharing.
    pub fn stop_help(&mut self, cx: &mut Context<Self>) {
        self.help_open = false;
        if self.agent.is_some() {
            self.toggle_agent(cx);
        }
        cx.notify();
    }

    /// Remember the viewer that is connected now as a helper, under the typed name.
    pub fn save_helper(&mut self, cx: &mut Context<Self>) {
        let Some(fp) = self.agent_session.clone() else {
            return;
        };
        let name = nexdesk_peer::shield::clean_helper_name(&self.helper_name.read(cx).value());
        if name.is_empty() {
            self.remote_msg = "Type a name for this helper first, for example Dad.".into();
            return;
        }
        let saved = nexdesk_peer::store::default_dir()
            .ok_or_else(|| "Cannot find the config directory.".to_string())
            .and_then(|d| {
                nexdesk_peer::shield::save_helper(&d, &fp, &name).map_err(|e| e.to_string())
            });
        self.remote_msg = match saved {
            Ok(()) => {
                self.session_helper = Some(name.clone());
                format!("Saved. Next time the question will say it is {name}.")
            }
            Err(e) => format!("Could not save the helper: {e}"),
        };
        self.helper_name.update(cx, |i, cx| i.set_value("", cx));
        cx.notify();
    }

    /// End the session of the viewer controlling this computer; `block` refuses it from now on.
    pub fn end_agent_session(&mut self, block: bool) {
        if let Some(a) = self.agent.as_mut() {
            a.end_session(block);
        }
    }
}
