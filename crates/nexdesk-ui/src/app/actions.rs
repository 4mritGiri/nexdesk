//! Header "⋯" menu actions: import `.rdp` files, broadcast Wake-on-LAN, scan the subnets.

use nexdesk_core::profiles::{file_stem_for, Profile};
use nexdesk_core::rdpfile::RdpFile;

use super::*;

/// `.rdp` files bigger than this are not connection files.
const MAX_RDP_FILE: u64 = 256 * 1024;

impl NexDeskApp {
    /// Pick `.rdp` files and add them as connections.
    pub fn import_rdp_dialog(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Import".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                let _ = this.update(cx, |this, cx| this.import_rdp_paths(&paths, cx));
            }
        })
        .detach();
    }

    /// Add each `.rdp` file as a connection named after the file (a free name is picked when it
    /// is taken). Imported files are untrusted: commands, SSH and VPN settings are never read.
    pub fn import_rdp_paths(&mut self, paths: &[std::path::PathBuf], cx: &mut Context<Self>) {
        let Some(store) = self.state.store.as_ref() else {
            self.state.status = "Import failed: no config directory available".into();
            cx.notify();
            return;
        };
        let mut taken: Vec<String> = store
            .list()
            .iter()
            .filter_map(|p| file_stem_for(&p.name))
            .collect();
        let (mut added, mut skipped) = (Vec::new(), Vec::new());
        for path in paths {
            let stem = path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Imported".into());
            let text = match std::fs::metadata(path) {
                Ok(m) if m.len() > MAX_RDP_FILE => Err("too large".to_string()),
                Ok(_) => std::fs::read(path)
                    .map(|b| String::from_utf8_lossy(&b).into_owned())
                    .map_err(|e| e.to_string()),
                Err(e) => Err(e.to_string()),
            };
            let text = match text {
                Ok(t) => t,
                Err(e) => {
                    skipped.push(format!("{stem} ({e})"));
                    continue;
                }
            };
            let mut name = stem.clone();
            let mut n = 2;
            while file_stem_for(&name).is_some_and(|s| taken.contains(&s)) {
                name = format!("{stem} ({n})");
                n += 1;
            }
            let p = Profile::from_rdp(&name, &RdpFile::parse(&text));
            if p.host.trim().is_empty() {
                skipped.push(format!("{stem} (no computer address)"));
                continue;
            }
            match store.save(&p) {
                Ok(()) => {
                    if let Some(s) = file_stem_for(&name) {
                        taken.push(s);
                    }
                    added.push(name);
                }
                Err(e) => skipped.push(format!("{stem} ({e})")),
            }
        }
        self.state.profiles = store.list();
        self.state.status = match (added.len(), skipped.is_empty()) {
            (0, true) => "Nothing imported.".into(),
            (n, true) => {
                format!("Imported {n} connection(s). Add the user name where it is missing.")
            }
            (n, false) => format!("Imported {n} connection(s); skipped {}", skipped.join(", ")),
        };
        if let Some(first) = added.first() {
            self.selected_profile = self.state.profiles.iter().position(|p| &p.name == first);
            self.state.selected = self.selected_profile;
            self.navigate(Screen::Connections, cx);
        }
        cx.notify();
    }

    /// Wake-on-LAN to every saved computer whose network card address is known.
    pub fn broadcast_wol(&mut self, cx: &mut Context<Self>) {
        let hosts: Vec<String> = self.state.profiles.iter().map(|p| p.host.clone()).collect();
        if hosts.is_empty() {
            self.state.status = "No saved computers to wake.".into();
        } else {
            let sent = hosts
                .iter()
                .filter(|h| nexdesk_core::discover::wake_on_lan(h, self.saved_mac(h)).is_ok())
                .count();
            self.state.status = format!(
                "Wake-on-LAN sent to {sent} of {} computer(s). The others have no known MAC address \
                 (it is learned while they are online on this network, or can be entered in the \
                 connection's Advanced settings).",
                hosts.len()
            );
        }
        cx.notify();
    }

    /// Scan this computer's subnets for RDP hosts and re-check every saved one.
    pub fn ping_all_subnets(&mut self, cx: &mut Context<Self>) {
        self.probes.refresh_all();
        self.scan = Some(nexdesk_core::discover::Scan::start());
        self.navigate(Screen::Devices, cx);
        self.state.status = "Scanning the local subnets for Remote Desktop computers...".into();
        cx.notify();
    }

    /// Pre-connection security check of a saved connection: asks the server which security
    /// it offers and inspects its certificate, without signing in (`nexdesk-rdp --check`).
    pub fn check_security(&mut self, name: String, host: String, cx: &mut Context<Self>) {
        self.sec_check = Some((name.clone(), host.clone(), None));
        let exe = self.state.sessions.engine_path();
        let task = cx.background_executor().spawn(async move {
            let out = std::process::Command::new(exe)
                .arg("--check")
                .arg(host.trim())
                .stdin(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .output();
            match out {
                Ok(o) => String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .filter_map(|l| {
                        let mut it = l.splitn(3, '\t');
                        Some((
                            it.next()?.to_string(),
                            it.next()?.to_string(),
                            it.next().unwrap_or("").to_string(),
                        ))
                    })
                    .take(40)
                    .collect::<Vec<SecFinding>>(),
                Err(e) => vec![("BAD".into(), "Check could not run".into(), e.to_string())],
            }
        });
        cx.spawn(async move |this, cx| {
            let found = task.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(c) = this.sec_check.as_mut().filter(|c| c.0 == name) {
                    c.2 = Some(found);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Header sort menu: order the current screen's list by `col`; the same column again
    /// flips the direction.
    pub fn header_sort(&mut self, col: &'static str, cx: &mut Context<Self>) {
        if let Some(spec) = super::sort_spec(self.nav.screen) {
            let cur = self.tables.sort(spec.table, spec.default);
            self.tables.toggle_sort(spec.table, col, cur);
        }
        self.sort_menu_open = false;
        cx.notify();
    }

    /// Back to the screen's natural order.
    pub fn header_sort_reset(&mut self, cx: &mut Context<Self>) {
        if let Some(spec) = super::sort_spec(self.nav.screen) {
            self.tables.reset_sort(spec.table);
        }
        self.sort_menu_open = false;
        cx.notify();
    }
}
