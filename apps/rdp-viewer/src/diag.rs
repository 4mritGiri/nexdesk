//! Turn low-level connection errors into something a person can act on.
use std::error::Error;

/// The error plus every underlying cause, joined with ": ".
pub fn chain(e: &dyn Error) -> String {
    let mut parts = vec![e.to_string()];
    let mut cur = e.source();
    while let Some(s) = cur {
        let t = s.to_string();
        if !parts.iter().any(|p| p == &t) {
            parts.push(t);
        }
        cur = s.source();
    }
    parts.join(": ")
}

/// A plain-language hint for the most common failures, if we recognise one.
pub fn hint(msg: &str) -> Option<&'static str> {
    let m = msg.to_ascii_lowercase();
    if m.contains("disconnect provider ultimatum") {
        Some("The computer closed the connection while the session was being set up. It may allow only one remote session at a time, refuse this user, or (GNOME Remote Desktop) have Desktop Sharing turned off or locked by the person at that computer. Try again, and check its remote desktop settings.")
    } else if m.contains("while negotiating") {
        Some("The computer accepted the connection but did not answer as an RDP server. Check that the port is really Remote Desktop (3389 by default). On Linux, check that Desktop Sharing / gnome-remote-desktop is switched on and that its RDP login (set in Settings > Sharing > Remote Desktop) is used, not your Linux password. Windows Home cannot host RDP.")
    } else if m.contains("while setting up the secure") {
        Some("The secure (TLS) setup did not finish. A certificate question may be waiting, or the server does not support TLS here.")
    } else if m.contains("while signing in") {
        Some("The computer stopped answering during login. Check the user name and password (on Ubuntu/GNOME the RDP user name and password from Settings > Sharing > Remote Desktop, not your Linux login) and that the screen is not waiting on a local prompt.")
    } else if m.contains("refused") {
        Some("The computer answered but nothing listens on the RDP port. On that Windows PC turn on Settings > System > Remote Desktop (Pro/Enterprise/Server editions only; Windows Home cannot host RDP) and check the port (default 3389).")
    } else if m.contains("timed out") || m.contains("timeout") {
        Some("No answer. The computer may be asleep or off, on another network, or a firewall drops port 3389. On Windows allow 'Remote Desktop' in Windows Defender Firewall for the Private profile.")
    } else if m.contains("no route")
        || m.contains("unreachable")
        || m.contains("name or service not known")
        || m.contains("failed to lookup")
        || m.contains("resolve")
    {
        Some("The address cannot be reached. Check the host name or IP address and that you are on the same network (or the VPN is up).")
    } else if m.contains("credssp")
        || m.contains("logon")
        || m.contains("credential")
        || m.contains("access denied")
        || m.contains("0xc000006d")
    {
        Some("The computer rejected the sign-in. Check user name and password; for a Microsoft account use the email address, for a local account use .\\name or the PC name as domain. The account must be allowed under 'Select users that can remotely access this PC'.")
    } else if m.contains("another user connected") {
        Some("Someone signed in on that computer and took over the session. Windows allows only one remote user at a time on non-server editions.")
    } else {
        None
    }
}

/// Drop the source locations IronRDP puts in its messages (`[CredSSP @ /home/me/.cargo/...
/// /connector.rs:107]` becomes `[CredSSP]`): noise for the reader, and they show local paths.
pub fn strip_locations(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('[') {
        let Some(end) = rest[i..].find(']').map(|e| e + i) else {
            break;
        };
        out.push_str(&rest[..i]);
        let inner = &rest[i + 1..end];
        match inner.split_once(" @ ") {
            Some((tag, _)) => {
                out.push('[');
                out.push_str(tag.trim());
                out.push(']');
            }
            None => out.push_str(&rest[i..=end]),
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

/// Message shown to the user: the plain-language hint first when the failure is a known one,
/// then the technical cause (for a support request).
pub fn explain(prefix: &str, e: &dyn Error) -> String {
    let c = strip_locations(&chain(e));
    match hint(&c) {
        Some(h) => format!("{h}\n\nDetails: {c}"),
        None => format!("{prefix}: {c}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fmt;

    #[derive(Debug)]
    struct Outer(std::io::Error);
    impl fmt::Display for Outer {
        fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
            write!(f, "[TCP connect] custom error")
        }
    }
    impl Error for Outer {
        fn source(&self) -> Option<&(dyn Error + 'static)> {
            Some(&self.0)
        }
    }

    #[test]
    fn chain_includes_the_root_cause() {
        let e = Outer(std::io::Error::new(
            std::io::ErrorKind::ConnectionRefused,
            "Connection refused (os error 111)",
        ));
        let s = explain("connection failed", &e);
        assert!(s.contains("custom error: Connection refused"), "{s}");
        assert!(s.starts_with("The computer answered"), "hint first: {s}");
    }

    #[test]
    fn source_locations_are_removed() {
        assert_eq!(
            strip_locations(
                "[CredSSP @ /home/me/.cargo/registry/src/x/connector.rs:107] CredSSP: InvalidToken"
            ),
            "[CredSSP] CredSSP: InvalidToken"
        );
        assert_eq!(
            strip_locations("[TCP connect] refused"),
            "[TCP connect] refused"
        );
        assert_eq!(strip_locations("a [b @ c"), "a [b @ c");
    }

    #[test]
    fn hints() {
        assert!(hint("Connection timed out (os error 110)")
            .unwrap()
            .contains("firewall"));
        assert!(hint("No route to host").unwrap().contains("same network"));
        assert!(hint("CredSSP failure").unwrap().contains("user name"));
        assert!(hint("something odd").is_none());
        assert!(hint("decode error: other (received disconnect provider ultimatum)")
            .unwrap()
            .contains("closed the connection"));
    }
}
