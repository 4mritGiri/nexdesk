//! Header sort button: what each screen can be ordered by. The order is kept in
//! [`Tables`](crate::components::table::Tables) under the screen's table id, so the column
//! headers of a table and the header menu always agree.

use crate::components::table::TableSort;
use crate::navigation::Screen;
use crate::screens::logs::{ALARM_SORT, CONN_TABLE, CONSOLE_SORT, FILE_TABLE};
use nexdesk_core::logs::Kind as LogKind;

/// Sort choices of one screen.
pub struct SortSpec {
    pub table: &'static str,
    pub heading: &'static str,
    /// Column key, label and icon of each choice.
    pub by: &'static [(&'static str, &'static str, &'static str)],
    /// Order used when the user has not picked one.
    pub default: Option<TableSort>,
}

const fn spec(
    table: &'static str,
    heading: &'static str,
    by: &'static [(&'static str, &'static str, &'static str)],
) -> SortSpec {
    SortSpec {
        table,
        heading,
        by,
        default: None,
    }
}

pub const SESSIONS_SORT: &str = "sessions";
pub const CLIENTS_SORT: &str = "clients";
pub const VAULT_SORT: &str = "vault";
pub const BOOKS_SORT: &str = "books";

/// Sort choices of `screen`; `None` where there is no list (Remote Control, Settings).
pub fn sort_spec(screen: Screen) -> Option<SortSpec> {
    Some(match screen {
        Screen::Connections => spec(
            "connections",
            "SORT CONNECTIONS BY",
            &[
                ("name", "Name", "sort"),
                ("endpoint", "Address", "network"),
                ("group", "Address book", "layers"),
                ("latency", "Response time", "activity"),
                ("keychain", "Saved password first", "key"),
            ],
        ),
        Screen::Devices => SortSpec {
            default: Some(TableSort::asc("name")),
            ..spec(
                "devices",
                "SORT DEVICES BY",
                &[
                    ("name", "Name", "sort"),
                    ("address", "IP address", "network"),
                    ("latency", "Latency", "activity"),
                    ("sessions", "Sessions", "sessions"),
                    ("status", "Status", "wifi"),
                    ("security", "Security", "shield"),
                ],
            )
        },
        Screen::Sessions => spec(
            SESSIONS_SORT,
            "SORT SESSIONS BY",
            &[
                ("name", "Name", "sort"),
                ("state", "Status", "activity"),
                ("elapsed", "Time connected", "sessions"),
            ],
        ),
        Screen::AddressBooks => spec(
            BOOKS_SORT,
            "SORT HOSTS BY",
            &[
                ("name", "Name", "sort"),
                ("host", "Address", "network"),
                ("user", "User", "user"),
            ],
        ),
        Screen::Clients => spec(
            CLIENTS_SORT,
            "SORT CLIENTS BY",
            &[
                ("name", "Name", "sort"),
                ("tier", "SLA tier", "shield"),
                ("region", "Region", "globe"),
                ("endpoints", "Endpoints", "monitor"),
            ],
        ),
        Screen::Vault => spec(
            VAULT_SORT,
            "SORT SECRETS BY",
            &[("title", "Name", "sort"), ("category", "Category", "tag")],
        ),
        Screen::Logs(LogKind::Connection) => spec(
            CONN_TABLE,
            "SORT EVENTS BY",
            &[
                ("time", "Time", "refresh"),
                ("event", "Event", "activity"),
                ("connection", "Connection", "connections"),
                ("computer", "Computer", "monitor"),
                ("user", "User", "user"),
            ],
        ),
        Screen::Logs(LogKind::File) => spec(
            FILE_TABLE,
            "SORT TRANSFERS BY",
            &[
                ("time", "Time", "refresh"),
                ("direction", "Direction", "move-horizontal"),
                ("size", "Size", "layers"),
                ("status", "Status", "check-circle"),
            ],
        ),
        Screen::Logs(LogKind::Alarm) => spec(
            ALARM_SORT,
            "SORT ALARMS BY",
            &[
                ("time", "Time", "refresh"),
                ("severity", "Severity", "shield"),
                ("title", "Title", "tag"),
                ("computer", "Computer", "monitor"),
            ],
        ),
        Screen::Logs(LogKind::Console) => SortSpec {
            default: Some(TableSort::asc("time")),
            ..spec(
                CONSOLE_SORT,
                "SORT CONSOLE BY",
                &[
                    ("time", "Time", "refresh"),
                    ("source", "Source", "terminal"),
                ],
            )
        },
        Screen::Remote | Screen::Settings => return None,
    })
}
