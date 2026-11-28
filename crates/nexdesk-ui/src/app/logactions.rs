//! Log screen actions: export or delete selected entries, dismiss alarms, and the diagnostic
//! console's commands (network commands run off the UI thread).

use std::collections::HashSet;
use std::time::Duration;

use super::*;

/// Quote a CSV field when it holds a comma, quote or line break.
pub fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// One CSV line from `fields`.
pub fn csv_line<S: AsRef<str>>(fields: &[S]) -> String {
    fields
        .iter()
        .map(|f| csv_field(f.as_ref()))
        .collect::<Vec<_>>()
        .join(",")
}

/// Stable selection key of a log entry.
pub fn entry_key(e: &logs::Entry) -> SharedString {
    SharedString::from(format!("{}|{}", e.ts_ms, e.fields.join("|")))
}

/// This computer's host name, for the console prompt.
pub fn host_name() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "localhost".into())
}

impl NexDeskApp {
    /// Ask where to save `csv` and write it there.
    pub fn save_csv(&mut self, suggested: &str, csv: String, cx: &mut Context<Self>) {
        let dir = std::env::var_os("HOME")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let rx = cx.prompt_for_new_path(&dir, Some(suggested));
        cx.spawn(async move |this, cx| {
            let path = match rx.await {
                Ok(Ok(Some(p))) => p,
                Ok(Err(e)) => {
                    let _ = this.update(cx, |this, cx| {
                        this.state.status = format!("Could not open the save dialog: {e}");
                        cx.notify();
                    });
                    return;
                }
                _ => return,
            };
            let res = std::fs::write(&path, csv);
            let _ = this.update(cx, |this, cx| {
                this.state.status = match res {
                    Ok(()) => format!("Saved {}", path.display()),
                    Err(e) => format!("Could not save {}: {e}", path.display()),
                };
                cx.notify();
            });
        })
        .detach();
    }

    /// Delete the log entries whose [`entry_key`] is in `keys` (after the confirmation).
    pub fn delete_log_entries(&mut self, kind: LogKind, keys: &HashSet<SharedString>) {
        self.state.status = match logs::remove_where(kind, |e| keys.contains(&entry_key(e))) {
            Ok(n) => format!("Deleted {n} log entr{}.", if n == 1 { "y" } else { "ies" }),
            Err(e) => format!("Could not delete the log entries: {e}"),
        };
        self.tables.clear(match kind {
            LogKind::Connection => crate::screens::logs::CONN_TABLE,
            _ => crate::screens::logs::FILE_TABLE,
        });
        self.reload_logs();
    }

    /// Remove one alarm from the list.
    pub fn dismiss_alarm(&mut self, key: SharedString, cx: &mut Context<Self>) {
        if let Err(e) = logs::remove_where(LogKind::Alarm, |e| entry_key(e) == key) {
            self.state.status = format!("Could not dismiss the alarm: {e}");
        }
        self.reload_logs();
        cx.notify();
    }

    /// Re-read the logs now, even when they look unchanged.
    pub fn reload_logs(&mut self) {
        self.log_stamp = None;
        self.refresh_logs();
    }

    /// Run `cmd` in the diagnostic console. Network commands run in the background and print
    /// their answer when it arrives.
    pub fn console_command(&mut self, cmd: &str, cx: &mut Context<Self>) {
        let cmd = cmd.trim().to_string();
        if cmd.is_empty() {
            return;
        }
        logs::console(LogLevel::Info, "cli", &format!("> {cmd}"));
        let lower = cmd.to_lowercase();
        let reply = match lower.as_str() {
            "help" => Some(
                "Commands: status, version, ping <host>, probe (all saved computers), clear, help"
                    .to_string(),
            ),
            "status" => Some(format!(
                "{} saved connection(s), {} active session(s), vault {}",
                self.state.profiles.len(),
                self.state.sessions.list().len(),
                if self.vault.is_some() {
                    "unlocked"
                } else {
                    "locked"
                }
            )),
            "version" => Some(format!(
                "NexDesk {} ({} {})",
                env!("CARGO_PKG_VERSION"),
                std::env::consts::OS,
                std::env::consts::ARCH
            )),
            "clear" => {
                logs::clear(LogKind::Console);
                None
            }
            "probe" => {
                self.probe_peers(cx);
                None
            }
            other if other.starts_with("ping ") => {
                let host = cmd["ping ".len()..].trim().to_string();
                self.console_ping(vec![host], cx);
                None
            }
            _ => Some(format!("Unknown command: {cmd}. Type help.")),
        };
        if let Some(r) = reply {
            logs::console(LogLevel::Info, "ok", &r);
        }
        self.reload_logs();
        cx.notify();
    }

    /// Ping every saved computer and print the answers.
    pub fn probe_peers(&mut self, cx: &mut Context<Self>) {
        let mut hosts: Vec<String> = self
            .state
            .profiles
            .iter()
            .map(|p| p.host.trim().to_string())
            .filter(|h| !h.is_empty())
            .collect();
        hosts.sort();
        hosts.dedup();
        if hosts.is_empty() {
            logs::console(LogLevel::Warn, "net", "No saved computers to probe.");
            self.reload_logs();
            cx.notify();
            return;
        }
        logs::console(
            LogLevel::Info,
            "net",
            &format!("Probing {} saved computer(s)...", hosts.len()),
        );
        self.console_ping(hosts, cx);
    }

    /// Ping `hosts` in parallel off the UI thread; each answer is logged as it comes.
    fn console_ping(&mut self, hosts: Vec<String>, cx: &mut Context<Self>) {
        self.probes.refresh_all();
        let task = cx.background_executor().spawn(async move {
            let threads: Vec<_> = hosts
                .into_iter()
                .map(|h| {
                    std::thread::spawn(move || {
                        let r = nexdesk_core::discover::probe_host(&h, Duration::from_millis(1500));
                        match r {
                            Some(d) => logs::console(
                                LogLevel::Info,
                                "ok",
                                &format!("{h} answered in {} ms", d.as_millis()),
                            ),
                            None => {
                                logs::console(LogLevel::Warn, "net", &format!("{h} did not answer"))
                            }
                        }
                    })
                })
                .collect();
            for t in threads {
                let _ = t.join();
            }
        });
        cx.spawn(async move |this, cx| {
            task.await;
            let _ = this.update(cx, |this, cx| {
                this.reload_logs();
                cx.notify();
            });
        })
        .detach();
        self.reload_logs();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_quoting() {
        assert_eq!(
            csv_line(&["a", "b,c", "say \"hi\""]),
            "a,\"b,c\",\"say \"\"hi\"\"\""
        );
    }
}
