//! Connection passwords in the desktop's keyring (GNOME Keyring, KWallet or any other Secret
//! Service provider), the alternative to NexDesk's own vault.
//!
//! One keyring item per connection, labelled "NexDesk: <connection>", with the attributes
//! `application = nexdesk` and `connection = <name>`. All D-Bus traffic runs on one worker
//! thread in order, so the window never waits on the keyring (it may show its own unlock
//! prompt). Reads come from a copy loaded once at start; writes update that copy at once.
//!
//! Limitation (shown in Settings): any program running in your desktop session can ask an
//! unlocked keyring for these passwords. The NexDesk vault does not have that weakness.

use std::collections::HashMap;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};

use nexdesk_core::credentials::Secret;

const APP: &str = "nexdesk";

enum Op {
    Set(String, Secret),
    Remove(String),
    Clear,
}

#[derive(Default)]
struct Shared {
    loaded: bool,
    /// Could not connect to the keyring at all.
    failed: bool,
    error: Option<String>,
    items: HashMap<String, Secret>,
}

pub struct Keyring {
    shared: Arc<Mutex<Shared>>,
    tx: Sender<Op>,
}

impl Keyring {
    /// Connect to the keyring in the background and load the saved passwords.
    pub fn open() -> Self {
        let shared = Arc::new(Mutex::new(Shared::default()));
        let (tx, rx) = channel::<Op>();
        let sh = shared.clone();
        let _ = std::thread::Builder::new()
            .name("keyring".into())
            .spawn(move || {
                async_io::block_on(async move {
                    let ring = match load(&sh).await {
                        Ok(r) => r,
                        Err(e) => {
                            let mut s = sh.lock().unwrap_or_else(|p| p.into_inner());
                            s.loaded = true;
                            s.failed = true;
                            s.error = Some(e);
                            return;
                        }
                    };
                    while let Ok(op) = rx.recv() {
                        let res = match op {
                            Op::Set(name, pw) => {
                                ring.create_item(
                                    &format!("NexDesk: {name}"),
                                    &[("application", APP), ("connection", name.as_str())],
                                    oo7::Secret::text(pw.expose()),
                                    true,
                                )
                                .await
                            }
                            Op::Remove(name) => {
                                ring.delete(&[("application", APP), ("connection", name.as_str())])
                                    .await
                            }
                            Op::Clear => ring.delete(&[("application", APP)]).await,
                        };
                        if let Err(e) = res {
                            let mut s = sh.lock().unwrap_or_else(|p| p.into_inner());
                            s.error = Some(e.to_string());
                        }
                    }
                });
            });
        Self { shared, tx }
    }

    fn with<R>(&self, f: impl FnOnce(&mut Shared) -> R) -> R {
        f(&mut self.shared.lock().unwrap_or_else(|p| p.into_inner()))
    }

    /// The saved passwords have been read (or reading failed).
    pub fn is_loaded(&self) -> bool {
        self.with(|s| s.loaded)
    }

    /// Loaded and connected: passwords can be read and saved.
    pub fn usable(&self) -> bool {
        self.with(|s| s.loaded && !s.failed)
    }

    /// Last problem talking to the keyring, if any.
    pub fn error(&self) -> Option<String> {
        self.with(|s| s.error.clone())
    }

    pub fn get(&self, name: &str) -> Option<Secret> {
        self.with(|s| s.items.get(name).cloned())
    }

    pub fn has(&self, name: &str) -> bool {
        self.with(|s| s.items.contains_key(name))
    }

    pub fn len(&self) -> usize {
        self.with(|s| s.items.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn set(&self, name: &str, pw: Secret) {
        self.with(|s| s.items.insert(name.to_string(), pw.clone()));
        let _ = self.tx.send(Op::Set(name.to_string(), pw));
    }

    pub fn remove(&self, name: &str) {
        if self.with(|s| s.items.remove(name)).is_some() {
            let _ = self.tx.send(Op::Remove(name.to_string()));
        }
    }

    pub fn rename(&self, old: &str, new: &str) {
        if let Some(pw) = self.get(old) {
            self.set(new, pw);
            self.remove(old);
        }
    }

    pub fn clear(&self) {
        self.with(|s| s.items.clear());
        let _ = self.tx.send(Op::Clear);
    }
}

async fn load(sh: &Arc<Mutex<Shared>>) -> Result<oo7::Keyring, String> {
    let ring = oo7::Keyring::new().await.map_err(|e| e.to_string())?;
    ring.unlock().await.map_err(|e| e.to_string())?;
    let found = ring
        .search_items(&[("application", APP)])
        .await
        .map_err(|e| e.to_string())?;
    let mut items = HashMap::new();
    for item in found {
        let Ok(attrs) = item.attributes().await else {
            continue;
        };
        let Some(name) = attrs.get("connection").cloned() else {
            continue;
        };
        if item.is_locked().await.unwrap_or(false) {
            let _ = item.unlock().await;
        }
        if let Ok(secret) = item.secret().await {
            if let Ok(text) = std::str::from_utf8(secret.as_bytes()) {
                items.insert(name, Secret::new(text));
            }
        }
    }
    let mut s = sh.lock().unwrap_or_else(|p| p.into_inner());
    // keep anything saved while the keyring was still loading
    for (k, v) in items {
        s.items.entry(k).or_insert(v);
    }
    s.loaded = true;
    s.error = None;
    Ok(ring)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn wait(k: &Keyring, f: impl Fn(&Keyring) -> bool) -> bool {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(10) {
            if f(k) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }

    /// Talks to the real desktop keyring: `cargo test -p nexdesk-ui keyring -- --ignored`.
    /// Saves one throwaway item, reads it back in a new connection, then deletes it.
    #[test]
    #[ignore]
    fn round_trip_with_the_desktop_keyring() {
        let name = format!("nexdesk-selftest-{}", std::process::id());
        let k = Keyring::open();
        assert!(wait(&k, |k| k.is_loaded()));
        assert!(k.usable(), "keyring: {:?}", k.error());
        k.set(&name, Secret::new("pässwörd"));
        drop(k); // the worker finishes the queued write
        std::thread::sleep(Duration::from_millis(800));
        let k = Keyring::open();
        assert!(wait(&k, |k| k.is_loaded()));
        assert_eq!(
            k.get(&name).map(|s| s.expose().to_string()).as_deref(),
            Some("pässwörd")
        );
        k.remove(&name);
        drop(k);
        std::thread::sleep(Duration::from_millis(800));
        let k = Keyring::open();
        assert!(wait(&k, |k| k.is_loaded()));
        assert!(!k.has(&name));
    }
}
