//! Application root: state of the manager window and its navigation.
//! Feature code lives in the sibling modules (`vault`, `remote`, `editor`, `connect`, ...).

mod actions;
mod clients;
mod confirm;
mod connect;
mod dialogs;
mod editor;
mod logactions;
mod passwords;
mod probe;
mod quick;
mod remote;
mod render;
mod runtime;
mod secrets;
mod sorting;
mod text_input;
mod vault;

pub use confirm::{ConfirmAction, ConfirmDialog};
pub use logactions::{csv_line, entry_key, host_name};
pub use sorting::{sort_spec, BOOKS_SORT, CLIENTS_SORT, SESSIONS_SORT, VAULT_SORT};

pub use clients::ClientForm;
pub use probe::HostProbes;
pub use runtime::run;
pub use secrets::{CopyWhat, ItemEditor, CATEGORIES as SECRET_CATEGORIES};
pub use text_input::{TextInput, TextInputEvent};

use std::ops::Range;

use crate::{
    components::{
        ico, keys, modal_card, modal_overlay, page_header, popup_header, toolbar_button_dyn, Button,
    },
    navigation::{Navigation, Screen},
    screens::{
        books::{book_picker_view, books_view},
        clients::clients_view,
        connections::connection_view,
        devices::devices_view,
        logs::logs_view,
        remote::{remote_dialog, remote_view},
        sessions::session_view,
        settings::{settings_view, vault_dialog_view},
        vault::vault_view,
    },
    shell::{
        header::{header_view, popup_close, HeaderState},
        sidebar::{sidebar_view, Counts, SidebarState},
    },
    state::ManagerState,
    theme::*,
};
// Text-input types are used by every dialog; keep them in scope for the child modules.
use self::text_input::*;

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
    clients::Clients,
    credentials::Secret,
    logs::{self, Kind as LogKind, Level as LogLevel},
    profiles::{file_stem_for, Profile, Speed},
    settings::Settings,
    vault::{KdfParams, Vault, VaultError},
};

gpui::actions!(
    nexdesk_app,
    [
        AppEscape,
        AppConfirm,
        AppCommandPalette,
        AppTabNext,
        AppTabPrev,
        AppNewConnection,
        AppImport,
        AppQuickConnect
    ]
);

pub struct NexDeskApp {
    pub state: ManagerState,
    pub nav: Navigation,
    pub form: Profile,

    pub selected_profile: Option<usize>,

    pub password_dialog: bool,
    /// Quick-connect popover is open.
    pub(crate) quick_open: bool,
    pub(crate) quick_input: Entity<TextInput>,
    pub(crate) quick_error: Option<String>,
    /// Unsaved connection being started by quick connect (the password dialog uses it).
    pub(crate) quick_profile: Option<Profile>,
    pub password_input: Entity<TextInput>,
    pub password_error: Option<String>,

    /// Open "New / Edit connection" dialog, if any.
    pub editor: Option<Editor>,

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
    /// The sidebar's "Folders" section is expanded.
    pub tree_open: bool,
    /// Folders (address book names, or "Other") open in the sidebar tree.
    pub folders_open: std::collections::HashSet<String>,
    /// Sidebar entry under the pointer while collapsed; drives the hover label.
    pub sidebar_hover: Option<SharedString>,
    /// Sort and row selection of every data table.
    pub tables: crate::components::table::Tables,
    /// When the window was last resized and the new size is not on disk yet.
    window_resized_at: Option<std::time::Instant>,
    /// Live stats and preview per running session, keyed by connection name (Sessions screen).
    pub(crate) session_live: std::collections::HashMap<
        String,
        (
            nexdesk_core::live::LiveStats,
            Option<std::sync::Arc<gpui::RenderImage>>,
        ),
    >,
    /// The status bar says this session "is connecting"; replaced once it shows a picture or
    /// ends.
    pub(crate) connecting_status: Option<u64>,
    /// Security the open sessions negotiated, for the status bar (`None`: no session).
    pub(crate) link_security: Option<crate::shell::statusbar::LinkSecurity>,
    /// Session card whose preview is under the pointer ("Resume Live Desktop").
    pub(crate) session_hover: Option<u64>,
    /// Last mouse or keyboard input in this window, for the vault idle auto-lock.
    pub(crate) last_activity: std::time::Instant,
    pub log_entries: Vec<logs::Entry>,
    conn_log: Vec<logs::Entry>,
    pub probes: HostProbes,
    log_loaded: Option<std::time::Instant>,
    /// Size and time of the log files last read; unchanged files are not read again.
    log_stamp: Option<Vec<Option<(u64, std::time::SystemTime)>>>,
    pub books: AddressBooks,
    pub book_sel: Option<usize>,
    /// Address Books "New Entry": picker of saved connections to add to the selected directory.
    pub book_picker: bool,
    pub book_input: Entity<TextInput>,

    // custom clients
    pub clients: Clients,
    pub client_form: Option<ClientForm>,
    pub client_filter: usize,

    pub prefs: Settings,
    pub menu_open: bool,
    pub user_menu_open: bool,
    pub command_palette: bool,
    pub palette_input: Entity<TextInput>,
    pub card_menu: Option<usize>,
    /// Where a right click opened the card menu (None: under the ⋮ button).
    pub card_menu_at: Option<gpui::Point<gpui::Pixels>>,
    /// Connection card under the pointer (shows its Connect button).
    pub card_hover: Option<usize>,
    pub conn_filter: usize,
    pub vault_filter: usize,
    /// Vault cards whose password is shown in clear text (`c:<connection>` / `i:<id>`).
    pub vault_revealed: std::collections::HashSet<String>,
    pub item_editor: Option<ItemEditor>,
    /// A copied secret and when to remove it from the clipboard.
    clipboard_clear: Option<(std::time::Instant, String)>,
    pub log_filter: usize,
    pub console_input: Entity<TextInput>,
    info_dialog: Option<InfoDialog>,
    /// Alert asking to confirm a destructive action (delete connections, remove a client).
    pub confirm_dialog: Option<ConfirmDialog>,

    // password vault
    vault: Option<Vault>,
    /// Desktop keyring, when connection passwords are saved there (Settings).
    pub(crate) keyring: Option<crate::keyring::Keyring>,
    /// First start: ask where connection passwords should be saved.
    pub(crate) store_wizard: bool,
    /// Header sort menu is open.
    pub(crate) sort_menu_open: bool,
    /// Pre-connection security check: (connection name, address, findings once done).
    pub(crate) sec_check: Option<(String, String, Option<Vec<SecFinding>>)>,
    vault_dialog: Option<VaultDlg>,
    vault_pw1: Entity<TextInput>,
    vault_pw2: Entity<TextInput>,
    vault_rec: Entity<TextInput>,
    /// The vault dialog shows its secret fields in clear text.
    vault_reveal: bool,
    vault_error: Option<String>,
    /// Recovery key to display once after creating the vault.
    vault_new_key: Option<String>,
    /// Groups of the new recovery key asked for by [`VaultDlg::VerifyRecoveryKey`].
    vault_verify: [usize; 3],
    save_pw: bool,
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
    /// Saved connections that were open when NexDesk was last cut off (reboot, logout, crash).
    pub resume_offer: Vec<String>,
    /// Scam shield, for the question above: times this viewer was allowed before, came by relay,
    /// and when the question appeared (Allow waits a few seconds for a stranger).
    agent_risk: Option<(u32, bool)>,
    /// The asking viewer's name when it is a saved helper.
    agent_helper: Option<String>,
    /// The connected viewer's name when it is a saved helper.
    session_helper: Option<String>,
    /// "Help me" dialog open: the code to read out to a helper.
    pub help_open: bool,
    /// Name typed for "Save as helper" on the bar shown while someone is connected.
    pub helper_name: Entity<TextInput>,
    agent_request_at: Option<std::time::Instant>,
    /// The viewer controlling this computer right now.
    agent_session: Option<String>,
    /// The connected viewer wants to send files: (count, bytes, first name).
    files_request: Option<(u32, u64, String)>,
    chat_log: Vec<(bool, String)>,
    chat_input: Entity<TextInput>,
    pub share_view_only: bool,
    pub share_clipboard: bool,
    /// Show the relay server and sharing options on the Remote Control page.
    pub remote_adv: bool,
    /// Remote Control: chosen connection type (index into `screens::remote::MODES`).
    pub remote_mode: usize,
    pub remote_mode_open: bool,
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
    /// Type back three groups of the new recovery key, so it was really written down.
    VerifyRecoveryKey,
}

/// One line of the security check: (level "OK" / "WARN" / "BAD" / "INFO", title, detail).
pub type SecFinding = (String, String, String);

/// What the Preferences page needs to know about the vault.
#[derive(Clone, Copy)]
pub struct VaultStatus {
    pub exists: bool,
    pub unlocked: bool,
    pub count: usize,
    /// Idle minutes before the vault locks itself (0 = never).
    pub autolock_min: u32,
    /// Lock when the desktop's screen locks.
    pub lock_on_screen_lock: bool,
    /// Where connection passwords are saved.
    pub store: nexdesk_core::settings::PasswordStore,
    /// Keyring in use: (loaded, passwords in it, last access failed).
    pub keyring: Option<(bool, usize, bool)>,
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
    multimon: bool,
    dynamic_resize: bool,
    require_nla: bool,
    zero_trust: bool,
    speed: Speed,
    /// Bits per pixel (0 = by quality preset).
    color_depth: u8,
    /// Frame-rate limit (0 = none).
    max_fps: u8,
    /// Sharp text or smooth motion.
    optimize: nexdesk_core::profiles::Optimize,
    /// Where the remote sound plays.
    audio: nexdesk_core::profiles::Audio,
    /// SSH jump host `[user@]host[:port]`.
    ssh: Entity<TextInput>,
    /// Network card address for Wake-on-LAN.
    mac: Entity<TextInput>,
    /// NetworkManager VPN (UUID) brought up first; empty = none.
    vpn: String,
    vpn_down_after: bool,
    /// VPNs known to NetworkManager when the dialog opened.
    vpns: Vec<nexdesk_core::vpn::Vpn>,
    open_dropdown: Option<&'static str>,
    advanced: bool,
    /// Address book the connection is filed under (`None` = no group).
    group: Option<String>,
    /// Group when the dialog opened, so only a real change touches the address books.
    group_initial: Option<String>,
    /// Keep (or offer to keep) this connection's password in the vault.
    save_password: bool,
    /// The vault was unlocked when the dialog opened; without it nothing can be stored.
    vault_unlocked: bool,
    /// Explains the "save password" switch for the current password store.
    store_hint: &'static str,
    /// What the administrator policy switches off (shown only; enforced by the session).
    policy: Vec<&'static str>,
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
        let vault_rec = cx.new(|cx| TextInput::new(cx, true, "XXXX-XXXX-XXXX-..."));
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
            quick_open: false,
            quick_input: make_input(cx, "administrator@172.31.203.37", ""),
            quick_error: None,
            quick_profile: None,
            password_input,
            password_error: None,
            editor: None,
            sidebar_collapsed: prefs.sidebar_collapsed,
            grid_view: prefs.grid_view,
            history: vec![Screen::Connections],
            hist_pos: 0,
            search_open: false,
            search_input,
            logs_open: true,
            tree_open: true,
            folders_open: Default::default(),
            sidebar_hover: None,
            tables: Default::default(),
            window_resized_at: None,
            session_live: Default::default(),
            link_security: None,
            connecting_status: None,
            session_hover: None,
            last_activity: std::time::Instant::now(),
            log_entries: Vec::new(),
            conn_log: Vec::new(),
            probes: HostProbes::new(),
            log_loaded: None,
            log_stamp: None,
            books: nexdesk_core::books::default_path()
                .map(|p| AddressBooks::load(&p))
                .unwrap_or_else(AddressBooks::in_memory),
            book_sel: None,
            book_picker: false,
            sort_menu_open: false,
            sec_check: None,
            keyring: (prefs.password_store == nexdesk_core::settings::PasswordStore::Keyring)
                .then(crate::keyring::Keyring::open),
            store_wizard: prefs.password_store == nexdesk_core::settings::PasswordStore::Ask
                && !Self::vault_exists(),
            book_input,
            clients: nexdesk_core::clients::default_path()
                .map(|p| Clients::load(&p))
                .unwrap_or_else(Clients::in_memory),
            client_form: None,
            client_filter: 0,
            prefs,
            menu_open: false,
            user_menu_open: false,
            command_palette: false,
            palette_input: make_input(cx, "Type a command or screen name...", ""),
            card_menu: None,
            card_menu_at: None,
            card_hover: None,
            conn_filter: 0,
            vault_filter: 0,
            vault_revealed: std::collections::HashSet::new(),
            item_editor: None,
            clipboard_clear: None,
            log_filter: 0,
            console_input: make_input(cx, "Type 'status', 'ping 10.1.30.7', or 'help'...", ""),
            info_dialog: None,
            confirm_dialog: None,
            vault: None,
            vault_dialog: None,
            vault_pw1,
            vault_pw2,
            vault_rec,
            vault_reveal: false,
            vault_error: None,
            vault_new_key: None,
            vault_verify: [0, 1, 2],
            save_pw: false,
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
            agent_risk: None,
            agent_helper: None,
            session_helper: None,
            help_open: false,
            helper_name: make_input(cx, "Name, e.g. Dad", ""),
            agent_request_at: None,
            agent_session: None,
            files_request: None,
            chat_log: Vec::new(),
            chat_input: make_input(cx, "Message to the person connected", ""),
            share_view_only: false,
            share_clipboard: true,
            remote_adv: false,
            remote_mode: 0,
            remote_mode_open: false,
            viewers: Vec::new(),
            root_focus: cx.focus_handle(),
            resume_offer: Vec::new(),
        };
        {
            let engine = me.state.sessions.engine_path();
            let names = nexdesk_core::resume::take_interrupted(|pid| {
                nexdesk_session::engine_alive(pid, &engine)
            });
            me.resume_offer = names
                .into_iter()
                .filter(|n| me.state.profiles.iter().any(|p| &p.name == n))
                .collect();
        }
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
        let q = me.quick_input.clone();
        cx.subscribe_in(&q, window, |this, _, _: &TextInputEvent, window, cx| {
            if this.quick_open {
                this.quick_connect(window, cx);
            }
        })
        .detach();
        // a new character clears the last complaint
        cx.observe(&q, |this, _, cx| {
            if this.quick_error.take().is_some() {
                cx.notify();
            }
        })
        .detach();
        cx.subscribe_in(&p, window, |this, _, _: &TextInputEvent, window, cx| {
            if this.password_dialog {
                this.connect_selected(window, cx);
            }
        })
        .detach();
        for v_inp in [
            me.vault_pw1.clone(),
            me.vault_pw2.clone(),
            me.vault_rec.clone(),
        ] {
            cx.subscribe_in(&v_inp, window, |this, _, _: &TextInputEvent, window, cx| {
                if this.vault_dialog.is_some() {
                    this.vault_submit(window, cx);
                }
            })
            .detach();
        }
        let bk_inp = me.book_input.clone();
        cx.subscribe(&bk_inp, |this, _, _: &TextInputEvent, cx| {
            let name = this.book_input.read(cx).value().to_string();
            match this.books.create(&name) {
                Ok(()) => {
                    this.book_sel = this
                        .books
                        .books
                        .iter()
                        .position(|b| b.name.eq_ignore_ascii_case(name.trim()));
                    this.book_input.update(cx, |i, cx| i.set_value("", cx));
                    this.state.status = format!("Created address book \"{}\"", name.trim());
                }
                Err(e) => this.state.status = e.to_string(),
            }
            cx.notify();
        })
        .detach();
        let con_inp = me.console_input.clone();
        cx.subscribe(&con_inp, |this, _, _: &TextInputEvent, cx| {
            this.run_console_command(cx);
        })
        .detach();
        let pal_inp = me.palette_input.clone();
        cx.subscribe_in(
            &pal_inp,
            window,
            |this, _, _: &TextInputEvent, window, cx| {
                if this.command_palette {
                    this.run_top_palette_command(window, cx);
                }
            },
        )
        .detach();

        // Remember the window size: noted on every resize, written a second later
        // (see `clock_tick`) and once more when the window closes.
        cx.observe_window_bounds(window, |this, window, _cx| {
            this.note_window_bounds(window);
        })
        .detach();
        let weak = cx.entity().downgrade();
        window.on_window_should_close(cx, move |_window, cx| {
            let _ = weak.update(cx, |this, _cx| this.save_window_size());
            true
        });
        me
    }

    /// Copy the window's size into the preferences; the file is written by `save_window_size`.
    fn note_window_bounds(&mut self, window: &Window) {
        let (b, maximized) = match window.window_bounds() {
            WindowBounds::Windowed(b) => (b, false),
            WindowBounds::Maximized(b) => (b, true),
            // A full-screen window keeps the size it had before.
            WindowBounds::Fullscreen(_) => return,
        };
        let (w, h) = (
            f32::from(b.size.width).round() as u32,
            f32::from(b.size.height).round() as u32,
        );
        if (w, h, maximized)
            != (
                self.prefs.window_width,
                self.prefs.window_height,
                self.prefs.window_maximized,
            )
        {
            self.prefs.window_width = w;
            self.prefs.window_height = h;
            self.prefs.window_maximized = maximized;
            self.window_resized_at = Some(std::time::Instant::now());
        }
    }

    /// Write a pending window size to the settings file.
    pub fn save_window_size(&mut self) {
        if self.window_resized_at.take().is_some() {
            if let Err(e) = self.prefs.save() {
                self.state.status = format!("Could not save window size: {e}");
            }
        }
    }

    /// Save the window size once resizing has settled for a second.
    pub(crate) fn save_window_size_if_settled(&mut self) {
        if self
            .window_resized_at
            .is_some_and(|t| t.elapsed() >= std::time::Duration::from_secs(1))
        {
            self.save_window_size();
        }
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

    /// Re-read the logs the current screen shows, skipping files that did not change.
    pub fn refresh_logs(&mut self) {
        self.log_loaded = Some(std::time::Instant::now());
        let kind = match self.nav.screen {
            Screen::Logs(k) => Some(k),
            _ => None,
        };
        let mut stamp = vec![logs::stamp(LogKind::Connection)];
        if let Some(k) = kind.filter(|k| *k != LogKind::Connection) {
            stamp.push(logs::stamp(k));
        }
        // The screen kind is part of the stamp so switching log pages always reloads.
        stamp.push(kind.map(|k| (k as u64, std::time::UNIX_EPOCH)));
        if self.log_stamp.as_ref() == Some(&stamp) {
            return;
        }
        self.log_stamp = Some(stamp);
        self.conn_log = logs::read_tail(LogKind::Connection, 2000);
        if let Some(kind) = kind {
            self.log_entries = if kind == LogKind::Connection {
                self.conn_log.clone()
            } else {
                logs::read_tail(kind, 2000)
            };
        }
    }

    // ------------------------------------------------------------------
    // Navigation (back / forward like a file manager)
    // ------------------------------------------------------------------

    pub fn navigate(&mut self, screen: Screen, cx: &mut Context<Self>) {
        self.sort_menu_open = false;
        if self.nav.screen != screen {
            self.history.truncate(self.hist_pos + 1);
            self.history.push(screen);
            self.hist_pos = self.history.len() - 1;
            self.nav.screen = screen;
        }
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

    pub fn run_console_command(&mut self, cx: &mut Context<Self>) {
        let cmd = self.console_input.read(cx).value().to_string();
        self.console_input.update(cx, |i, cx| i.set_value("", cx));
        self.console_command(&cmd, cx);
    }

    pub fn toggle_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.command_palette = !self.command_palette;
        self.menu_open = false;
        self.user_menu_open = false;
        if self.command_palette {
            self.palette_input.update(cx, |i, cx| i.set_value("", cx));
            let fh = self.palette_input.read(cx).focus_handle.clone();
            window.focus(&fh, cx);
        } else {
            window.focus(&self.root_focus, cx);
        }
        cx.notify();
    }

    pub fn palette_items() -> &'static [(&'static str, &'static str, &'static str)] {
        &[
            ("nav-conn", "Go to Connections", "Screen"),
            ("nav-dev", "Go to Devices & Fleet", "Screen"),
            ("nav-rem", "Go to Remote Control", "Screen"),
            ("nav-book", "Go to Address Books", "Screen"),
            ("nav-cli", "Go to Custom Clients", "Screen"),
            ("nav-vault", "Go to Password Vault", "Screen"),
            ("nav-sess", "Go to Active Sessions", "Screen"),
            ("nav-log-c", "Go to Connection Audit Logs", "Logs"),
            ("nav-log-f", "Go to File Transfer Logs", "Logs"),
            ("nav-log-a", "Go to Security Alarms", "Logs"),
            ("nav-log-con", "Go to Diagnostic Console", "Logs"),
            ("nav-set", "Open Preferences / Settings", "Screen"),
            ("act-new", "New Connection", "⌘N"),
            ("act-quick", "Quick Connect (user@host)", "⌘L"),
            ("act-client", "Add Custom Client", "Action"),
            ("act-scan", "Scan Local Network for RDP", "Action"),
            ("act-vault", "Lock / Unlock Keychain Vault", "Action"),
            ("act-help", "Help me: show my code to a helper", "Action"),
        ]
    }

    pub fn execute_palette_item(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.command_palette = false;
        match id {
            "nav-conn" => self.navigate(Screen::Connections, cx),
            "nav-dev" => self.navigate(Screen::Devices, cx),
            "nav-rem" => self.navigate(Screen::Remote, cx),
            "nav-book" => self.navigate(Screen::AddressBooks, cx),
            "nav-cli" => self.navigate(Screen::Clients, cx),
            "nav-vault" => self.navigate(Screen::Vault, cx),
            "nav-sess" => self.navigate(Screen::Sessions, cx),
            "nav-log-c" => self.navigate(Screen::Logs(LogKind::Connection), cx),
            "nav-log-f" => self.navigate(Screen::Logs(LogKind::File), cx),
            "nav-log-a" => self.navigate(Screen::Logs(LogKind::Alarm), cx),
            "nav-log-con" => self.navigate(Screen::Logs(LogKind::Console), cx),
            "nav-set" => self.navigate(Screen::Settings, cx),
            "act-new" => self.open_editor_new(window, cx),
            "act-quick" => {
                self.quick_open = false;
                self.toggle_quick(window, cx)
            }
            "act-client" => self.open_client_dialog(window, cx),
            "act-scan" => {
                self.navigate(Screen::Devices, cx);
                self.scan = Some(nexdesk_core::discover::Scan::start());
            }
            "act-help" => self.help_me(cx),
            "act-vault" => {
                if self.vault.is_some() {
                    self.lock_vault(cx);
                } else {
                    self.open_vault_dialog(VaultDlg::Unlock, window, cx);
                }
            }
            _ => {}
        }
        cx.notify();
    }

    pub fn run_top_palette_command(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.palette_input.read(cx).value().trim().to_string();
        let q = typed.to_lowercase();
        let best = nexdesk_core::quick::rank(
            &q,
            self.state
                .profiles
                .iter()
                .map(|p| (p.name.as_str(), p.host.as_str())),
        )
        .first()
        .copied();
        if let Some(i) = best {
            self.command_palette = false;
            self.selected_profile = Some(i);
            self.state.selected = Some(i);
            self.open_password_dialog(window, cx);
            return;
        }
        if nexdesk_core::quick::looks_like_address(&typed) {
            self.command_palette = false;
            self.quick_connect_to(&typed, window, cx);
            return;
        }
        let top = Self::palette_items()
            .iter()
            .find(|(_, label, _)| q.is_empty() || label.to_lowercase().contains(&q));
        if let Some((id, _, _)) = top {
            self.execute_palette_item(id, window, cx);
        }
    }
}

// ============================================================================
// Main render
// ============================================================================
