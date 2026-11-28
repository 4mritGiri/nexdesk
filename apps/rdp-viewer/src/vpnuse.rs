//! VPNs used by the sessions of this window. A VPN is brought up once, shared by every tab that
//! needs it, and (when asked) taken down after the last of them closes, but only if NexDesk
//! brought it up: a VPN that was already connected is never disconnected.
use std::collections::HashMap;
use std::sync::Mutex;

#[derive(Default)]
struct Use {
    sessions: usize,
    started_by_us: bool,
    down_after: bool,
}

static USES: Mutex<Option<HashMap<String, Use>>> = Mutex::new(None);

/// Held by a session for as long as it needs the VPN.
pub struct VpnGuard(String);

/// Bring the VPN `uuid` up (if needed) for one session. Blocks while NetworkManager connects.
pub fn acquire(uuid: &str, down_after: bool) -> Result<VpnGuard, String> {
    let mut g = USES.lock().unwrap_or_else(|p| p.into_inner());
    let started = nexdesk_core::vpn::up(uuid)?;
    let u = g
        .get_or_insert_with(HashMap::new)
        .entry(uuid.to_string())
        .or_default();
    u.sessions += 1;
    u.started_by_us |= started;
    u.down_after |= down_after;
    Ok(VpnGuard(uuid.to_string()))
}

impl Drop for VpnGuard {
    fn drop(&mut self) {
        let mut g = USES.lock().unwrap_or_else(|p| p.into_inner());
        let Some(map) = g.as_mut() else { return };
        let last = match map.get_mut(&self.0) {
            Some(u) => {
                u.sessions = u.sessions.saturating_sub(1);
                u.sessions == 0
            }
            None => false,
        };
        if last {
            if let Some(u) = map.remove(&self.0) {
                if u.started_by_us && u.down_after {
                    match nexdesk_core::vpn::down(&self.0) {
                        Ok(()) => eprintln!("VPN disconnected after the session"),
                        Err(e) => eprintln!("could not disconnect the VPN: {e}"),
                    }
                }
            }
        }
    }
}
