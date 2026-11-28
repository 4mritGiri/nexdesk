//! Clipboard history: the last few pieces of text that crossed the session, in memory only.
//!
//! Nothing is written to disk or logged; the list goes away with the session (and is wiped on
//! drop). Zero-trust connections have no clipboard, so no history either.
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use zeroize::Zeroize;

/// Items kept.
pub const HISTORY_LEN: usize = 5;
/// Longer texts are not kept (they are still copied normally).
const MAX_TEXT: usize = 256 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryItem {
    pub text: String,
    /// Copied on the remote computer (true) or on this one (false).
    pub from_remote: bool,
}

impl Drop for HistoryItem {
    fn drop(&mut self) {
        self.text.zeroize();
    }
}

/// Shared history (cheap to clone).
#[derive(Clone, Default, Debug)]
pub struct History(Arc<Mutex<VecDeque<HistoryItem>>>);

impl History {
    fn with<R>(&self, f: impl FnOnce(&mut VecDeque<HistoryItem>) -> R) -> R {
        f(&mut self.0.lock().unwrap_or_else(|p| p.into_inner()))
    }

    /// Remember `text` (newest first; a repeat moves to the top).
    pub fn push(&self, text: &str, from_remote: bool) {
        if text.trim().is_empty() || text.len() > MAX_TEXT {
            return;
        }
        self.with(|q| {
            if let Some(i) = q.iter().position(|it| it.text == text) {
                q.remove(i);
            }
            q.push_front(HistoryItem {
                text: text.to_string(),
                from_remote,
            });
            q.truncate(HISTORY_LEN);
        });
    }

    /// Newest first.
    pub fn items(&self) -> Vec<HistoryItem> {
        self.with(|q| q.iter().cloned().collect())
    }

    pub fn get(&self, i: usize) -> Option<HistoryItem> {
        self.with(|q| q.get(i).cloned())
    }

    pub fn clear(&self) {
        self.with(|q| q.clear());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_last_five_newest_first_without_repeats() {
        let h = History::default();
        for i in 0..7 {
            h.push(&format!("t{i}"), i % 2 == 0);
        }
        h.push("t3", true); // repeat moves to the top
        h.push("   ", false); // blank ignored
        let v: Vec<String> = h.items().into_iter().map(|i| i.text.clone()).collect();
        assert_eq!(v, ["t3", "t6", "t5", "t4", "t2"]);
        assert!(h.get(0).unwrap().from_remote);
        h.clear();
        assert!(h.items().is_empty());
    }
}
