//! What the toolbar's buttons and menus do.

use std::{
    path::PathBuf,
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

use crate::ui::BarHit;

use super::{windows::TabMove, App, UserEvent};

/// How long the security card stays up after the Security button.
const SECURITY_CARD: Duration = Duration::from_secs(30);

/// Characters of a clipboard-history entry shown in the menu.
const HISTORY_PREVIEW_CHARS: usize = 22;

impl App {
    /// The user released the pointer on toolbar part `hit`.
    pub(super) fn bar_action(&mut self, hit: BarHit) {
        self.close_menus_for(hit);
        match hit {
            BarHit::Menu => {
                self.toolbar.menu_open = !self.toolbar.menu_open;
                self.toolbar.quality_open = false;
            }
            BarHit::Quality => self.toolbar.quality_open = !self.toolbar.quality_open,
            BarHit::QualityPick(i) => {
                self.toolbar.quality_open = false;
                self.apply_quality(i);
            }
            BarHit::Files => {
                self.files_open = !self.files_open;
                self.files_scroll = 0;
            }
            BarHit::Fullscreen | BarHit::Restore => {
                self.toolbar.hide_now();
                self.toggle_fullscreen();
            }
            BarHit::End => {
                self.request_close_window();
                return;
            }
            BarHit::Close => self.request_close_window(),
            BarHit::Send => self.pick_files(),
            BarHit::Pull => self.pull_files(),
            BarHit::History(i) => self.offer_history_item(i),
            BarHit::ClearHistory => self.clear_history(),
            BarHit::Clipboard => self.toggle_clipboard_sync(),
            BarHit::Security => {
                self.session.live.card_until = Some(Instant::now() + SECURITY_CARD);
            }
            BarHit::Pin => {
                self.toolbar.pinned = !self.toolbar.pinned;
                self.toolbar.touch();
            }
            BarHit::Minimize => {
                self.release_all_keys();
                if let Some(w) = &self.window {
                    w.set_minimized(true);
                }
            }
            BarHit::Cad => self.send_cad(),
            BarHit::LockRemote => self.send_win_l(),
            BarHit::Shot => self.screenshot(),
            BarHit::Scale => self.toggle_actual_size(),
            BarHit::Pause => self.set_paused(!self.toolbar.paused),
            BarHit::Tab(i) => {
                if let Some(id) = self.order.get(i).copied() {
                    self.switch_to(id);
                }
            }
            BarHit::TabClose(i) => {
                if let Some(id) = self.order.get(i).copied() {
                    self.close_tab(id);
                }
                return;
            }
            BarHit::NewTab => {
                self.toolbar.hosts_open = !self.toolbar.hosts_open;
                if self.toolbar.hosts_open {
                    self.toolbar.hosts = saved_hosts();
                }
            }
            BarHit::PopOut => self.tab_move = Some(TabMove::NewWindow(self.session.id)),
            BarHit::MoveTo(i) => {
                if let Some(to) = self.other_windows.get(i).copied() {
                    self.tab_move = Some(TabMove::Window(self.session.id, to));
                }
            }
            BarHit::Host(i) => {
                self.toolbar.hosts_open = false;
                if let Some((name, _)) = self.toolbar.hosts.get(i).cloned() {
                    self.open_saved(&name);
                }
            }
            BarHit::MoreHosts => {
                self.toolbar.hosts_open = false;
                self.new_tab_hint();
            }
            _ => {}
        }
        self.redraw();
    }

    /// A click elsewhere closes the session menu and the "+" host list.
    fn close_menus_for(&mut self, hit: BarHit) {
        if !matches!(
            hit,
            BarHit::Menu | BarHit::MenuBody | BarHit::Bar | BarHit::Quality
        ) {
            self.toolbar.menu_open = false;
        }
        if !matches!(
            hit,
            BarHit::NewTab | BarHit::MenuBody | BarHit::Bar | BarHit::Quality
        ) {
            self.toolbar.hosts_open = false;
        }
    }

    /// Put clipboard-history entry `i` on the remote clipboard.
    fn offer_history_item(&mut self, i: usize) {
        let offered = self.session.clipboard.as_ref().is_some_and(|c| {
            c.history()
                .get(i)
                .is_some_and(|item| c.offer_text(item.text.clone()))
        });
        self.show_toast(if offered {
            "Ready on the remote clipboard: press Ctrl+V there"
        } else {
            "Clipboard is not available in this session"
        });
    }

    fn clear_history(&mut self) {
        if let Some(c) = &self.session.clipboard {
            c.history().clear();
        }
        self.show_toast("Clipboard history cleared");
    }

    fn toggle_clipboard_sync(&mut self) {
        self.clip_sync = !self.clip_sync;
        if let Some(active) = &self.session.clip_active {
            active.store(self.clip_sync, Ordering::Relaxed);
        }
        if let (true, Some(c)) = (self.clip_sync, &self.session.clipboard) {
            c.resync();
        }
        self.show_toast(if self.clip_sync {
            "Clipboard sync on: copying here pastes on the remote"
        } else {
            "Clipboard sync off: local copies stay on this computer"
        });
    }

    /// Switch between fit-to-window and 1:1.
    fn toggle_actual_size(&mut self) {
        self.toolbar.actual = !self.toolbar.actual;
        self.session.pan = (0, 0);
        self.show_toast(if self.toolbar.actual {
            "Actual size: move the pointer to a window edge to scroll"
        } else {
            "Fit to window"
        });
    }

    /// Pause or resume the view: while paused the picture is frozen and no input is sent.
    pub(super) fn set_paused(&mut self, on: bool) {
        if on == self.toolbar.paused {
            return;
        }
        self.release_all_keys();
        self.toolbar.paused = on;
        self.session.frozen = if on { self.session.frame.clone() } else { None };
        self.show_toast(if on {
            "View paused: input is not sent"
        } else {
            "Resumed"
        });
    }

    /// Copy the remote screen to the local clipboard (on a worker thread).
    fn screenshot(&mut self) {
        let Some(frame) = self.session.shown().cloned() else {
            self.show_toast("Nothing to capture yet");
            return;
        };
        let proxy = self.proxy.clone();
        let spawned = std::thread::Builder::new()
            .name("screenshot".into())
            .spawn(move || {
                // Copy to the clipboard only; no file is written.
                let msg = match crate::shot::copy(&frame.buf, frame.w, frame.h) {
                    Ok(()) => "Screen copied to clipboard".to_string(),
                    Err(e) => format!("Copy failed: {e}"),
                };
                let _ = proxy.send_event(UserEvent::Toast(msg));
            });
        if spawned.is_err() {
            self.show_toast("Screenshot failed: cannot start worker");
        }
    }

    /// Open the saved connection `name` as a new tab: the manager asks for the password (or
    /// takes it from the vault) and hands the session to this window.
    fn open_saved(&mut self, name: &str) {
        if crate::ipc::connect_via_manager(name) {
            self.show_toast(format!("Opening {name}…"));
        } else if let Some(manager) = manager_exe() {
            let _ = std::process::Command::new(manager)
                .arg("--connect")
                .arg(name)
                .spawn();
            self.show_toast(format!("Opening {name}…"));
        } else {
            self.show_toast("Open the NexDesk window to start another connection");
        }
        self.release_all_keys();
    }

    /// "More": new connections are chosen in the NexDesk manager and open here as tabs.
    /// If the manager is already open, ask it to come to the front; otherwise start it.
    fn new_tab_hint(&mut self) {
        if !crate::ipc::focus_manager() {
            if let Some(manager) = manager_exe() {
                let _ = std::process::Command::new(manager).spawn();
            }
        }
        self.release_all_keys();
    }

    /// Bring the toolbar's mirrored state up to date before drawing it.
    pub(super) fn sync_toolbar(&mut self) {
        if let Some(w) = &self.window {
            self.toolbar.win_h = w.inner_size().height as i32;
        }
        let live = &self.session.live;
        self.toolbar.stats = live.stats;
        self.toolbar.quality.clone_from(&live.quality);
        if let Some(spec) = &self.session.spec {
            self.toolbar.quality_picked = super::connection::quality_picked(spec);
        }
        self.toolbar.security.clone_from(&live.security_short);
        self.toolbar.clip_on = self.clip_sync && self.session.clipboard.is_some();
        self.toolbar.history = self
            .session
            .clipboard
            .as_ref()
            .map(|c| {
                c.history()
                    .items()
                    .iter()
                    .map(|it| (history_preview(&it.text), it.from_remote))
                    .collect()
            })
            .unwrap_or_default();
        self.toolbar.files_open = self.files_open;
    }
}

/// Saved connections as (name, address), for the "+" quick-connect list.
fn saved_hosts() -> Vec<(String, String)> {
    nexdesk_core::profiles::default_store_dir()
        .map(|d| nexdesk_core::profiles::Store::new(d).list())
        .unwrap_or_default()
        .into_iter()
        .map(|p| (p.name, p.host))
        .collect()
}

/// The manager program next to this one.
fn manager_exe() -> Option<PathBuf> {
    let name = if cfg!(windows) {
        "nexdesk.exe"
    } else {
        "nexdesk"
    };
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join(name)))
        .filter(|m| m.is_file())
}

/// One line of a clipboard-history entry for the menu.
fn history_preview(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out: String = line.chars().take(HISTORY_PREVIEW_CHARS).collect();
    if line.chars().count() > HISTORY_PREVIEW_CHARS {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_preview_is_one_short_line() {
        assert_eq!(history_preview("  hello\n\tworld "), "hello world");
        assert_eq!(
            history_preview("abcdefghijklmnopqrstuvwxyz"),
            "abcdefghijklmnopqrstuv…"
        );
        assert_eq!(
            history_preview("abcdefghijklmnopqrstuv"),
            "abcdefghijklmnopqrstuv"
        );
    }
}
