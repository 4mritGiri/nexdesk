//! Live reachability and latency of saved connections (a TCP probe of the RDP port).

use std::collections::{HashMap, HashSet};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use super::*;

const REPROBE_AFTER: Duration = Duration::from_secs(30);
const PROBE_TIMEOUT: Duration = Duration::from_millis(1500);
const MAX_IN_FLIGHT: usize = 24;

/// Host, connect time in ms, resolved address, and the MAC address when one was asked for.
type ProbeResult = (String, Option<u32>, Option<String>, Option<[u8; 6]>);

/// Results of the most recent probe per host, plus the probes still running.
pub struct HostProbes {
    latency: HashMap<String, Option<u32>>,
    addr: HashMap<String, String>,
    checked: HashMap<String, Instant>,
    in_flight: HashSet<String>,
    /// Host whose "Ping" result should be reported in the status bar.
    report: Option<String>,
    tx: mpsc::Sender<ProbeResult>,
    rx: mpsc::Receiver<ProbeResult>,
}

impl HostProbes {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            latency: HashMap::new(),
            addr: HashMap::new(),
            checked: HashMap::new(),
            in_flight: HashSet::new(),
            report: None,
            tx,
            rx,
        }
    }

    /// `None`: not measured yet. `Some(None)`: no answer. `Some(Some(ms))`: reachable.
    pub fn latency_of(&self, host: &str) -> Option<Option<u32>> {
        self.latency.get(host.trim()).copied()
    }

    /// Mean connect time of the given hosts that answered, in milliseconds.
    pub fn avg_latency<'a>(&self, hosts: impl Iterator<Item = &'a str>) -> Option<u32> {
        let times: Vec<u32> = hosts.filter_map(|h| self.latency_of(h).flatten()).collect();
        (!times.is_empty()).then(|| times.iter().sum::<u32>() / times.len() as u32)
    }

    /// Address the host name resolved to on the last probe.
    pub fn address_of(&self, host: &str) -> Option<&str> {
        self.addr.get(host.trim()).map(String::as_str)
    }

    /// Re-measure every host on the next frame.
    pub fn refresh_all(&mut self) {
        self.checked.clear();
    }

    /// Number of the given hosts that answered the last probe.
    pub fn online_among<'a>(&self, hosts: impl Iterator<Item = &'a str>) -> usize {
        hosts
            .filter(|h| matches!(self.latency_of(h), Some(Some(_))))
            .count()
    }

    /// Measure `host` again on the next frame and say what came out in the status bar.
    pub fn ping(&mut self, host: &str) {
        let host = host.trim().to_string();
        self.checked.remove(&host);
        self.report = Some(host);
    }
}

impl NexDeskApp {
    /// Collect finished probes and start due ones; true while a probe is still running.
    pub(super) fn poll_probes(&mut self) -> bool {
        while let Ok((host, ms, ip, mac)) = self.probes.rx.try_recv() {
            if let Some(mac) = mac {
                self.learn_mac(&host, mac);
            }
            self.probes.in_flight.remove(&host);
            self.probes.latency.insert(host.clone(), ms);
            match ip {
                Some(ip) => self.probes.addr.insert(host.clone(), ip),
                None => self.probes.addr.remove(&host),
            };
            self.probes.checked.insert(host.clone(), Instant::now());
            if self.probes.report.as_deref() == Some(host.as_str()) {
                self.probes.report = None;
                self.state.status = match ms {
                    Some(ms) => format!("Ping {host}: {ms} ms"),
                    None => format!("Ping {host}: no answer"),
                };
            }
        }
        if !matches!(self.nav.screen, Screen::Connections | Screen::Devices) {
            return !self.probes.in_flight.is_empty();
        }
        let due: Vec<String> = self
            .state
            .profiles
            .iter()
            .map(|p| p.host.trim().to_string())
            .filter(|h| !h.is_empty() && !self.probes.in_flight.contains(h))
            .filter(|h| {
                self.probes
                    .checked
                    .get(h)
                    .map_or(true, |t| t.elapsed() >= REPROBE_AFTER)
            })
            .collect();
        for host in due {
            if self.probes.in_flight.len() >= MAX_IN_FLIGHT {
                break;
            }
            let tx = self.probes.tx.clone();
            let target = host.clone();
            // Only read the ARP cache for computers whose MAC address is not saved yet.
            let want_mac = self
                .state
                .profiles
                .iter()
                .any(|p| p.host.trim() == host && p.mac.is_empty());
            let spawned = std::thread::Builder::new()
                .name("host-probe".into())
                .spawn(move || {
                    let probe = nexdesk_core::discover::probe_host_detail(&target, PROBE_TIMEOUT);
                    let ms = probe
                        .latency
                        .map(|d| d.as_millis().min(u128::from(u32::MAX)) as u32);
                    let mac = match (want_mac, ms, probe.ip) {
                        (true, Some(_), Some(ip)) => nexdesk_core::discover::neighbour_mac(ip),
                        _ => None,
                    };
                    let _ = tx.send((target, ms, probe.ip.map(|ip| ip.to_string()), mac));
                });
            if spawned.is_ok() {
                self.probes.in_flight.insert(host);
            }
        }
        !self.probes.in_flight.is_empty()
    }

    /// Wake-on-LAN for the saved connection `host`; the result goes to the status bar.
    pub fn wake_host(&mut self, host: &str, cx: &mut Context<Self>) {
        let mac = self.saved_mac(host).to_string();
        self.state.status = match nexdesk_core::discover::wake_on_lan(host, &mac) {
            Ok(msg) => msg,
            Err(e) => e,
        };
        cx.notify();
    }

    /// Saved Wake-on-LAN address of the connection to `host` (empty when none is saved).
    pub(crate) fn saved_mac(&self, host: &str) -> &str {
        self.state
            .profiles
            .iter()
            .find(|p| p.host.trim() == host.trim() && !p.mac.is_empty())
            .map_or("", |p| p.mac.as_str())
    }

    /// Save `mac` into every connection to `host` that has no MAC address yet, so the
    /// computer can still be woken after the ARP cache forgets it.
    fn learn_mac(&mut self, host: &str, mac: [u8; 6]) {
        let Some(store) = self.state.store.as_ref() else {
            return;
        };
        let text = nexdesk_core::discover::format_mac(mac);
        for p in self.state.profiles.iter_mut() {
            if p.host.trim() != host || !p.mac.is_empty() {
                continue;
            }
            p.mac = text.clone();
            if let Err(e) = store.save(p) {
                self.state.status =
                    format!("Could not save the MAC address of \"{}\": {e}", p.name);
            }
        }
    }

    /// Re-measure `host` and report it in the status bar.
    pub fn ping_host(&mut self, host: &str, cx: &mut Context<Self>) {
        self.probes.ping(host);
        self.state.status = format!("Pinging {}...", host.trim());
        cx.notify();
    }
}

impl NexDeskApp {
    /// Once a second: repaint the screens that show running times and live reachability.
    pub fn clock_tick(&mut self, cx: &mut Context<Self>) {
        if matches!(
            self.nav.screen,
            Screen::Sessions
                | Screen::Connections
                | Screen::Devices
                | Screen::Vault
                | Screen::Remote
        ) {
            cx.notify();
        }
        self.clear_expired_clipboard(cx);
        self.save_window_size_if_settled();
        if self.nav.screen == Screen::Sessions {
            self.refresh_session_live(cx);
        }
        self.refresh_link_security(cx);
        self.settle_connecting_status(cx);
        self.autolock_vault_if_idle(cx);
        self.lock_vault_with_screen(cx);
    }

    /// Lock an unlocked vault when the desktop's screen locks (Settings → Password vault).
    fn lock_vault_with_screen(&mut self, cx: &mut Context<Self>) {
        if !self.prefs.vault_lock_on_screen_lock || self.vault.is_none() {
            return;
        }
        if nexdesk_core::screenlock::locked() {
            self.lock_vault(cx);
            self.state.status = "Vault locked because the screen locked.".into();
            cx.notify();
        }
    }

    /// Lock an unlocked vault after the configured idle time (Settings → Password vault).
    fn autolock_vault_if_idle(&mut self, cx: &mut Context<Self>) {
        let minutes = self.prefs.vault_autolock_min;
        if minutes == 0 || self.vault.is_none() {
            return;
        }
        let idle = self.last_activity.elapsed();
        if idle >= std::time::Duration::from_secs(u64::from(minutes) * 60) {
            self.lock_vault(cx);
            self.state.status = format!(
                "Vault locked after {minutes} minute{} without activity.",
                if minutes == 1 { "" } else { "s" }
            );
            cx.notify();
        }
    }

    /// Bring a session window to the front.
    /// Show session `id`: its tab in the session window comes to the front with the live
    /// banner. Falls back to raising the engine's own window.
    pub fn focus_session(&mut self, id: u64, cx: &mut Context<Self>) {
        let name = self
            .state
            .sessions
            .list()
            .into_iter()
            .find(|(sid, _, _)| *sid == id)
            .map(|(_, p, _)| p.name);
        self.state.status = match name {
            Some(n) if nexdesk_core::live::focus_tab(&n) => format!("Showing {n}."),
            _ => match self.state.sessions.focus(id) {
                Ok(()) => format!("Session #{id} brought to the front."),
                Err(e) => e,
            },
        };
        cx.notify();
    }

    /// Read the live stats and previews the session window publishes (Sessions screen).
    /// Replace "Session #N is connecting..." once that session shows a picture or has ended.
    fn settle_connecting_status(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.connecting_status else {
            return;
        };
        if !self.state.status.contains(&format!("#{id} is connecting")) {
            self.connecting_status = None; // something else is shown by now
            return;
        }
        let session = self.state.sessions.list().into_iter().find(|(i, ..)| *i == id);
        let status = match session {
            None => format!("Session #{id} ended."),
            Some((_, p, _)) => match nexdesk_core::live::read(&p.name) {
                Some(s) if s.seq > 0 || s.fps > 0 => format!("Connected to {}.", p.name),
                _ => return,
            },
        };
        self.state.status = status;
        self.connecting_status = None;
        cx.notify();
    }

    /// What the open sessions negotiated (their live stats say it), for the status bar.
    fn refresh_link_security(&mut self, cx: &mut Context<Self>) {
        let stats: Vec<_> = self
            .state
            .sessions
            .list()
            .into_iter()
            .filter_map(|(_, p, _)| nexdesk_core::live::read(&p.name))
            .collect();
        let link = (!stats.is_empty()).then(|| crate::shell::statusbar::LinkSecurity {
            secure: stats.iter().all(|s| s.secure),
            nla: stats.iter().all(|s| s.security.contains("NLA")),
        });
        if link != self.link_security {
            self.link_security = link;
            cx.notify();
        }
    }

    pub(crate) fn refresh_session_live(&mut self, cx: &mut Context<Self>) {
        let names: Vec<String> = self
            .state
            .sessions
            .list()
            .into_iter()
            .map(|(_, p, _)| p.name)
            .collect();
        // Forget sessions that ended, and free their textures.
        let gone: Vec<String> = self
            .session_live
            .keys()
            .filter(|k| !names.contains(k))
            .cloned()
            .collect();
        for k in gone {
            if let Some((_, Some(img))) = self.session_live.remove(&k) {
                cx.drop_image(img, None);
            }
        }
        for name in names {
            let Some(stats) = nexdesk_core::live::read(&name) else {
                if let Some((_, Some(img))) = self.session_live.remove(&name) {
                    cx.drop_image(img, None);
                }
                continue;
            };
            let same = self
                .session_live
                .get(&name)
                .is_some_and(|(old, _)| old.seq == stats.seq);
            let image = if same {
                self.session_live.get(&name).and_then(|(_, i)| i.clone())
            } else {
                let fresh = nexdesk_core::live::read_thumb(&name, &stats).and_then(|px| {
                    image::RgbaImage::from_raw(stats.thumb_w, stats.thumb_h, px).map(|buf| {
                        std::sync::Arc::new(gpui::RenderImage::new(smallvec::smallvec![
                            image::Frame::new(buf)
                        ]))
                    })
                });
                if fresh.is_some() {
                    if let Some((_, Some(old))) = self.session_live.remove(&name) {
                        cx.drop_image(old, None);
                    }
                    fresh
                } else {
                    self.session_live.get(&name).and_then(|(_, i)| i.clone())
                }
            };
            self.session_live.insert(name, (stats, image));
        }
    }

    /// "+ Launch New Session": go to the saved connections to pick the computer.
    /// "Launch New Session": the quick-connect palette (type to find a saved connection).
    pub fn launch_new_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.command_palette {
            self.toggle_command_palette(window, cx);
        }
    }
}

impl NexDeskApp {
    /// Devices screen, "Refresh": measure everything again and reread the logs.
    pub fn refresh_devices(&mut self, cx: &mut Context<Self>) {
        self.probes.refresh_all();
        self.refresh_logs();
        self.state.status = "Refreshing endpoint status...".into();
        cx.notify();
    }

    /// Devices screen, "Wake offline": send Wake-on-LAN to every endpoint that did not answer.
    pub fn wake_offline(&mut self, cx: &mut Context<Self>) {
        let offline: Vec<String> = self
            .state
            .profiles
            .iter()
            .filter(|p| matches!(self.probes.latency_of(&p.host), Some(None)))
            .map(|p| p.host.clone())
            .collect();
        if offline.is_empty() {
            self.state.status = "Nothing to wake: every endpoint answered.".into();
        } else {
            let sent = offline
                .iter()
                .filter(|h| nexdesk_core::discover::wake_on_lan(h, self.saved_mac(h)).is_ok())
                .count();
            self.state.status = format!(
                "Wake-on-LAN sent to {sent} of {} offline endpoint(s). Others have no known MAC address.",
                offline.len()
            );
        }
        cx.notify();
    }
}
