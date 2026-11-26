//! Location of NexDesk files inside the user's configuration directory.
use std::path::PathBuf;

/// `$XDG_CONFIG_HOME/nexdesk/<file>`, falling back to `~/.config/nexdesk/<file>`.
pub fn config_file(file: &str) -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("nexdesk").join(file))
}
