use std::ops::Range;

use crate::{
    books::books_view,
    connections::connection_view,
    devices::devices_view,
    header::{header_view, popup_close, HeaderState},
    logs::logs_view,
    navigation::{Navigation, Screen},
    primitives::{ico, popup_header, toolbar_button_dyn},
    remote::{remote_dialog, remote_view},
    sessions::session_view,
    settings::{settings_view, vault_dialog_view},
    sidebar::sidebar_view,
    state::ManagerState,
    theme::*,
};

use gpui::{
    div, fill, prelude::*, px, relative, rgba, size, App, Bounds, ClipboardItem, Context,
    CursorStyle, Decorations, Element, ElementId, ElementInputHandler, Entity, EntityInputHandler,
    FocusHandle, FontWeight, GlobalElementId, KeyBinding, LayoutId, MouseButton, PaintQuad, Pixels,
    Point, Render, ResizeEdge, ShapedLine, SharedString, Style, TextRun, UTF16Selection, Window,
    WindowBackgroundAppearance, WindowBounds, WindowDecorations, WindowOptions,
};

use gpui_platform::application;
use nexdesk_core::{
    books::AddressBooks,
    credentials::Secret,
    logs::{self, Kind as LogKind, Level as LogLevel},
    profiles::{file_stem_for, Profile, Speed},
    settings::Settings,
    vault::{KdfParams, Vault, VaultError},
};

// ============================================================================
// Password input actions
// ============================================================================

gpui::actions!(
    nexdesk_text_input,
    [
        InputBackspace,
        InputDelete,
        InputLeft,
        InputRight,
        InputSelectLeft,
        InputSelectRight,
        InputSelectAll,
        InputHome,
        InputEnd,
        InputPaste,
        InputCopy,
        InputCut,
        InputSelectHome,
        InputSelectEnd,
        InputWordLeft,
        InputWordRight,
        InputSelectWordLeft,
        InputSelectWordRight,
        InputDeleteWordBack,
        InputDeleteWordForward,
        InputSubmit,
    ]
);

gpui::actions!(nexdesk_app, [AppEscape, AppConfirm]);

fn char_class(c: char) -> u8 {
    if c.is_whitespace() {
        0
    } else if c.is_alphanumeric() || c == '_' {
        1
    } else {
        2
    }
}

/// Start of the word before `offset`: skip spaces, then one run of the same kind of character.
fn word_back(s: &str, offset: usize) -> usize {
    let mut pos = offset.min(s.len());
    let mut chars = s[..pos].char_indices().rev().peekable();
    while let Some(&(i, c)) = chars.peek() {
        if char_class(c) == 0 {
            pos = i;
            chars.next();
        } else {
            break;
        }
    }
    if let Some(&(_, c)) = chars.peek() {
        let class = char_class(c);
        for (i, c) in chars {
            if char_class(c) != class {
                break;
            }
            pos = i;
        }
    }
    pos
}

/// End of the word after `offset`: skip spaces, then one run of the same kind of character.
fn word_fwd(s: &str, offset: usize) -> usize {
    let mut pos = offset.min(s.len());
    let mut chars = s[pos..].char_indices().peekable();
    while let Some(&(i, c)) = chars.peek() {
        if char_class(c) == 0 {
            pos = offset + i + c.len_utf8();
            chars.next();
        } else {
            break;
        }
    }
    if let Some(&(_, c)) = chars.peek() {
        let class = char_class(c);
        for (i, c) in chars {
            if char_class(c) != class {
                break;
            }
            pos = offset + i + c.len_utf8();
        }
    }
    pos
}

/// Raised by a text field when Enter is pressed in it.
pub enum TextInputEvent {
    Submit,
}

impl gpui::EventEmitter<TextInputEvent> for TextInput {}

// ============================================================================
// Application
// ============================================================================

pub struct NexDeskApp {
    pub state: ManagerState,
    pub nav: Navigation,
    pub form: Profile,

    pub selected_profile: Option<usize>,

    pub password_dialog: bool,
    pub password_input: Entity<TextInput>,
    pub password_error: Option<String>,

    /// Open "New / Edit connection" dialog, if any.
    pub editor: Option<Editor>,
    /// Index awaiting a second click on Delete (confirmation).
    pub pending_delete: Option<usize>,

    /// Sidebar shows icons only.
    pub sidebar_collapsed: bool,
    /// Connections as tiles (true) or as a list (false).
    pub grid_view: bool,
    history: Vec<Screen>,
    hist_pos: usize,
    pub search_open: bool,
    pub search_input: Entity<TextInput>,

    // logs / devices / address books
    pub logs_open: bool,
    log_entries: Vec<logs::Entry>,
    conn_log: Vec<logs::Entry>,
    log_loaded: Option<std::time::Instant>,
    pub confirm_clear: bool,
    pub books: AddressBooks,
    pub book_sel: Option<usize>,
    pub book_input: Entity<TextInput>,

    pub prefs: Settings,
    pub menu_open: bool,
    info_dialog: Option<InfoDialog>,

    // password vault
    vault: Option<Vault>,
    vault_dialog: Option<VaultDlg>,
    vault_pw1: Entity<TextInput>,
    vault_pw2: Entity<TextInput>,
    vault_rec: Entity<TextInput>,
    vault_error: Option<String>,
    /// Recovery key to display once after creating the vault.
    vault_new_key: Option<String>,
    save_pw: bool,
    confirm_wipe: bool,
    /// Network scan for computers with RDP enabled (Devices page).
    pub scan: Option<nexdesk_core::discover::Scan>,

    // Remote Control (NexDesk peer protocol)
    remote_addr: Entity<TextInput>,
    remote_probe: Option<(String, std::sync::mpsc::Receiver<Result<String, String>>)>,
    /// Agent address and the fingerprint the user is asked to trust.
    remote_trust: Option<(String, String)>,
    remote_msg: String,
    agent: Option<nexdesk_peer::control::Agent>,
    agent_fp: Option<String>,
    relay_input: Entity<TextInput>,
    agent_id: Option<String>,
    relay_status: String,
    /// Relay used by the connection attempt in progress (ID connections only).
    pending_relay: Option<String>,
    agent_request: Option<String>,
    /// The connected viewer wants to send files: (count, bytes, first name).
    files_request: Option<(u32, u64, String)>,
    chat_log: Vec<(bool, String)>,
    chat_input: Entity<TextInput>,
    pub share_view_only: bool,
    pub share_clipboard: bool,
    /// Show the relay server and sharing options on the Remote Control page.
    pub remote_adv: bool,
    viewers: Vec<std::process::Child>,
    /// Focus anchor for the window itself, so Esc/Enter work when no text field has focus.
    root_focus: FocusHandle,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum VaultDlg {
    Setup,
    Unlock,
    UseRecovery,
    ChangeMaster,
    ShowRecoveryKey,
}

/// What the Preferences page needs to know about the vault.
#[derive(Clone, Copy)]
pub struct VaultStatus {
    pub exists: bool,
    pub unlocked: bool,
    pub count: usize,
    pub confirm_wipe: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum InfoDialog {
    Shortcuts,
    About,
}

/// State of the connection editor dialog.
pub struct Editor {
    /// Name of the profile being edited (`None` = creating a new one).
    original: Option<String>,
    name: Entity<TextInput>,
    host: Entity<TextInput>,
    user: Entity<TextInput>,
    domain: Entity<TextInput>,
    pre_cmd: Entity<TextInput>,
    post_cmd: Entity<TextInput>,
    width: Entity<TextInput>,
    height: Entity<TextInput>,
    clipboard: bool,
    fullscreen: bool,
    speed: Speed,
    error: Option<String>,
}

fn make_input(
    cx: &mut Context<NexDeskApp>,
    placeholder: &'static str,
    value: &str,
) -> Entity<TextInput> {
    let input = cx.new(|cx| TextInput::new(cx, false, placeholder));
    input.update(cx, |i, cx| i.set_value(value, cx));
    input
}

impl NexDeskApp {
    pub fn new(
        engine_path: std::path::PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let password_input = cx.new(|cx| TextInput::new(cx, true, "Password"));
        let search_input = cx.new(|cx| TextInput::new(cx, false, "Search"));
        let book_input = cx.new(|cx| TextInput::new(cx, false, "New address book"));
        let vault_pw1 = cx.new(|cx| TextInput::new(cx, true, "Master password"));
        let vault_pw2 = cx.new(|cx| TextInput::new(cx, true, "Repeat master password"));
        let vault_rec = cx.new(|cx| TextInput::new(cx, false, "XXXX-XXXX-XXXX-..."));
        // Re-render the list while typing in the search box.
        cx.observe(&search_input, |_, _, cx| cx.notify()).detach();

        let prefs = Settings::load();
        crate::theme::set_theme(prefs.theme);
        let vault_exists = nexdesk_core::vault::default_path()
            .map(|p| Vault::exists(&p))
            .unwrap_or(false);
        let mut me = Self {
            state: ManagerState::load(engine_path),
            nav: Navigation::default(),
            form: Profile::default(),
            selected_profile: None,
            password_dialog: false,
            password_input,
            password_error: None,
            editor: None,
            pending_delete: None,
            sidebar_collapsed: prefs.sidebar_collapsed,
            grid_view: prefs.grid_view,
            history: vec![Screen::Connections],
            hist_pos: 0,
            search_open: false,
            search_input,
            logs_open: true,
            log_entries: Vec::new(),
            conn_log: Vec::new(),
            log_loaded: None,
            confirm_clear: false,
            books: nexdesk_core::books::default_path()
                .map(|p| AddressBooks::load(&p))
                .unwrap_or_else(AddressBooks::in_memory),
            book_sel: None,
            book_input,
            prefs,
            menu_open: false,
            info_dialog: None,
            vault: None,
            vault_dialog: None,
            vault_pw1,
            vault_pw2,
            vault_rec,
            vault_error: None,
            vault_new_key: None,
            save_pw: false,
            confirm_wipe: false,
            scan: None,
            remote_addr: make_input(cx, "Address (192.168.1.20) or 9-digit ID", ""),
            remote_probe: None,
            remote_trust: None,
            remote_msg: String::new(),
            agent: None,
            agent_fp: None,
            relay_input: make_input(
                cx,
                "relay.example.com:21117",
                &nexdesk_peer::store::default_dir()
                    .and_then(|d| nexdesk_peer::store::load_relay(&d))
                    .unwrap_or_default(),
            ),
            agent_id: None,
            relay_status: String::new(),
            pending_relay: None,
            agent_request: None,
            files_request: None,
            chat_log: Vec::new(),
            chat_input: make_input(cx, "Message to the person connected", ""),
            share_view_only: false,
            share_clipboard: true,
            remote_adv: false,
            viewers: Vec::new(),
            root_focus: cx.focus_handle(),
        };
        if vault_exists {
            me.open_vault_dialog(VaultDlg::Unlock, window, cx);
        } else {
            window.focus(&me.root_focus, cx); // so Esc and Enter reach the window even before anything is clicked
        }
        // Enter inside a field does what its button does.
        let (a, c, p) = (
            me.remote_addr.clone(),
            me.chat_input.clone(),
            me.password_input.clone(),
        );
        cx.subscribe(&a, |this, _, _: &TextInputEvent, cx| {
            this.remote_connect(cx);
            cx.notify();
        })
        .detach();
        cx.subscribe(&c, |this, _, _: &TextInputEvent, cx| {
            this.send_chat(cx);
            cx.notify();
        })
        .detach();
        cx.subscribe_in(&p, window, |this, _, _: &TextInputEvent, window, cx| {
            if this.password_dialog {
                this.connect_selected(window, cx);
            }
        })
        .detach();
        me
    }

    /// Change a preference, save it and apply it immediately.
    pub fn update_settings(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Settings)) {
        f(&mut self.prefs);
        crate::theme::set_theme(self.prefs.theme);
        if let Err(e) = self.prefs.save() {
            self.state.status = format!("Could not save preferences: {e}");
        }
        cx.notify();
    }

    // ------------------------------------------------------------------
    // Password vault
    // ------------------------------------------------------------------

    fn vault_file() -> Option<std::path::PathBuf> {
        nexdesk_core::vault::default_path()
    }

    fn vault_exists() -> bool {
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
        cx.notify();
    }

    fn vault_err(&mut self, e: VaultError, cx: &mut Context<Self>) {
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
        self.confirm_wipe = false;
        self.state.status = "Vault locked.".into();
        cx.notify();
    }

    pub fn wipe_vault_passwords(&mut self, cx: &mut Context<Self>) {
        if !self.confirm_wipe {
            self.confirm_wipe = true;
            cx.notify();
            return;
        }
        self.confirm_wipe = false;
        if let Some(v) = self.vault.as_mut() {
            match v.clear() {
                Ok(()) => self.state.status = "All saved passwords were deleted.".into(),
                Err(e) => self.state.status = e.to_string(),
            }
        }
        cx.notify();
    }

    pub fn forget_saved_password(&mut self, cx: &mut Context<Self>) {
        if let (Some(p), Some(v)) = (self.selected_profile_cloned(), self.vault.as_mut()) {
            let _ = v.remove(&p.name);
            self.state.status = format!("Saved password for \"{}\" removed.", p.name);
        }
        cx.notify();
    }

    fn vault_status(&self) -> VaultStatus {
        VaultStatus {
            exists: Self::vault_exists(),
            unlocked: self.vault.is_some(),
            count: self.vault.as_ref().map(|v| v.len()).unwrap_or(0),
            confirm_wipe: self.confirm_wipe,
        }
    }

    /// Start the session; on success optionally remember the password in the vault.
    fn launch(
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
                    if let Some(v) = self.vault.as_mut() {
                        if let Err(e) = v.set(&name, password) {
                            self.state.status =
                                format!("Connected, but the password could not be saved: {e}");
                        }
                    }
                }
                self.nav.screen = Screen::Sessions;
                cx.notify();
                Ok(id)
            }
            Err(e) => Err(e.to_string()),
        }
    }

    // ------------------------------------------------------------------
    // Remote Control (viewer and agent run as separate processes)
    // ------------------------------------------------------------------

    /// Collect results of background work; returns true while something is still pending.
    fn poll_remote(&mut self, cx: &mut Context<Self>) -> bool {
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
                    AgentEvent::Request(f) => {
                        self.agent_request = Some(f);
                        self.nav.screen = Screen::Remote; // make sure the person sees the question
                        #[cfg(unix)]
                        crate::instance::raise(); // and that this window is in front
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

    fn start_viewer(&mut self, addr: &str, relay: Option<&str>, trust: Option<&str>) {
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
    fn relay_setting(&mut self, cx: &mut Context<Self>) -> Result<Option<String>, String> {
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

    pub fn toggle_agent(&mut self, cx: &mut Context<Self>) {
        if let Some(mut a) = self.agent.take() {
            a.stop();
            self.agent_fp = None;
            self.agent_id = None;
            self.relay_status.clear();
            self.agent_request = None;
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

    fn answer_files(&mut self, yes: bool) {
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

    fn answer_request(&mut self, yes: bool) {
        if let Some(a) = self.agent.as_mut() {
            a.answer(yes);
        }
        self.agent_request = None;
    }

    pub fn refresh_logs(&mut self) {
        self.conn_log = logs::read_tail(LogKind::Connection, 2000);
        if let Screen::Logs(kind) = self.nav.screen {
            self.log_entries = if kind == LogKind::Connection {
                self.conn_log.iter().take(500).cloned().collect()
            } else {
                logs::read_tail(kind, 500)
            };
        }
        self.log_loaded = Some(std::time::Instant::now());
    }

    // ------------------------------------------------------------------
    // Navigation (back / forward like a file manager)
    // ------------------------------------------------------------------

    pub fn navigate(&mut self, screen: Screen, cx: &mut Context<Self>) {
        if self.nav.screen != screen {
            self.history.truncate(self.hist_pos + 1);
            self.history.push(screen);
            self.hist_pos = self.history.len() - 1;
            self.nav.screen = screen;
        }
        self.confirm_clear = false;
        self.refresh_logs();
        cx.notify();
    }

    pub fn go_back(&mut self, cx: &mut Context<Self>) {
        if self.hist_pos > 0 {
            self.hist_pos -= 1;
            self.nav.screen = self.history[self.hist_pos];
            cx.notify();
        }
    }

    pub fn go_forward(&mut self, cx: &mut Context<Self>) {
        if self.hist_pos + 1 < self.history.len() {
            self.hist_pos += 1;
            self.nav.screen = self.history[self.hist_pos];
            cx.notify();
        }
    }

    pub fn toggle_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_open = !self.search_open;
        if self.search_open {
            let fh = self.search_input.read(cx).focus_handle.clone();
            window.focus(&fh, cx);
        } else {
            self.search_input.update(cx, |i, cx| i.set_value("", cx));
        }
        cx.notify();
    }

    // ------------------------------------------------------------------
    // Connection editor (New / Edit / Duplicate / Delete)
    // ------------------------------------------------------------------

    fn selected_profile_cloned(&self) -> Option<Profile> {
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

    fn open_editor(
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
        let first = host.read(cx).focus_handle.clone();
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
            error: None,
        });
        window.focus(&first, cx);
        cx.notify();
    }

    /// Esc: close the top-most popup. A connection request is refused, never accepted.
    fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.files_request.is_some() {
            self.answer_files(false);
        } else if self.agent_request.is_some() {
            self.answer_request(false);
        } else if self.remote_trust.is_some() {
            self.remote_trust = None;
            self.remote_msg = "Cancelled. Nothing was connected.".into();
        } else if self.info_dialog.is_some() {
            self.info_dialog = None;
        } else if self.menu_open {
            self.menu_open = false;
        } else if self.password_dialog {
            self.cancel_password_dialog(window, cx);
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

    /// Enter on a popup with only an informational purpose closes it. Questions about letting
    /// someone in are never answered by a stray Enter.
    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.info_dialog.is_some() {
            self.info_dialog = None;
            window.focus(&self.root_focus, cx);
            cx.notify();
        }
    }

    fn cancel_editor(&mut self, cx: &mut Context<Self>) {
        self.editor = None;
        cx.notify();
    }

    fn toggle_editor_flag(&mut self, flag: &str, cx: &mut Context<Self>) {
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

    /// Read the dialog fields into a validated profile.
    fn build_profile(&self, cx: &App) -> Result<Profile, String> {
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
    fn persist_profile(&self, profile: &Profile) -> Result<Vec<Profile>, String> {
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

    fn save_editor(&mut self, cx: &mut Context<Self>) {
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

        // A saved password in the unlocked vault skips the prompt.
        if let Some(saved) = self
            .vault
            .as_ref()
            .and_then(|v| v.get(&self.state.profiles[index].name))
        {
            let profile = self.state.profiles[index].clone();
            match self.launch(profile, saved, false, cx) {
                Ok(id) => {
                    self.state.status = format!("Session #{id} is connecting (saved password)...")
                }
                Err(e) => self.state.status = format!("Unable to start the RDP session: {e}"),
            }
            cx.notify();
            return;
        }

        self.password_input.update(cx, |input, cx| {
            input.reset(cx);
        });

        self.save_pw = self.vault.is_some();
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

    fn cancel_password_dialog(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.password_input.update(cx, |input, cx| {
            input.reset(cx);
        });

        self.password_error = None;
        self.password_dialog = false;

        cx.notify();
    }

    fn connect_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

        let save = self.save_pw && self.vault.is_some();
        match self.launch(profile, Secret::new(password.to_string()), save, cx) {
            Ok(id) => {
                self.password_input.update(cx, |input, cx| {
                    input.reset(cx);
                });
                self.password_error = None;
                self.password_dialog = false;
                self.state.status = format!("Session #{id} is connecting...");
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

    pub fn disconnect_session(&mut self, id: u64, cx: &mut Context<Self>) {
        match self.state.sessions.disconnect(id) {
            Ok(_) => {
                self.state.status = format!("Disconnect requested for session #{id}.");

                self.state.sessions.remove_finished();
            }

            Err(error) => {
                self.state.status = error.to_string();
            }
        }

        cx.notify();
    }
}

// ============================================================================
// Main render
// ============================================================================

impl Render for NexDeskApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.state.sessions.remove_finished();

        let profiles = self.state.profiles.clone();
        let sessions = self.state.sessions.list();

        let status: SharedString = self.state.status.clone().into();

        let filter = self.search_input.read(cx).value().trim().to_lowercase();
        let has_saved_pw = match (
            &self.vault,
            self.selected_profile
                .and_then(|i| self.state.profiles.get(i)),
        ) {
            (Some(v), Some(p)) => v.has(&p.name),
            _ => false,
        };
        if self.poll_remote(cx) {
            window.request_animation_frame(); // keep polling the helper processes
        }
        if self.scan.as_ref().map(|s| !s.is_done()).unwrap_or(false) {
            window.request_animation_frame(); // keep repainting while the scan runs
        }
        let content = match self.nav.screen {
            Screen::Connections => connection_view(
                profiles,
                self.selected_profile,
                self.pending_delete,
                self.grid_view,
                filter,
                has_saved_pw,
                cx,
            )
            .into_any_element(),

            Screen::Sessions => session_view(sessions, cx).into_any_element(),

            Screen::Devices => devices_view(
                &self.state.profiles,
                &self.conn_log,
                &filter,
                self.scan.as_ref(),
                cx,
            )
            .into_any_element(),

            Screen::Remote => remote_view(
                self.remote_addr.clone(),
                &self.remote_msg,
                self.remote_probe.is_some(),
                self.agent.is_some(),
                self.agent_fp.clone(),
                self.relay_input.clone(),
                self.agent_id.clone(),
                self.relay_status.clone(),
                self.share_view_only,
                self.share_clipboard,
                self.viewers.len(),
                self.remote_adv,
                self.chat_log.clone(),
                self.chat_input.clone(),
                cx,
            )
            .into_any_element(),

            Screen::AddressBooks => books_view(
                &self.books,
                self.book_sel,
                &self.state.profiles,
                self.book_input.clone(),
                cx,
            )
            .into_any_element(),

            Screen::Logs(kind) => {
                logs_view(kind, &self.log_entries, &filter, self.confirm_clear, cx)
                    .into_any_element()
            }

            Screen::Settings => {
                settings_view(&self.prefs, self.vault_status(), cx).into_any_element()
            }
        };

        if matches!(self.nav.screen, Screen::Logs(_) | Screen::Devices)
            && self
                .log_loaded
                .map(|t| t.elapsed().as_secs() >= 3)
                .unwrap_or(true)
        {
            self.refresh_logs();
        }
        let title = self.nav.screen.title();
        let hv = HeaderState {
            title,
            can_back: self.hist_pos > 0,
            can_forward: self.hist_pos + 1 < self.history.len(),
            sidebar_collapsed: self.sidebar_collapsed,
            grid_view: self.grid_view,
            search_open: self.search_open,
            search_input: self.search_input.clone(),
            on_connections: self.nav.screen == Screen::Connections,
            searchable: self.nav.screen.searchable(),
            menu_open: self.menu_open,
        };

        let client = matches!(window.window_decorations(), Decorations::Client { .. });
        let rounded = client && !window.is_maximized();

        let body = div()
            .flex_1()
            .flex()
            .min_h_0()
            .child(sidebar_view(
                self.nav.screen,
                self.sidebar_collapsed,
                self.logs_open,
                cx,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id("content-scroll")
                            .flex_1()
                            .min_w_0()
                            .p_6()
                            .overflow_y_scroll()
                            .child(content),
                    )
                    .child(
                        div()
                            .h(px(30.))
                            .px_4()
                            .flex()
                            .items_center()
                            .text_xs()
                            .text_color(muted())
                            .child(status),
                    ),
            );

        let mut main = div()
            .size_full()
            .bg(window_bg())
            .text_color(text())
            .flex()
            .flex_col()
            .overflow_hidden()
            .when(rounded, |d| {
                d.rounded(px(12.)).border_1().border_color(border())
            })
            .child(header_view(hv, client, cx))
            .child(body);

        if let Some(ed) = self.editor.as_ref() {
            main = main.child(editor_dialog(ed, cx));
        } else if self.password_dialog {
            main = main.child(password_dialog(
                self.selected_profile
                    .and_then(|i| self.state.profiles.get(i))
                    .map(|p| p.name.clone())
                    .unwrap_or_else(|| "Connection".into()),
                self.password_input.clone(),
                self.password_error.clone(),
                if self.vault.is_some() {
                    Some(self.save_pw)
                } else {
                    None
                },
                Self::vault_exists(),
                cx,
            ));
        }

        if self.menu_open {
            main = main.child(menu_popover(cx));
        }
        if let Some(d) = self.info_dialog {
            main = main.child(info_dialog(d, cx));
        }
        if let Some((addr, fp)) = self.remote_trust.clone() {
            main = main.child(remote_dialog(
                "Trust this computer?",
                vec![
                    if nexdesk_network::proto::valid_id(&addr) { format!("First connection to the computer with ID {addr}.") } else { format!("First connection to {addr}.") },
                    "Its fingerprint is:".into(),
                    fp.clone(),
                    "Compare it with the fingerprint shown on that computer (Remote Control > Share this computer). Only continue if they are identical.".into(),
                ],
                "Trust and connect",
                "Cancel",
                cx.listener(move |this, _e, _w, cx| {
                    if let Some((a, f)) = this.remote_trust.take() {
                        let relay = this.pending_relay.clone();
                        this.start_viewer(&a, relay.as_deref(), Some(&f));
                    }
                    cx.notify();
                }),
                cx.listener(|this, _e, _w, cx| {
                    this.remote_trust = None;
                    this.remote_msg = "Cancelled. Nothing was connected.".into();
                    cx.notify();
                }),
            ));
        }
        if let Some((count, bytes, first)) = self.files_request.clone() {
            let size = if bytes >= 1 << 30 {
                format!("{:.1} GB", bytes as f64 / (1u64 << 30) as f64)
            } else {
                format!("{:.1} MB", bytes as f64 / (1u64 << 20) as f64)
            };
            main = main.child(remote_dialog(
                "Receive files?",
                vec![
                    format!("The connected computer wants to send you {count} file(s), {size} in total."),
                    format!("First: {first}"),
                    "They are saved in Downloads/NexDesk. Existing files are never replaced. Only accept files you expect.".into(),
                ],
                "Accept",
                "Decline",
                cx.listener(|this, _e, _w, cx| {
                    this.answer_files(true);
                    cx.notify();
                }),
                cx.listener(|this, _e, _w, cx| {
                    this.answer_files(false);
                    cx.notify();
                }),
            ));
        }
        if let Some(fp) = self.agent_request.clone() {
            main = main.child(remote_dialog(
                "Allow remote control?",
                vec![
                    "A computer wants to see this screen".to_string() + if self.share_view_only { " (view only)." } else { " and control it." },
                    "Its fingerprint:".into(),
                    fp,
                    "Only allow it if you expect this connection and the fingerprint matches what the other person tells you.".into(),
                ],
                "Allow",
                "Deny",
                cx.listener(|this, _e, _w, cx| {
                    this.answer_request(true);
                    cx.notify();
                }),
                cx.listener(|this, _e, _w, cx| {
                    this.answer_request(false);
                    cx.notify();
                }),
            ));
        }
        if let Some(k) = self.vault_dialog {
            main = main.child(vault_dialog_view(
                k,
                [
                    self.vault_pw1.clone(),
                    self.vault_pw2.clone(),
                    self.vault_rec.clone(),
                ],
                self.vault_error.clone(),
                self.vault_new_key.clone(),
                Self::vault_exists(),
                cx,
            ));
        }

        // Client-side decorations need their own resize handles.
        div()
            .size_full()
            .relative()
            .key_context("NexDesk")
            .track_focus(&self.root_focus)
            .on_action(cx.listener(|this, _: &AppEscape, window, cx| this.escape(window, cx)))
            .on_action(cx.listener(|this, _: &AppConfirm, window, cx| this.confirm(window, cx)))
            // Solid layer under everything, so nothing from the desktop shows through the window.
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(bg())
                    .when(rounded, |d| d.rounded(px(12.))),
            )
            .child(main)
            .when(client && !window.is_maximized(), |d| {
                d.children(resize_handles())
            })
    }
}

fn resize_handles() -> Vec<gpui::AnyElement> {
    use gpui::CursorStyle as C;
    use ResizeEdge as E;
    const T: f32 = 5.;
    const K: f32 = 12.;
    let mk = |id: &'static str, edge: E, cursor: C| {
        div()
            .id(id)
            .absolute()
            .cursor(cursor)
            .on_mouse_down(MouseButton::Left, move |_, window, _| {
                window.start_window_resize(edge)
            })
    };
    vec![
        mk("rz-t", E::Top, C::ResizeUpDown)
            .top_0()
            .left(px(K))
            .right(px(K))
            .h(px(T))
            .into_any_element(),
        mk("rz-b", E::Bottom, C::ResizeUpDown)
            .bottom_0()
            .left(px(K))
            .right(px(K))
            .h(px(T))
            .into_any_element(),
        mk("rz-l", E::Left, C::ResizeLeftRight)
            .left_0()
            .top(px(K))
            .bottom(px(K))
            .w(px(T))
            .into_any_element(),
        mk("rz-r", E::Right, C::ResizeLeftRight)
            .right_0()
            .top(px(K))
            .bottom(px(K))
            .w(px(T))
            .into_any_element(),
        mk("rz-tl", E::TopLeft, C::ResizeUpLeftDownRight)
            .top_0()
            .left_0()
            .size(px(K))
            .into_any_element(),
        mk("rz-tr", E::TopRight, C::ResizeUpRightDownLeft)
            .top_0()
            .right_0()
            .size(px(K))
            .into_any_element(),
        mk("rz-bl", E::BottomLeft, C::ResizeUpRightDownLeft)
            .bottom_0()
            .left_0()
            .size(px(K))
            .into_any_element(),
        mk("rz-br", E::BottomRight, C::ResizeUpLeftDownRight)
            .bottom_0()
            .right_0()
            .size(px(K))
            .into_any_element(),
    ]
}
fn menu_item(
    id: &'static str,
    label: &'static str,
    shortcut: &'static str,
    cx: &mut Context<NexDeskApp>,
    f: fn(&mut NexDeskApp, &mut Context<NexDeskApp>),
) -> impl IntoElement {
    div()
        .id(id)
        .h(px(34.))
        .px_3()
        .rounded(px(8.))
        .flex()
        .items_center()
        .justify_between()
        .text_sm()
        .cursor_pointer()
        .hover(|s| s.bg(row_hover()))
        .on_click(cx.listener(move |this, _e, _w, cx| {
            this.menu_open = false;
            f(this, cx);
            cx.notify();
        }))
        .child(label)
        .child(div().text_xs().text_color(muted()).child(shortcut))
}

fn menu_popover(cx: &mut Context<NexDeskApp>) -> impl IntoElement {
    div()
        .id("menu-backdrop")
        .absolute()
        .inset_0()
        .occlude()
        .on_click(cx.listener(|this, _e, _w, cx| {
            this.menu_open = false;
            cx.notify();
        }))
        .child(
            div()
                .absolute()
                .top(px(54.))
                .right(px(12.))
                .w(px(250.))
                .p_1()
                .rounded(px(12.))
                .bg(popover())
                .border_1()
                .border_color(border())
                .shadow_lg()
                .flex()
                .flex_col()
                .child(menu_item("m-prefs", "Preferences", "", cx, |this, cx| {
                    this.navigate(Screen::Settings, cx)
                }))
                .child(menu_item(
                    "m-keys",
                    "Keyboard Shortcuts",
                    "",
                    cx,
                    |this, _| this.info_dialog = Some(InfoDialog::Shortcuts),
                ))
                .child(div().h(px(1.)).my_1().mx_2().bg(border()))
                .child(menu_item("m-about", "About NexDesk", "", cx, |this, _| {
                    this.info_dialog = Some(InfoDialog::About)
                })),
        )
}

/// One key as a small raised "keycap".
fn keycap(label: &str) -> impl IntoElement {
    div()
        .px_2()
        .h(px(24.))
        .min_w(px(26.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .bg(panel_2())
        .border_1()
        .border_color(border())
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .child(label.to_string())
}

/// "Ctrl+Alt+End" becomes three keycaps joined by "+"; " / " separates alternatives.
fn keys(spec: &str) -> gpui::Div {
    let mut row = div().flex().flex_wrap().items_center().gap_1();
    for (n, alt) in spec.split(" / ").enumerate() {
        if n > 0 {
            row = row.child(div().text_xs().text_color(muted()).px_1().child("or"));
        }
        for (i, k) in alt.split('+').enumerate() {
            if i > 0 {
                row = row.child(div().text_xs().text_color(muted()).child("+"));
            }
            row = row.child(keycap(k.trim()));
        }
    }
    row
}

fn shortcut_sections() -> Vec<(&'static str, Vec<(&'static str, &'static str)>)> {
    vec![
        (
            "Anywhere in NexDesk",
            vec![
                (
                    "Esc",
                    "Close the open window or menu (a connection request is refused)",
                ),
                (
                    "Enter",
                    "Confirm in a text field; closes this information window",
                ),
                ("Tab / Shift+Tab", "Move between fields"),
            ],
        ),
        (
            "Editing text",
            vec![
                ("Shift+Left / Shift+Right", "Select one character"),
                ("Ctrl+Left / Ctrl+Right", "Move one word"),
                ("Ctrl+Shift+Left / Ctrl+Shift+Right", "Select one word"),
                ("Home / End", "Start or end of the text"),
                ("Shift+Home / Shift+End", "Select to the start or end"),
                ("Ctrl+A", "Select all"),
                ("Ctrl+C / Ctrl+X / Ctrl+V", "Copy, cut, paste"),
                ("Ctrl+Backspace / Ctrl+Delete", "Delete a word"),
            ],
        ),
        (
            "In a remote desktop (RDP) window",
            vec![
                ("Ctrl+Alt+Break", "Full screen on or off"),
                ("Ctrl+Alt+End", "Send Ctrl+Alt+Del to the remote computer"),
                (
                    "Ctrl+Alt+PageDown / Ctrl+Alt+PageUp",
                    "Next or previous tab",
                ),
                ("Middle-click a tab", "Close that tab"),
                ("Mouse to the top edge", "Show the toolbar in full screen"),
            ],
        ),
        (
            "In a NexDesk Remote Control window",
            vec![
                ("Ctrl+Alt+Pause", "Full screen on or off"),
                ("Ctrl+Alt+End", "Send Ctrl+Alt+Del"),
                ("Ctrl+Alt+C", "Open or close the chat"),
                (
                    "Drop files on the window",
                    "Send them to the other computer",
                ),
            ],
        ),
    ]
}

fn info_dialog(d: InfoDialog, cx: &mut Context<NexDeskApp>) -> impl IntoElement {
    let (title, width): (&str, f32) = match d {
        InfoDialog::Shortcuts => ("Keyboard Shortcuts", 700.),
        InfoDialog::About => ("About NexDesk", 560.),
    };
    let mut body = div().flex().flex_col().gap_4();
    match d {
        InfoDialog::Shortcuts => {
            for (section, rows) in shortcut_sections() {
                let mut group = div().flex().flex_col().gap_2().child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(accent_hover())
                        .child(section.to_uppercase()),
                );
                for (k, v) in rows {
                    group = group.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_4()
                            .child(div().w(px(290.)).flex_none().child(keys(k)))
                            .child(div().flex_1().text_sm().text_color(muted()).child(v)),
                    );
                }
                body = body.child(group);
            }
        }
        InfoDialog::About => {
            for (k, v) in [
                ("Version", env!("CARGO_PKG_VERSION")),
                ("Protocol engine", "IronRDP (Rust)"),
                ("Interface", "GPUI"),
                ("Data", "~/.config/nexdesk and ~/.local/share/nexdesk"),
            ] {
                body = body.child(
                    div()
                        .flex()
                        .gap_4()
                        .child(
                            div()
                                .w(px(160.))
                                .flex_none()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(k),
                        )
                        .child(div().flex_1().text_sm().text_color(muted()).child(v)),
                );
            }
        }
    }
    div()
        .absolute()
        .inset_0()
        .occlude() // nothing behind the popup may react to the mouse
        .bg(scrim())
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .w(px(width))
                .max_h(px(640.))
                .p_6()
                .rounded(px(16.))
                .bg(popover())
                .border_1()
                .border_color(border())
                .shadow_lg()
                .flex()
                .flex_col()
                .gap_4()
                .child(popup_header(
                    width,
                    popup_close("pc-info", cx, |this, _w, cx| {
                        this.info_dialog = None;
                        cx.notify();
                    }),
                    None,
                    title,
                ))
                .child(
                    div()
                        .id("info-scroll")
                        .flex_1()
                        .overflow_y_scroll()
                        .child(body),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted())
                                .child("Press Esc or Enter to close"),
                        )
                        .child(toolbar_button_dyn(
                            "info-close".into(),
                            "Close",
                            true,
                            cx.listener(|this, _e, _w, cx| {
                                this.info_dialog = None;
                                cx.notify();
                            }),
                        )),
                ),
        )
}

// ============================================================================
// Password dialog
// ============================================================================

fn password_dialog(
    profile_name: String,
    password_input: Entity<TextInput>,
    error: Option<String>,
    save_choice: Option<bool>,
    vault_exists: bool,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    let password_empty = password_input.read(cx).value().is_empty();

    div()
        .absolute()
        .inset_0()
        .occlude() // nothing behind the popup may react to the mouse
        .bg(scrim())
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .w(px(440.))
                .p_6()
                .rounded(px(16.))
                .bg(panel())
                .border_1()
                .border_color(border())
                .shadow_lg()
                .flex()
                .flex_col()
                .gap_4()
                .child(popup_header(
                    440.,
                    popup_close("pc-password", cx, |this, w, cx| this.cancel_password_dialog(w, cx)),
                    None,
                    "Connect",
                ))
                .child(
                    div()
                        .text_sm()
                        .text_color(muted())
                        .child(format!("Enter the password for {profile_name}.")),
                )
                .child(
                    div()
                        .p_3()
                        .rounded(px(8.))
                        .border_2()
                        .border_color(accent())
                        .bg(input_bg())
                        .line_height(px(24.))
                        .child(password_input),
                )
                .when_some(error, |element, error| {
                    element.child(div().text_sm().text_color(danger()).child(error))
                })
                .child(match save_choice {
                    Some(on) => div()
                        .id("save-pw")
                        .flex()
                        .items_center()
                        .gap_2()
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _e, _w, cx| {
                            this.save_pw = !this.save_pw;
                            cx.notify();
                        }))
                        .child(
                            div()
                                .size(px(18.))
                                .rounded(px(5.))
                                .border_1()
                                .border_color(if on { accent() } else { hover() })
                                .bg(if on { accent() } else { input_bg() })
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(if on { ico("check", 12., on_accent()).into_any_element() } else { div().into_any_element() }),
                        )
                        .child(div().text_sm().child("Save this password in the vault (encrypted)"))
                        .into_any_element(),
                    None => div()
                        .text_xs()
                        .text_color(muted())
                        .child(if vault_exists {
                            "The password vault is locked. Unlock it in Preferences to save passwords."
                        } else {
                            "Tip: set up the password vault in Preferences to save passwords securely."
                        })
                        .into_any_element(),
                })
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap_2()
                        .child(dialog_button("Cancel", false, cx))
                        .child(dialog_button("Connect", !password_empty, cx)),
                ),
        )
}

// ============================================================================
// Connection editor dialog
// ============================================================================

fn field_row(label: &'static str, input: Entity<TextInput>) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap_3()
        .child(div().w(px(120.)).text_sm().text_color(muted()).child(label))
        .child(
            div()
                .flex_1()
                .p_2()
                .rounded(px(8.))
                .bg(input_bg())
                .child(input),
        )
}

fn checkbox_row(
    id: &'static str,
    label: &'static str,
    checked: bool,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_2()
        .cursor_pointer()
        .on_click(cx.listener(move |this, _event, _window, cx| {
            this.toggle_editor_flag(id, cx);
        }))
        .child(
            div()
                .w(px(18.))
                .h(px(18.))
                .rounded(px(5.))
                .border_1()
                .border_color(if checked { accent() } else { hover() })
                .bg(if checked { accent() } else { input_bg() })
                .flex()
                .items_center()
                .justify_center()
                .text_xs()
                .text_color(on_accent())
                .child(if checked { "✓" } else { "" }),
        )
        .child(div().text_sm().child(label))
}

/// Segmented control: LAN / Balanced / Slow network.
fn speed_row(current: Speed, cx: &mut Context<NexDeskApp>) -> impl IntoElement {
    let seg =
        |id: &'static str, label: &'static str, which: Speed, cx: &mut Context<NexDeskApp>| {
            let on = current == which;
            div()
                .id(id)
                .px_4()
                .h(px(30.))
                .flex()
                .items_center()
                .text_sm()
                .rounded(px(7.))
                .bg(if on { accent() } else { panel_2() })
                .text_color(if on { on_accent() } else { text() })
                .cursor_pointer()
                .when(!on, |d| d.hover(|s| s.bg(hover())))
                .on_click(cx.listener(move |this, _e, _w, cx| this.toggle_editor_flag(id, cx)))
                .child(label)
        };
    div()
        .flex()
        .items_center()
        .gap_3()
        .child(
            div()
                .w(px(120.))
                .text_sm()
                .text_color(muted())
                .child("Connection speed"),
        )
        .child(
            div()
                .flex()
                .gap_1()
                .child(seg("speed-lan", "LAN", Speed::Lan, cx))
                .child(seg("speed-balanced", "Balanced", Speed::Balanced, cx))
                .child(seg("speed-slow", "Slow network", Speed::Slow, cx)),
        )
}

fn editor_dialog(ed: &Editor, cx: &mut Context<NexDeskApp>) -> impl IntoElement {
    let title = if ed.original.is_some() {
        "Edit connection"
    } else {
        "New connection"
    };

    div()
        .absolute()
        .inset_0()
        .occlude() // nothing behind the popup may react to the mouse
        .bg(scrim())
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .w(px(580.))
                .p_6()
                .rounded(px(16.))
                .bg(panel())
                .border_1()
                .border_color(border())
                .shadow_lg()
                .flex()
                .flex_col()
                .gap_3()
                .child(popup_header(
                    580.,
                    popup_close("pc-editor", cx, |this, _w, cx| this.cancel_editor(cx)),
                    None,
                    title,
                ))
                .child(field_row("Computer", ed.host.clone()))
                .child(field_row("User name", ed.user.clone()))
                .child(field_row("Domain", ed.domain.clone()))
                .child(field_row("Display name", ed.name.clone()))
                .child(field_row("Before connect", ed.pre_cmd.clone()))
                .child(field_row("After disconnect", ed.post_cmd.clone()))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .w(px(120.))
                                .text_sm()
                                .text_color(muted())
                                .child("Desktop size"),
                        )
                        .child(
                            div()
                                .w(px(110.))
                                .p_2()
                                .rounded(px(8.))
                                .bg(input_bg())
                                .child(ed.width.clone()),
                        )
                        .child(div().text_color(muted()).child("×"))
                        .child(
                            div()
                                .w(px(110.))
                                .p_2()
                                .rounded(px(8.))
                                .bg(input_bg())
                                .child(ed.height.clone()),
                        ),
                )
                .child(speed_row(ed.speed, cx))
                .child(
                    div()
                        .mt_1()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(checkbox_row(
                            "clipboard",
                            "Redirect clipboard",
                            ed.clipboard,
                            cx,
                        ))
                        .child(checkbox_row(
                            "fullscreen",
                            "Start in full screen",
                            ed.fullscreen,
                            cx,
                        )),
                )
                .when_some(ed.error.clone(), |element, error| {
                    element.child(div().text_sm().text_color(danger()).child(error))
                })
                .child(
                    div()
                        .mt_2()
                        .flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            div()
                                .id("editor-cancel")
                                .px_4()
                                .py_2()
                                .rounded(px(8.))
                                .bg(panel_2())
                                .hover(|s| s.bg(hover()))
                                .text_color(text())
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _event, _window, cx| {
                                    this.cancel_editor(cx);
                                }))
                                .child("Cancel"),
                        )
                        .child(
                            div()
                                .id("editor-save")
                                .px_4()
                                .py_2()
                                .rounded(px(8.))
                                .bg(accent())
                                .hover(|s| s.bg(accent_hover()))
                                .text_color(on_accent())
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _event, _window, cx| {
                                    this.save_editor(cx);
                                }))
                                .child("Save"),
                        ),
                ),
        )
}

// ============================================================================
// Password input state
// ============================================================================

/// Single-line text input. `masked` renders bullets (password fields).
pub struct TextInput {
    pub focus_handle: FocusHandle,

    masked: bool,
    placeholder: SharedString,

    content: String,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,

    last_layout: Option<ShapedLine>,
    last_bounds: Option<Bounds<Pixels>>,
}

impl TextInput {
    pub fn new(cx: &mut Context<Self>, masked: bool, placeholder: &'static str) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            masked,
            placeholder: SharedString::from(placeholder),
            content: String::new(),
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            last_layout: None,
            last_bounds: None,
        }
    }

    pub fn value(&self) -> String {
        self.content.clone()
    }

    pub fn set_value(&mut self, value: &str, cx: &mut Context<Self>) {
        self.content = value.replace(['\n', '\r'], " ");
        let end = self.content.len();
        self.selected_range = end..end;
        self.selection_reversed = false;
        self.marked_range = None;
        cx.notify();
    }

    pub fn reset(&mut self, cx: &mut Context<Self>) {
        self.content.clear();
        self.selected_range = 0..0;
        self.selection_reversed = false;
        self.marked_range = None;
        self.last_layout = None;
        self.last_bounds = None;

        cx.notify();
    }

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.content[..offset]
            .char_indices()
            .next_back()
            .map(|(index, _)| index)
            .unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.content[offset..]
            .char_indices()
            .nth(1)
            .map(|(index, _)| offset + index)
            .unwrap_or(self.content.len())
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        let offset = offset.min(self.content.len());

        self.selected_range = offset..offset;
        self.selection_reversed = false;

        cx.notify();
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        let offset = offset.min(self.content.len());
        // The end of the selection that stays put while the other end moves.
        let anchor = if self.selection_reversed {
            self.selected_range.end
        } else {
            self.selected_range.start
        };

        if offset < anchor {
            self.selected_range = offset..anchor;
            self.selection_reversed = true;
        } else {
            self.selected_range = anchor..offset;
            self.selection_reversed = false;
        }

        cx.notify();
    }

    fn prev_word(&self, offset: usize) -> usize {
        word_back(&self.content, offset)
    }

    fn next_word(&self, offset: usize) -> usize {
        word_fwd(&self.content, offset)
    }

    fn select_home(&mut self, _a: &InputSelectHome, _w: &mut Window, cx: &mut Context<Self>) {
        self.select_to(0, cx);
    }

    fn select_end(&mut self, _a: &InputSelectEnd, _w: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.content.len(), cx);
    }

    fn word_left(&mut self, _a: &InputWordLeft, _w: &mut Window, cx: &mut Context<Self>) {
        let to = self.prev_word(if self.selected_range.is_empty() {
            self.cursor_offset()
        } else {
            self.selected_range.start
        });
        self.move_to(to, cx);
    }

    fn word_right(&mut self, _a: &InputWordRight, _w: &mut Window, cx: &mut Context<Self>) {
        let to = self.next_word(if self.selected_range.is_empty() {
            self.cursor_offset()
        } else {
            self.selected_range.end
        });
        self.move_to(to, cx);
    }

    fn select_word_left(
        &mut self,
        _a: &InputSelectWordLeft,
        _w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_to(self.prev_word(self.cursor_offset()), cx);
    }

    fn select_word_right(
        &mut self,
        _a: &InputSelectWordRight,
        _w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_to(self.next_word(self.cursor_offset()), cx);
    }

    fn delete_word_back(
        &mut self,
        _a: &InputDeleteWordBack,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selected_range.is_empty() {
            let c = self.cursor_offset();
            if c == 0 {
                window.play_system_bell();
                return;
            }
            self.selected_range = self.prev_word(c)..c;
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn delete_word_forward(
        &mut self,
        _a: &InputDeleteWordForward,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selected_range.is_empty() {
            let c = self.cursor_offset();
            if c >= self.content.len() {
                window.play_system_bell();
                return;
            }
            self.selected_range = c..self.next_word(c);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn submit(&mut self, _a: &InputSubmit, _w: &mut Window, cx: &mut Context<Self>) {
        cx.emit(TextInputEvent::Submit);
    }

    fn left(&mut self, _action: &InputLeft, _window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.previous_boundary(self.cursor_offset()), cx);
        } else {
            self.move_to(self.selected_range.start, cx);
        }
    }

    fn right(&mut self, _action: &InputRight, _window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.move_to(self.next_boundary(self.cursor_offset()), cx);
        } else {
            self.move_to(self.selected_range.end, cx);
        }
    }

    fn select_left(
        &mut self,
        _action: &InputSelectLeft,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_to(self.previous_boundary(self.cursor_offset()), cx);
    }

    fn select_right(
        &mut self,
        _action: &InputSelectRight,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_to(self.next_boundary(self.cursor_offset()), cx);
    }

    fn select_all(
        &mut self,
        _action: &InputSelectAll,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected_range = 0..self.content.len();
        self.selection_reversed = false;

        cx.notify();
    }

    fn home(&mut self, _action: &InputHome, _window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx);
    }

    fn end(&mut self, _action: &InputEnd, _window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.content.len(), cx);
    }

    fn backspace(&mut self, _action: &InputBackspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let cursor = self.cursor_offset();

            if cursor == 0 {
                window.play_system_bell();
                return;
            }

            let previous = self.previous_boundary(cursor);
            self.selected_range = previous..cursor;
        }

        self.replace_text_in_range(None, "", window, cx);
    }

    fn delete(&mut self, _action: &InputDelete, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            let cursor = self.cursor_offset();

            if cursor >= self.content.len() {
                window.play_system_bell();
                return;
            }

            let next = self.next_boundary(cursor);
            self.selected_range = cursor..next;
        }

        self.replace_text_in_range(None, "", window, cx);
    }

    fn paste(&mut self, _action: &InputPaste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.replace_text_in_range(None, &text.replace('\n', ""), window, cx);
        }
    }

    fn copy(&mut self, _action: &InputCopy, _window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            return;
        }

        let text = self.content[self.selected_range.clone()].to_string();

        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }

    fn cut(&mut self, _action: &InputCut, window: &mut Window, cx: &mut Context<Self>) {
        self.copy(&InputCopy, window, cx);

        self.replace_text_in_range(None, "", window, cx);
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut utf8_offset = 0;
        let mut utf16_count = 0;

        for ch in self.content.chars() {
            if utf16_count >= offset {
                break;
            }

            utf16_count += ch.len_utf16();
            utf8_offset += ch.len_utf8();
        }

        utf8_offset
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        let mut utf16_offset = 0;
        let mut utf8_count = 0;

        for ch in self.content.chars() {
            if utf8_count >= offset {
                break;
            }

            utf8_count += ch.len_utf8();
            utf16_offset += ch.len_utf16();
        }

        utf16_offset
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range.start)..self.offset_from_utf16(range.end)
    }
}

// ============================================================================
// GPUI text input handler
// ============================================================================

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);

        actual_range.replace(self.range_to_utf16(&range));

        Some(self.content[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked_range
            .as_ref()
            .map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        self.marked_range = None;
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|range| self.range_from_utf16(range))
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.selected_range.clone());

        self.content = format!(
            "{}{}{}",
            &self.content[..range.start],
            new_text,
            &self.content[range.end..],
        );

        let end = range.start + new_text.len();

        self.selected_range = end..end;
        self.selection_reversed = false;
        self.marked_range = None;

        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|range| self.range_from_utf16(range))
            .or_else(|| self.marked_range.clone())
            .unwrap_or_else(|| self.selected_range.clone());

        self.content = format!(
            "{}{}{}",
            &self.content[..range.start],
            new_text,
            &self.content[range.end..],
        );

        if new_text.is_empty() {
            self.marked_range = None;
        } else {
            self.marked_range = Some(range.start..range.start + new_text.len());
        }

        self.selected_range = new_selected_range_utf16
            .as_ref()
            .map(|range| self.range_from_utf16(range))
            .map(|range| range.start + range.start..range.end + range.start)
            .unwrap_or_else(|| range.start + new_text.len()..range.start + new_text.len());

        self.selection_reversed = false;

        let _ = window;

        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let last_layout = self.last_layout.as_ref()?;

        let range = self.range_from_utf16(&range_utf16);

        Some(Bounds::from_corners(
            Point::new(
                bounds.left() + last_layout.x_for_index(range.start),
                bounds.top(),
            ),
            Point::new(
                bounds.left() + last_layout.x_for_index(range.end),
                bounds.bottom(),
            ),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let line_point = self.last_bounds?.localize(&point)?;

        let last_layout = self.last_layout.as_ref()?;

        let utf8_index = last_layout.index_for_x(point.x - line_point.x)?;

        Some(self.offset_to_utf16(utf8_index))
    }
}

// ============================================================================
// Password input element
// ============================================================================

struct TextInputElement {
    input: Entity<TextInput>,
}

struct TextInputPrepaintState {
    line: Option<ShapedLine>,
    cursor: Option<PaintQuad>,
    selection: Option<PaintQuad>,
}

impl IntoElement for TextInputElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for TextInputElement {
    type RequestLayoutState = ();
    type PrepaintState = TextInputPrepaintState;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();

        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();

        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let input = self.input.read(cx);

        let content = input.content.clone();

        let masked = input.masked;
        let display_text = if content.is_empty() {
            input.placeholder.clone()
        } else if masked {
            SharedString::from("•".repeat(content.chars().count()))
        } else {
            SharedString::from(content.clone())
        };
        // Byte offset in `content` -> byte offset in the displayed string. Bullets are 3 bytes
        // each, so masked fields need the char-count mapping (otherwise the caret drifts left).
        let to_display = |offset: usize| -> usize {
            let offset = offset.min(content.len());
            if masked && !content.is_empty() {
                content[..offset].chars().count() * '•'.len_utf8()
            } else if content.is_empty() {
                0
            } else {
                offset
            }
        };

        let selected_range = input.selected_range.clone();

        let cursor = input.cursor_offset();

        let style = window.text_style();

        let text_color = if content.is_empty() {
            muted().into()
        } else {
            text().into()
        };

        let run = TextRun {
            len: display_text.len(),
            font: style.font(),
            color: text_color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };

        let font_size = style.font_size.to_pixels(window.rem_size());

        let line = window
            .text_system()
            .shape_line(display_text, font_size, &[run], None);

        let cursor_pos = line.x_for_index(to_display(cursor));

        let (selection, cursor) = if selected_range.is_empty() {
            (
                None,
                Some(fill(
                    Bounds::new(
                        Point::new(bounds.left() + cursor_pos, bounds.top()),
                        size(px(2.), bounds.bottom() - bounds.top()),
                    ),
                    accent(),
                )),
            )
        } else {
            (
                Some(fill(
                    Bounds::from_corners(
                        Point::new(
                            bounds.left() + line.x_for_index(to_display(selected_range.start)),
                            bounds.top(),
                        ),
                        Point::new(
                            bounds.left() + line.x_for_index(to_display(selected_range.end)),
                            bounds.bottom(),
                        ),
                    ),
                    rgba(0x335aa9ff),
                )),
                None,
            )
        };

        TextInputPrepaintState {
            line: Some(line),
            cursor,
            selection,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.input.read(cx).focus_handle.clone();

        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );

        if let Some(selection) = prepaint.selection.take() {
            window.paint_quad(selection);
        }

        let line = prepaint.line.take().unwrap();

        line.paint(
            bounds.origin,
            window.line_height(),
            gpui::TextAlign::Left,
            None,
            window,
            cx,
        )
        .unwrap();

        if focus_handle.is_focused(window) {
            if let Some(cursor) = prepaint.cursor.take() {
                window.paint_quad(cursor);
            }
        }

        self.input.update(cx, |input, _cx| {
            input.last_layout = Some(line);
            input.last_bounds = Some(bounds);
        });
    }
}

// ============================================================================
// Render TextInput
// ============================================================================

impl Render for TextInput {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .key_context("NexDeskTextInput")
            .track_focus(&self.focus_handle)
            .cursor(CursorStyle::IBeam)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, window, cx| {
                    window.focus(&this.focus_handle, cx);
                }),
            )
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::select_home))
            .on_action(cx.listener(Self::select_end))
            .on_action(cx.listener(Self::word_left))
            .on_action(cx.listener(Self::word_right))
            .on_action(cx.listener(Self::select_word_left))
            .on_action(cx.listener(Self::select_word_right))
            .on_action(cx.listener(Self::delete_word_back))
            .on_action(cx.listener(Self::delete_word_forward))
            .on_action(cx.listener(Self::submit))
            .line_height(px(24.))
            .text_size(px(15.))
            .child(
                div()
                    .h(px(24.))
                    .w_full()
                    .child(TextInputElement { input: cx.entity() }),
            )
    }
}

/// Small pill button for toolbar actions.
pub fn toolbar_button(
    label: &'static str,
    enabled: bool,
    destructive: bool,
    action: fn(&mut NexDeskApp, &mut Window, &mut Context<NexDeskApp>),
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    div()
        .id(SharedString::from(format!("toolbar-{label}")))
        .px_4()
        .h(px(34.))
        .flex()
        .items_center()
        .rounded(px(8.))
        .text_sm()
        .bg(panel_2())
        .text_color(if !enabled {
            muted()
        } else if destructive {
            danger()
        } else {
            text()
        })
        .when(enabled, |element| {
            element
                .cursor_pointer()
                .hover(|s| s.bg(hover()))
                .on_click(cx.listener(move |this, _event, window, cx| {
                    action(this, window, cx);
                }))
        })
        .child(label)
}

/// Primary accent button (e.g. "Connect").
pub fn action_button(
    label: &'static str,
    enabled: bool,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    div()
        .id(SharedString::from(format!("action-{label}")))
        .px_5()
        .h(px(34.))
        .flex()
        .items_center()
        .rounded(px(8.))
        .text_sm()
        .font_weight(FontWeight::SEMIBOLD)
        .bg(if enabled { accent() } else { panel_2() })
        .text_color(if enabled { on_accent() } else { muted() })
        .when(enabled, |element| {
            element
                .cursor_pointer()
                .hover(|s| s.bg(accent_hover()))
                .on_click(cx.listener(|this, _event, window, cx| {
                    this.open_password_dialog(window, cx);
                }))
        })
        .child(label)
}

/// Dialog button for password/vault dialogs.
fn dialog_button(
    label: &'static str,
    primary: bool,
    cx: &mut Context<NexDeskApp>,
) -> impl IntoElement {
    div()
        .id(SharedString::from(format!("dialog-{label}")))
        .px_5()
        .h(px(36.))
        .flex()
        .items_center()
        .rounded(px(8.))
        .bg(if primary { accent() } else { panel_2() })
        .text_color(if primary { on_accent() } else { text() })
        .cursor_pointer()
        .hover(|s| s.bg(if primary { accent_hover() } else { hover() }))
        .when(primary || label == "Cancel", |element| {
            element.on_click(cx.listener(move |this, _event, window, cx| match label {
                "Cancel" => {
                    this.cancel_password_dialog(window, cx);
                }
                "Connect" => {
                    this.connect_selected(window, cx);
                }
                _ => {}
            }))
        })
        .child(label)
}

// ============================================================================
// Run
// ============================================================================

/// Open the manager. With `connect`, the saved connection of that name is selected and its
/// password prompt shown; when a manager is already running, it is asked to do that instead and
/// this process ends.
pub fn run(engine_path: std::path::PathBuf, connect: Option<String>) {
    #[cfg(unix)]
    if let Some(name) = connect.as_deref() {
        if crate::instance::send(&format!("connect {name}")) {
            return;
        }
    }

    // Lets the session window's "+" button bring this window to the front.
    #[cfg(unix)]
    let owns_focus_socket = crate::instance::listen();
    application()
        .with_assets(crate::assets::Assets)
        .run(move |cx: &mut App| {
            cx.bind_keys([
                KeyBinding::new("backspace", InputBackspace, Some("NexDeskTextInput")),
                KeyBinding::new("delete", InputDelete, Some("NexDeskTextInput")),
                KeyBinding::new("left", InputLeft, Some("NexDeskTextInput")),
                KeyBinding::new("right", InputRight, Some("NexDeskTextInput")),
                KeyBinding::new("shift-left", InputSelectLeft, Some("NexDeskTextInput")),
                KeyBinding::new("shift-right", InputSelectRight, Some("NexDeskTextInput")),
                KeyBinding::new("cmd-a", InputSelectAll, Some("NexDeskTextInput")),
                KeyBinding::new("ctrl-a", InputSelectAll, Some("NexDeskTextInput")),
                KeyBinding::new("cmd-v", InputPaste, Some("NexDeskTextInput")),
                KeyBinding::new("ctrl-v", InputPaste, Some("NexDeskTextInput")),
                KeyBinding::new("cmd-c", InputCopy, Some("NexDeskTextInput")),
                KeyBinding::new("ctrl-c", InputCopy, Some("NexDeskTextInput")),
                KeyBinding::new("cmd-x", InputCut, Some("NexDeskTextInput")),
                KeyBinding::new("ctrl-x", InputCut, Some("NexDeskTextInput")),
                KeyBinding::new("home", InputHome, Some("NexDeskTextInput")),
                KeyBinding::new("end", InputEnd, Some("NexDeskTextInput")),
                KeyBinding::new("shift-home", InputSelectHome, Some("NexDeskTextInput")),
                KeyBinding::new("shift-end", InputSelectEnd, Some("NexDeskTextInput")),
                KeyBinding::new("ctrl-left", InputWordLeft, Some("NexDeskTextInput")),
                KeyBinding::new("ctrl-right", InputWordRight, Some("NexDeskTextInput")),
                KeyBinding::new("alt-left", InputWordLeft, Some("NexDeskTextInput")),
                KeyBinding::new("alt-right", InputWordRight, Some("NexDeskTextInput")),
                KeyBinding::new(
                    "ctrl-shift-left",
                    InputSelectWordLeft,
                    Some("NexDeskTextInput"),
                ),
                KeyBinding::new(
                    "ctrl-shift-right",
                    InputSelectWordRight,
                    Some("NexDeskTextInput"),
                ),
                KeyBinding::new(
                    "alt-shift-left",
                    InputSelectWordLeft,
                    Some("NexDeskTextInput"),
                ),
                KeyBinding::new(
                    "alt-shift-right",
                    InputSelectWordRight,
                    Some("NexDeskTextInput"),
                ),
                KeyBinding::new(
                    "ctrl-backspace",
                    InputDeleteWordBack,
                    Some("NexDeskTextInput"),
                ),
                KeyBinding::new(
                    "alt-backspace",
                    InputDeleteWordBack,
                    Some("NexDeskTextInput"),
                ),
                KeyBinding::new(
                    "ctrl-delete",
                    InputDeleteWordForward,
                    Some("NexDeskTextInput"),
                ),
                KeyBinding::new("ctrl-home", InputHome, Some("NexDeskTextInput")),
                KeyBinding::new("ctrl-end", InputEnd, Some("NexDeskTextInput")),
                KeyBinding::new("up", InputHome, Some("NexDeskTextInput")),
                KeyBinding::new("down", InputEnd, Some("NexDeskTextInput")),
                KeyBinding::new("shift-up", InputSelectHome, Some("NexDeskTextInput")),
                KeyBinding::new("shift-down", InputSelectEnd, Some("NexDeskTextInput")),
                KeyBinding::new("enter", InputSubmit, Some("NexDeskTextInput")),
                KeyBinding::new("escape", AppEscape, None),
                KeyBinding::new("enter", AppConfirm, Some("NexDesk")),
            ]);

            let bounds = Bounds::centered(None, size(px(1120.), px(720.)), cx);

            let manager = cx
                .open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(bounds)),
                        titlebar: None,
                        window_decorations: Some(WindowDecorations::Client),
                        window_background: WindowBackgroundAppearance::Transparent,
                        window_min_size: Some(size(px(760.), px(480.))),
                        app_id: Some("nexdesk".into()),
                        ..Default::default()
                    },
                    |window, cx| cx.new(|cx| NexDeskApp::new(engine_path.clone(), window, cx)),
                )
                .expect("open NexDesk window");

            cx.activate(true);

            // `nexdesk --connect <name>` that started this manager.
            if let Some(name) = connect.as_deref() {
                let _ = manager.update(cx, |app, window, cx| {
                    app.connect_to_profile(name, window, cx);
                });
            }

            // Brings this window to the front when the session window's "+" asks, or a question needs an answer.
            #[cfg(unix)]
            cx.spawn(async move |cx| loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(300))
                    .await;
                if crate::instance::take_raise() {
                    cx.update(|cx| {
                        cx.activate(true);
                        for w in cx.windows() {
                            let _ = w.update(cx, |_, window, _| window.activate_window());
                        }
                    });
                }
                // `nexdesk --connect <name>` run while this manager is open.
                if let Some(name) = crate::instance::take_connect() {
                    cx.update(|cx| {
                        let _ = manager.update(cx, |app, window, cx| {
                            app.connect_to_profile(&name, window, cx);
                        });
                    });
                }
            })
            .detach();
        });
    #[cfg(unix)]
    if owns_focus_socket {
        crate::instance::cleanup();
    }
}

#[cfg(test)]
mod word_tests {
    use super::*;

    #[test]
    fn words_are_found_in_both_directions() {
        let t = "foo  bar.baz é";
        assert_eq!(word_fwd(t, 0), 3);
        assert_eq!(word_fwd(t, 3), 8);
        assert_eq!(word_fwd(t, 8), 9, "punctuation is its own word");
        assert_eq!(word_fwd(t, 9), 12);
        assert_eq!(word_fwd(t, 12), t.len());
        assert_eq!(word_fwd(t, t.len()), t.len());
        assert_eq!(word_back(t, t.len()), 13);
        assert_eq!(word_back(t, 13), 9);
        assert_eq!(word_back(t, 9), 8);
        assert_eq!(word_back(t, 8), 5);
        assert_eq!(word_back(t, 5), 0);
        assert_eq!(word_back(t, 0), 0);
        assert_eq!(word_back("   ", 3), 0);
    }
}
