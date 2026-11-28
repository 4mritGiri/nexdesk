//! Session window size per connection: the window reopens the way it was last left
//! (size and maximized), in `~/.config/nexdesk/window-sizes`. Full-screen state is not stored
//! (that is the connection's own "Start in full screen" setting).

use std::path::PathBuf;

/// Entries kept (oldest dropped first).
const KEEP: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geometry {
    /// Logical size of the window's inside.
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
}

fn path() -> Option<PathBuf> {
    crate::settings::default_path().and_then(|p| p.parent().map(|d| d.join("window-sizes")))
}

fn parse(text: &str) -> Vec<(String, Geometry)> {
    text.lines()
        .filter_map(|l| {
            let mut it = l.split('\t');
            let name = it.next()?.to_string();
            let width = it.next()?.parse().ok()?;
            let height = it.next()?.parse().ok()?;
            let maximized = it.next()? == "1";
            ((320..=16384).contains(&width) && (200..=16384).contains(&height)).then_some((
                name,
                Geometry {
                    width,
                    height,
                    maximized,
                },
            ))
        })
        .collect()
}

fn render(list: &[(String, Geometry)]) -> String {
    list.iter()
        .map(|(n, g)| {
            format!(
                "{}\t{}\t{}\t{}\n",
                n.replace(['\t', '\n', '\r'], " "),
                g.width,
                g.height,
                g.maximized as u8
            )
        })
        .collect()
}

/// Last window geometry of connection `name`.
pub fn load(name: &str) -> Option<Geometry> {
    let text = std::fs::read_to_string(path()?).ok()?;
    parse(&text)
        .into_iter()
        .find(|(n, _)| n == name)
        .map(|(_, g)| g)
}

/// Remember the window geometry of connection `name`.
pub fn save(name: &str, g: Geometry) {
    let Some(p) = path() else { return };
    let name = name.replace(['\t', '\n', '\r'], " ");
    if name.trim().is_empty() {
        return;
    }
    let mut list = std::fs::read_to_string(&p)
        .map(|t| parse(&t))
        .unwrap_or_default();
    list.retain(|(n, _)| n != &name);
    list.push((name, g));
    if list.len() > KEEP {
        let drop = list.len() - KEEP;
        list.drain(..drop);
    }
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let tmp = p.with_extension("tmp");
    if std::fs::write(&tmp, render(&list)).is_ok() {
        let _ = std::fs::rename(tmp, p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_bad_lines() {
        let g = Geometry {
            width: 1600,
            height: 900,
            maximized: true,
        };
        let text = render(&[("SBL Desktop".into(), g)]) + "junk\nx\t10\t10\t0\n";
        let list = parse(&text);
        assert_eq!(list, vec![("SBL Desktop".to_string(), g)]);
    }
}
