//! VPN control through NetworkManager (`nmcli`): bring a saved VPN up before a session, wait
//! until the computer answers, and optionally take it down afterwards.
//!
//! A connection stores the VPN's UUID (stable across renames). NetworkManager asks for any
//! secrets through the desktop's own prompt and keeps them; NexDesk never sees them. Starting a
//! VPN needs no root (polkit allows it for the logged-in user).

use std::net::{TcpStream, ToSocketAddrs};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// A VPN known to NetworkManager.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vpn {
    pub name: String,
    pub uuid: String,
    /// "vpn" (OpenVPN, OpenConnect, ... plugins) or "wireguard".
    pub kind: String,
}

/// A UUID as NetworkManager writes it (only hex digits and dashes; never an nmcli option).
pub fn valid_uuid(s: &str) -> bool {
    s.len() == 36
        && s.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
        && s.chars().filter(|c| *c == '-').count() == 4
}

fn nmcli(args: &[&str]) -> Result<String, String> {
    let out = Command::new("nmcli")
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                "VPN control needs NetworkManager (nmcli was not found)".to_string()
            } else {
                format!("cannot run nmcli: {e}")
            }
        })?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        Err(err
            .lines()
            .last()
            .unwrap_or("nmcli failed")
            .trim()
            .to_string())
    }
}

/// Split one line of `nmcli -t` output (fields separated by ':', '\:' is a literal colon).
fn split_terse(line: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut it = line.chars();
    while let Some(c) = it.next() {
        match c {
            '\\' => {
                if let Some(n) = it.next() {
                    out.last_mut().expect("never empty").push(n);
                }
            }
            ':' => out.push(String::new()),
            c => out.last_mut().expect("never empty").push(c),
        }
    }
    out
}

fn parse_list(text: &str) -> Vec<Vpn> {
    let mut v: Vec<Vpn> = text
        .lines()
        .filter_map(|l| {
            let f = split_terse(l);
            let (name, uuid, kind) = (f.first()?, f.get(1)?, f.get(2)?);
            (matches!(kind.as_str(), "vpn" | "wireguard") && valid_uuid(uuid)).then(|| Vpn {
                name: name.clone(),
                uuid: uuid.clone(),
                kind: kind.clone(),
            })
        })
        .collect();
    v.sort_by_key(|x| x.name.to_lowercase());
    v
}

/// VPNs saved in NetworkManager (empty if it is not available).
pub fn list() -> Vec<Vpn> {
    nmcli(&["-t", "-f", "NAME,UUID,TYPE", "connection", "show"])
        .map(|t| parse_list(&t))
        .unwrap_or_default()
}

/// Is the VPN `uuid` connected right now?
pub fn is_active(uuid: &str) -> bool {
    nmcli(&["-t", "-f", "UUID", "connection", "show", "--active"])
        .map(|t| t.lines().any(|l| l.trim() == uuid))
        .unwrap_or(false)
}

/// Connect the VPN `uuid` unless it already is. `Ok(true)` when this call started it.
pub fn up(uuid: &str) -> Result<bool, String> {
    if !valid_uuid(uuid) {
        return Err("the VPN of this connection is not valid".into());
    }
    if is_active(uuid) {
        return Ok(false);
    }
    nmcli(&["--wait", "90", "connection", "up", "uuid", uuid])
        .map(|_| true)
        .map_err(|e| format!("the VPN did not connect: {e}"))
}

/// Disconnect the VPN `uuid`.
pub fn down(uuid: &str) -> Result<(), String> {
    if !valid_uuid(uuid) {
        return Err("not a VPN".into());
    }
    nmcli(&["connection", "down", "uuid", uuid]).map(|_| ())
}

/// Name of the VPN `uuid`, for messages.
pub fn name_of(uuid: &str) -> Option<String> {
    list().into_iter().find(|v| v.uuid == uuid).map(|v| v.name)
}

/// Wait until `host:port` accepts a TCP connection (routes through a new VPN can take a moment).
pub fn wait_reachable(host: &str, port: u16, within: Duration) -> Result<(), String> {
    let t = Instant::now();
    loop {
        let ok = (host, port)
            .to_socket_addrs()
            .ok()
            .and_then(|mut a| a.next())
            .is_some_and(|a| TcpStream::connect_timeout(&a, Duration::from_secs(2)).is_ok());
        if ok {
            return Ok(());
        }
        if t.elapsed() > within {
            return Err(format!(
                "the VPN is connected, but {host}:{port} did not answer within {} seconds (timed out)",
                within.as_secs()
            ));
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nmcli_terse_output() {
        let text = "Office VPN:cdadd5f1-9bc1-3762-98d0-691916c55880:vpn\n\
                    Home Wi\\:Fi:943529dd-41b6-48b1-bf04-49d238c15d60:802-11-wireless\n\
                    wg0:8406ba01-16cb-4c35-a2a0-28ffe660dfc3:wireguard\n\
                    broken:not-a-uuid:vpn\n";
        let v = parse_list(text);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].name, "Office VPN");
        assert_eq!(v[1].kind, "wireguard");
        assert_eq!(split_terse("a\\:b:c"), vec!["a:b", "c"]);
    }

    #[test]
    fn uuid_check() {
        assert!(valid_uuid("cdadd5f1-9bc1-3762-98d0-691916c55880"));
        assert!(!valid_uuid("--help"));
        assert!(!valid_uuid("cdadd5f1-9bc1-3762-98d0-691916c5588"));
    }
}
