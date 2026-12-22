//! File transfer: sending local files (picker and drops), pulling the files copied on the
//! remote computer, and the transfer panel.

use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use nexdesk_clipboard::{CollisionAsk, OnCollision, Transfer, TransferState};
use winit::event::MouseScrollDelta;

use crate::{
    chrome::{self, PanelHit, RowAction},
    ui,
};

use super::{input::scancode, App, UserEvent};

const TRANSFER_OFF: &str =
    "File transfer is off for this connection (clipboard redirection disabled)";

/// Desktop file choosers tried in order: (program, arguments).
const FILE_CHOOSERS: [(&str, &[&str]); 2] = [
    (
        "zenity",
        &[
            "--file-selection",
            "--multiple",
            "--separator=\n",
            "--title=Send files to the remote computer",
        ],
    ),
    (
        "kdialog",
        &["--getopenfilename", "--multiple", "--separate-output", "."],
    ),
];

/// A drop settles once no further file arrived for this long.
const DROP_SETTLE: Duration = Duration::from_millis(250);

/// Time for the file list to reach the server before Ctrl+V is pressed there.
const PASTE_DELAY: Duration = Duration::from_millis(600);

/// Progress redraw interval while files move.
const PROGRESS_TICK: Duration = Duration::from_millis(250);

/// Pixels scrolled per wheel line in the transfer panel.
const PANEL_PIXELS_PER_LINE: f32 = 40.0;

impl App {
    /// The visible session's transfers, newest first.
    pub(super) fn transfers(&self) -> Vec<Transfer> {
        self.session
            .clipboard
            .as_ref()
            .map(|c| c.transfers().snapshot())
            .unwrap_or_default()
    }

    /// Folder the last Pull of this session saved into.
    pub(super) fn saved_dir(&self) -> Option<PathBuf> {
        self.session
            .clipboard
            .as_ref()
            .and_then(|c| c.transfers().saved_dir())
    }

    /// "Send files": pick local files with the desktop's file chooser, then send them like a
    /// drop.
    pub(super) fn pick_files(&mut self) {
        if self.session.clipboard.is_none() {
            self.show_toast(TRANSFER_OFF);
            return;
        }
        let (id, proxy) = (self.session.id, self.proxy.clone());
        std::thread::spawn(move || {
            for (prog, args) in FILE_CHOOSERS {
                // Not installed: try the next chooser.
                let Ok(out) = Command::new(prog).args(args).output() else {
                    continue;
                };
                let paths = String::from_utf8_lossy(&out.stdout)
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .map(PathBuf::from)
                    .filter(|p| p.exists())
                    .collect();
                let _ = proxy.send_event(UserEvent::PickedFiles(id, paths));
                return;
            }
            let _ = proxy.send_event(UserEvent::Toast(
                "No file chooser found (install zenity), or drag files onto the window".into(),
            ));
        });
    }

    /// Files chosen in the picker for session `id`: sent like a drop on the window.
    pub(super) fn on_picked_files(&mut self, id: u64, paths: Vec<PathBuf>) {
        if id != self.session.id || paths.is_empty() {
            return;
        }
        self.session.drop_batch.extend(paths);
        self.session.drop_deadline = Some(Instant::now());
        self.files_open = true;
        self.redraw();
    }

    /// Files are dragged over the window: show where they will go.
    pub(super) fn set_drop_hover(&mut self, on: bool) {
        if self.drop_hover != on {
            self.drop_hover = on;
            self.redraw();
        }
    }

    /// A file dropped on the window; the batch goes out once the drop settles.
    pub(super) fn on_dropped_file(&mut self, path: PathBuf) {
        if self.session.clipboard.is_none() {
            self.show_toast(TRANSFER_OFF);
            return;
        }
        self.session.drop_batch.push(path);
        self.session.drop_deadline = Some(Instant::now() + DROP_SETTLE);
        self.files_open = true;
    }

    /// "Download": save the files copied on the remote computer into the Downloads folder.
    pub(super) fn pull_files(&mut self) {
        let Some(clip) = self.session.clipboard.clone() else {
            self.show_toast(TRANSFER_OFF);
            return;
        };
        let dir = downloads_dir();
        if clip.save_remote_files(dir.clone()) {
            self.files_open = true;
            self.show_toast(format!(
                "Fetching the files copied on the remote computer into {}",
                dir.display()
            ));
        } else {
            self.show_toast("The clipboard channel is not ready yet");
        }
    }

    /// Open the folder of the last Pull in the desktop's file manager.
    fn open_saved_dir(&mut self) {
        let Some(dir) = self.saved_dir() else { return };
        let started = Command::new("xdg-open")
            .arg(&dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        match started {
            // reap it so no zombie is left behind
            Ok(mut child) => {
                std::thread::spawn(move || child.wait());
            }
            Err(e) => self.show_toast(format!("Cannot open {}: {e}", dir.display())),
        }
    }

    /// Ask what to do with names a Pull found already present.
    fn ask_collision(&mut self, ask: CollisionAsk) {
        let mut modal = ui::collision_modal(&home_short(&ask.dir), &ask.names, ask.total);
        let ask = std::cell::Cell::new(Some(ask));
        modal.pick = Some(Box::new(move |i| {
            use OnCollision::{KeepBoth, KeepNewer, Replace, Skip};
            let choice = [Skip, KeepNewer, KeepBoth, Replace]
                .get(i)
                .copied()
                .unwrap_or(KeepBoth);
            if let Some(ask) = ask.take() {
                ask.answer(choice);
            }
        }));
        self.session.modal = Some(modal);
        self.files_open = true;
        self.redraw();
    }

    /// A click on the security card or the transfer panel.
    pub(super) fn on_overlay_click(&mut self, on_card_close: bool, panel: PanelHit) {
        if on_card_close {
            self.session.live.card_until = None;
        }
        self.on_transfer_row_click();
        match panel {
            PanelHit::Close => self.files_open = false,
            PanelHit::Send => self.pick_files(),
            PanelHit::Pull => self.pull_files(),
            PanelHit::OpenFolder => self.open_saved_dir(),
            PanelHit::Clear => {
                if let Some(c) = &self.session.clipboard {
                    c.transfers().clear_finished();
                }
                self.files_scroll = 0;
            }
            PanelHit::Body | PanelHit::None => {}
        }
        self.redraw();
    }

    /// Cancel / pause / resume buttons of a transfer row.
    fn on_transfer_row_click(&mut self) {
        let transfers = self.transfers();
        let action = self.panel_geom(transfers.len()).and_then(|g| {
            chrome::panel_row_action_at(
                &g,
                &transfers,
                self.files_scroll,
                self.cursor.0,
                self.cursor.1,
                self.ui_scale(),
            )
        });
        let (Some((id, action)), Some(clip)) = (action, self.session.clipboard.clone()) else {
            return;
        };
        let transfers = clip.transfers();
        match action {
            RowAction::Cancel => {
                if transfers.cancel(id) {
                    self.show_toast("Transfer cancelled");
                }
            }
            RowAction::Pause => {
                let on = !transfers.is_paused(id);
                if transfers.set_paused(id, on) {
                    self.show_toast(if on {
                        "Download paused"
                    } else {
                        "Download resumed"
                    });
                }
            }
            RowAction::Next => {
                if transfers.prioritize(id) {
                    self.show_toast("Downloads next");
                }
                self.redraw();
            }
        }
    }

    /// Scroll the transfer list.
    pub(super) fn scroll_panel(&mut self, delta: MouseScrollDelta) {
        let pixels = match delta {
            MouseScrollDelta::LineDelta(_, y) => y * PANEL_PIXELS_PER_LINE,
            MouseScrollDelta::PixelDelta(p) => p.y as f32,
        };
        let n = self.transfers().len();
        if let Some(g) = self.panel_geom(n) {
            let max = (chrome::content_h(n, self.ui_scale()) - g.list.h).max(0);
            self.files_scroll = (self.files_scroll - pixels as i32).clamp(0, max);
            self.redraw();
        }
    }

    /// Dropped files: hand the whole batch to the clipboard once the drop settles.
    pub(super) fn flush_dropped_files(&mut self, now: Instant) {
        if !self.session.drop_deadline.is_some_and(|d| now >= d) {
            return;
        }
        self.session.drop_deadline = None;
        let files = std::mem::take(&mut self.session.drop_batch);
        let n = files.len();
        let offered = self
            .session
            .clipboard
            .as_ref()
            .is_some_and(|c| c.offer_files(files));
        if offered && self.session.drop_paste {
            self.session.paste_at = Some(now + PASTE_DELAY);
            self.show_toast(format!("Sending {n} file(s) to the remote desktop..."));
        } else if offered {
            self.show_toast(format!(
                "{n} file(s) ready: press Ctrl+V on the remote desktop"
            ));
        } else {
            self.show_toast("Drop failed: clipboard redirection is not available");
        }
    }

    /// Ctrl+V on the remote, after the dropped file list has had time to reach the server.
    pub(super) fn paste_dropped_files(&mut self, now: Instant) {
        if self.session.paste_at.is_some_and(|d| now >= d) {
            self.session.paste_at = None;
            self.send_chord(&[scancode::CTRL, scancode::V]);
        }
    }

    /// Engine messages, opening the panel for a new transfer, the "finished" toast and
    /// progress redraws. Returns when to redraw the progress next.
    pub(super) fn tick_transfers(&mut self, now: Instant) -> Option<Instant> {
        let clip = self.session.clipboard.clone()?;
        let transfers = clip.transfers();
        if self.session.modal.is_none() {
            if let Some(ask) = transfers.take_collision() {
                self.ask_collision(ask);
            }
        }
        let notice = transfers.take_notice();
        let had_notice = notice.is_some();
        if let Some(msg) = notice {
            self.show_toast(msg);
        }
        let list = transfers.snapshot();
        // The snapshot lists running and queued rows first, so look for the highest id.
        if let Some(newest) = list.iter().max_by_key(|t| t.id) {
            if newest.id > self.session.live.seen_transfer {
                self.session.live.seen_transfer = newest.id;
                let active = matches!(newest.state, TransferState::Running | TransferState::Queued);
                if active && !self.files_open {
                    self.files_open = true;
                    self.redraw();
                }
            }
        }
        let running: Vec<u64> = list
            .iter()
            .filter(|t| matches!(t.state, TransferState::Running | TransferState::Queued))
            .map(|t| t.id)
            .collect();
        let mut next = None;
        if !running.is_empty() {
            // panel, or the 2 px strip while the panel and the bar are hidden
            next = Some(now + PROGRESS_TICK);
            self.redraw();
        } else if !self.session.live.was_running.is_empty() {
            self.redraw(); // remove the strip
            if !self.files_open && !had_notice {
                let was_running = &self.session.live.was_running;
                let failed = list.iter().any(|t| {
                    was_running.contains(&t.id) && matches!(t.state, TransferState::Failed(_))
                });
                self.show_toast(if failed {
                    "File transfer failed: open Files for details"
                } else {
                    "File transfer finished"
                });
            }
        }
        self.session.live.was_running = running;
        next
    }
}

/// Overall progress (0 to 1) of the running and queued transfers, or `None` when none runs.
pub(super) fn running_progress(list: &[Transfer]) -> Option<f64> {
    let running = list
        .iter()
        .filter(|t| matches!(t.state, TransferState::Running | TransferState::Queued));
    let (count, done, total) = running.fold((0usize, 0u64, 0u64), |(n, d, t), x| {
        (n + 1, d + x.done.min(x.total), t + x.total)
    });
    if count == 0 {
        None
    } else if total == 0 {
        Some(0.0)
    } else {
        Some(done as f64 / total as f64)
    }
}

/// The user's Downloads folder (falls back to ~/Downloads, then the temp folder).
fn downloads_dir() -> PathBuf {
    Command::new("xdg-user-dir")
        .arg("DOWNLOAD")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Downloads")))
        .unwrap_or_else(std::env::temp_dir)
}

/// `/home/me/Downloads` -> `~/Downloads`.
pub(super) fn home_short(p: &Path) -> String {
    match std::env::var_os("HOME") {
        Some(home) => shorten_home(p, Path::new(&home)),
        None => p.display().to_string(),
    }
}

fn shorten_home(p: &Path, home: &Path) -> String {
    match p.strip_prefix(home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".into(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => p.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_under_home_are_shortened() {
        let home = Path::new("/home/me");
        assert_eq!(shorten_home(Path::new("/home/me"), home), "~");
        assert_eq!(
            shorten_home(Path::new("/home/me/Downloads"), home),
            "~/Downloads"
        );
        assert_eq!(shorten_home(Path::new("/srv/files"), home), "/srv/files");
    }
}
