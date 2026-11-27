//! Screens and the single table that describes the sidebar.
use nexdesk_core::logs::Kind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Connections,
    Devices,
    Remote,
    AddressBooks,
    Clients,
    Vault,
    Sessions,
    Logs(Kind),
    Settings,
}

impl Screen {
    pub fn title(self) -> &'static str {
        match self {
            Screen::Connections => "Connections",
            Screen::Devices => "Devices",
            Screen::Remote => "Remote Control",
            Screen::AddressBooks => "Address Books",
            Screen::Clients => "Custom Clients",
            Screen::Vault => "Vault",
            Screen::Sessions => "Sessions",
            Screen::Logs(Kind::Connection) => "Logs / Connection",
            Screen::Logs(Kind::File) => "Logs / File",
            Screen::Logs(Kind::Alarm) => "Logs / Alarm",
            Screen::Logs(Kind::Console) => "Logs / Console",
            Screen::Settings => "Settings",
        }
    }

    /// Page title and description for screens whose view does not draw its own header.
    pub fn page_heading(self) -> Option<(&'static str, &'static str)> {
        match self {
            Screen::Remote => Some((
                "Instant Remote Control",
                "Launch an encrypted session by Peer ID or IPv4, or share this computer.",
            )),
            Screen::AddressBooks => Some((
                "Address Books",
                "Group saved connections into shared directories.",
            )),
            Screen::Settings => Some(("Settings", "Appearance, defaults, security and vault.")),
            _ => None,
        }
    }

    /// Whether the header search box filters this screen.
    pub fn searchable(self) -> bool {
        matches!(
            self,
            Screen::Connections
                | Screen::Devices
                | Screen::Clients
                | Screen::Vault
                | Screen::Logs(_)
        )
    }
}

/// Which live counter a sidebar entry shows next to its label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Badge {
    Connections,
    Devices,
    Clients,
    Vault,
    ActiveSessions,
}

/// One sidebar entry.
#[derive(Debug, Clone, Copy)]
pub struct NavItem {
    pub screen: Screen,
    pub icon: &'static str,
    pub label: &'static str,
    /// One line shown in the collapsed sidebar's tooltip.
    pub hint: &'static str,
    pub badge: Option<Badge>,
}

const fn item(
    screen: Screen,
    icon: &'static str,
    label: &'static str,
    hint: &'static str,
    badge: Option<Badge>,
) -> NavItem {
    NavItem {
        screen,
        icon,
        label,
        hint,
        badge,
    }
}

/// Main destinations, in sidebar order.
pub const PRIMARY: [NavItem; 7] = [
    item(
        Screen::Connections,
        "connections",
        "Connections",
        "Saved remote desktops: connect, edit, ping or wake them.",
        Some(Badge::Connections),
    ),
    item(
        Screen::Devices,
        "devices",
        "Devices",
        "Reachability, latency and session history of your endpoints.",
        Some(Badge::Devices),
    ),
    item(
        Screen::Remote,
        "zap",
        "Remote Control",
        "Start a session by address, or share this computer.",
        None,
    ),
    item(
        Screen::AddressBooks,
        "book",
        "Address Books",
        "Group saved connections into directories.",
        None,
    ),
    item(
        Screen::Clients,
        "briefcase",
        "Custom Clients",
        "Client profiles with their own endpoints.",
        Some(Badge::Clients),
    ),
    item(
        Screen::Vault,
        "key",
        "Vault",
        "Encrypted passwords, tokens and 2FA codes.",
        Some(Badge::Vault),
    ),
    item(
        Screen::Sessions,
        "sessions",
        "Sessions",
        "Remote sessions that are running now.",
        Some(Badge::ActiveSessions),
    ),
];

/// Entries of the collapsible Logs group.
pub const LOGS: [NavItem; 4] = [
    item(
        Screen::Logs(Kind::Connection),
        "log-connection",
        "Connection",
        "Who connected where, and when.",
        None,
    ),
    item(
        Screen::Logs(Kind::File),
        "log-file",
        "File",
        "Files copied between computers.",
        None,
    ),
    item(
        Screen::Logs(Kind::Alarm),
        "log-alarm",
        "Alarm",
        "Warnings and failed attempts.",
        None,
    ),
    item(
        Screen::Logs(Kind::Console),
        "log-console",
        "Console",
        "Commands you ran and their results.",
        None,
    ),
];

pub const SETTINGS: NavItem = item(
    Screen::Settings,
    "settings",
    "Settings",
    "Appearance, defaults, security and vault.",
    None,
);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Navigation {
    pub screen: Screen,
}

impl Default for Navigation {
    fn default() -> Self {
        Self {
            screen: Screen::Connections,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nav_tables_have_unique_screens_and_titles() {
        let all: Vec<Screen> = PRIMARY
            .iter()
            .chain(LOGS.iter())
            .map(|i| i.screen)
            .collect();
        for (i, a) in all.iter().enumerate() {
            assert!(!a.title().is_empty());
            assert!(!all[i + 1..].contains(a), "{a:?} listed twice");
        }
    }

    #[test]
    fn screens_without_own_header_have_a_heading() {
        for s in [Screen::Remote, Screen::AddressBooks, Screen::Settings] {
            assert!(s.page_heading().is_some());
        }
        assert!(Screen::Vault.page_heading().is_none());
    }
}
