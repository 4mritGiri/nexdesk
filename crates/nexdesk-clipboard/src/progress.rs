//! Live list of file transfers for the session window's "File Transfers" panel.
//!
//! The engine and the file server report into a shared [`Transfers`]; the UI takes cheap
//! snapshots. Only the most recent entries are kept.

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

const KEEP: usize = 50;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TransferState {
    Running,
    Done,
    Failed(String),
}

/// What to do with a pulled item whose name already exists in the target folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnCollision {
    /// Overwrite the existing item.
    Replace,
    /// Save under a free name: "report (1).pdf".
    KeepBoth,
    /// Leave the existing item, do not save this one.
    Skip,
    /// Replace only when the remote file was changed more recently.
    KeepNewer,
}

/// "These names already exist in `dir`": the question the save worker waits on.
#[derive(Debug)]
pub struct CollisionAsk {
    pub dir: PathBuf,
    /// Names that already exist.
    pub names: Vec<String>,
    /// Items being saved in all.
    pub total: usize,
    reply: Sender<OnCollision>,
}

impl CollisionAsk {
    /// Answer; the save continues at once. Dropping the question keeps both copies.
    pub fn answer(self, choice: OnCollision) {
        let _ = self.reply.send(choice);
    }
}

#[derive(Clone, Debug)]
pub struct Transfer {
    pub id: u64,
    pub name: String,
    /// Local -> remote (true) or remote -> local (false).
    pub upload: bool,
    pub total: u64,
    pub done: u64,
    pub state: TransferState,
    /// Held by the user (downloads only); resumes where it stopped.
    pub paused: bool,
}

impl Transfer {
    /// 0..=100.
    pub fn percent(&self) -> u8 {
        match self.state {
            TransferState::Done => 100,
            _ if self.total == 0 => 0,
            _ => ((self.done.min(self.total) * 100) / self.total) as u8,
        }
    }
}

#[derive(Default, Debug)]
struct Inner {
    next: u64,
    list: Vec<Transfer>,
    /// One-line message for the UI (e.g. "Saved 3 items to ~/Downloads"), taken once.
    notice: Option<String>,
    /// Transfers the user cancelled; their readers and writers stop at the next chunk.
    cancelled: std::collections::HashSet<u64>,
    /// A Pull waiting for the user's answer about existing names.
    collision: Option<CollisionAsk>,
    /// Folder the last Pull saved into ("Open folder").
    saved_dir: Option<PathBuf>,
}

/// Shared transfer registry (cheap to clone).
#[derive(Clone, Default, Debug)]
pub struct Transfers(Arc<Mutex<Inner>>);

impl Transfers {
    fn with<R>(&self, f: impl FnOnce(&mut Inner) -> R) -> R {
        let mut g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut g)
    }

    pub fn start(&self, name: &str, upload: bool, total: u64) -> u64 {
        self.with(|i| {
            i.next += 1;
            let id = i.next;
            i.list.push(Transfer {
                id,
                name: name.to_string(),
                upload,
                total,
                done: 0,
                state: TransferState::Running,
                paused: false,
            });
            if i.list.len() > KEEP {
                let drop = i.list.len() - KEEP;
                i.list.drain(..drop);
            }
            id
        })
    }

    pub fn progress(&self, id: u64, done: u64) {
        self.with(|i| {
            if let Some(t) = i.list.iter_mut().find(|t| t.id == id) {
                t.done = done.max(t.done);
                if t.total > 0 && t.done >= t.total && t.state == TransferState::Running {
                    t.state = TransferState::Done;
                }
            }
        })
    }

    pub fn finish(&self, id: u64, result: Result<(), String>) {
        self.with(|i| {
            if i.cancelled.contains(&id) {
                return; // stays "cancelled"
            }
            if let Some(t) = i.list.iter_mut().find(|t| t.id == id) {
                t.state = match result {
                    Ok(()) => {
                        t.done = t.total;
                        TransferState::Done
                    }
                    Err(e) => TransferState::Failed(e),
                };
            }
        })
    }

    /// Stop transfer `id` (from the panel). Returns false when it is not running.
    pub fn cancel(&self, id: u64) -> bool {
        self.with(|i| match i.list.iter_mut().find(|t| t.id == id) {
            Some(t) if t.state == TransferState::Running => {
                t.state = TransferState::Failed("cancelled".into());
                t.paused = false;
                i.cancelled.insert(id);
                true
            }
            _ => false,
        })
    }

    /// Hold or continue download `id`. Uploads cannot be held: the remote computer reads
    /// them and may give up while waiting. Returns false when nothing changed.
    pub fn set_paused(&self, id: u64, on: bool) -> bool {
        self.with(|i| match i.list.iter_mut().find(|t| t.id == id) {
            Some(t) if t.state == TransferState::Running && !t.upload && t.paused != on => {
                t.paused = on;
                true
            }
            _ => false,
        })
    }

    pub fn is_paused(&self, id: u64) -> bool {
        self.with(|i| i.list.iter().any(|t| t.id == id && t.paused))
    }

    pub fn is_cancelled(&self, id: u64) -> bool {
        self.with(|i| i.cancelled.contains(&id))
    }

    pub fn notify(&self, msg: impl Into<String>) {
        self.with(|i| i.notice = Some(msg.into()));
    }

    /// The pending notice, if any (returned once).
    pub fn take_notice(&self) -> Option<String> {
        self.with(|i| i.notice.take())
    }

    /// Ask the UI what to do with existing names; the answer arrives on the returned channel.
    pub fn ask_collision(
        &self,
        dir: PathBuf,
        names: Vec<String>,
        total: usize,
    ) -> Receiver<OnCollision> {
        let (tx, rx) = channel();
        self.with(|i| {
            i.collision = Some(CollisionAsk {
                dir,
                names,
                total,
                reply: tx,
            })
        });
        rx
    }

    /// The pending "already exists" question, if any (returned once).
    pub fn take_collision(&self) -> Option<CollisionAsk> {
        self.with(|i| i.collision.take())
    }

    /// Record the folder a Pull saved into.
    pub fn saved_to(&self, dir: PathBuf) {
        self.with(|i| i.saved_dir = Some(dir));
    }

    /// Folder the last Pull saved into.
    pub fn saved_dir(&self) -> Option<PathBuf> {
        self.with(|i| i.saved_dir.clone())
    }

    /// Newest first.
    pub fn snapshot(&self) -> Vec<Transfer> {
        self.with(|i| i.list.iter().rev().cloned().collect())
    }

    pub fn clear_finished(&self) {
        self.with(|i| i.list.retain(|t| t.state == TransferState::Running));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_progress_and_completion() {
        let t = Transfers::default();
        let a = t.start("a.bin", true, 200);
        let b = t.start("b.bin", false, 0);
        t.progress(a, 50);
        assert_eq!(t.snapshot()[1].percent(), 25);
        t.progress(a, 200);
        assert_eq!(t.snapshot()[1].state, TransferState::Done);
        t.finish(b, Err("cancelled".into()));
        assert!(matches!(t.snapshot()[0].state, TransferState::Failed(_)));
        t.notify("hi");
        assert_eq!(t.take_notice().as_deref(), Some("hi"));
        assert!(t.take_notice().is_none());
        t.clear_finished();
        assert!(t.snapshot().is_empty());
        let d = t.start("d.iso", false, 100);
        assert!(t.set_paused(d, true) && t.is_paused(d) && !t.set_paused(d, true));
        assert!(t.set_paused(d, false) && !t.is_paused(d));
        let c = t.start("c.iso", true, 100);
        assert!(!t.set_paused(c, true), "uploads cannot be held");
        assert!(t.cancel(c) && t.is_cancelled(c) && !t.cancel(c));
        t.finish(c, Ok(()));
        assert_eq!(
            t.snapshot()[0].state,
            TransferState::Failed("cancelled".into())
        );
    }
}
