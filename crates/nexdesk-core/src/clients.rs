//! Custom clients: the organisations whose endpoints an operator manages.
//! Stored in `~/.config/nexdesk/clients`, one tab separated line per client:
//! `name, tier, contact, region, host, endpoints`.
use std::io;
use std::path::{Path, PathBuf};

/// Service level agreed with a client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tier {
    #[default]
    Enterprise,
    Managed,
    Retainer,
}

impl Tier {
    pub const ALL: [Tier; 3] = [Tier::Enterprise, Tier::Managed, Tier::Retainer];

    pub fn label(self) -> &'static str {
        match self {
            Tier::Enterprise => "Enterprise SLA",
            Tier::Managed => "Managed",
            Tier::Retainer => "Retainer",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Tier::Enterprise => "enterprise",
            Tier::Managed => "managed",
            Tier::Retainer => "retainer",
        }
    }

    fn from_key(key: &str) -> Tier {
        Tier::ALL
            .into_iter()
            .find(|t| t.key() == key)
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Client {
    pub name: String,
    pub tier: Tier,
    pub contact: String,
    pub region: String,
    pub host: String,
    pub endpoints: u32,
}

#[derive(Debug, Clone, Default)]
pub struct Clients {
    pub items: Vec<Client>,
    path: Option<PathBuf>,
}

pub fn default_path() -> Option<PathBuf> {
    crate::paths::config_file("clients")
}

fn clean(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .trim()
        .to_string()
}

impl Clients {
    pub fn in_memory() -> Self {
        Self::default()
    }

    pub fn load(path: &Path) -> Self {
        let mut items = Vec::new();
        if let Ok(text) = std::fs::read_to_string(path) {
            for line in text.lines() {
                let f: Vec<&str> = line.split('\t').collect();
                let name = clean(f.first().copied().unwrap_or(""));
                if name.is_empty() || items.iter().any(|c: &Client| c.name == name) {
                    continue;
                }
                let field = |i: usize| clean(f.get(i).copied().unwrap_or(""));
                items.push(Client {
                    name,
                    tier: Tier::from_key(&field(1)),
                    contact: field(2),
                    region: field(3),
                    host: field(4),
                    endpoints: field(5).parse().unwrap_or(0),
                });
            }
        }
        Self {
            items,
            path: Some(path.to_path_buf()),
        }
    }

    fn save(&self) -> io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut s = String::new();
        for c in &self.items {
            s.push_str(&format!(
                "{}\t{}\t{}\t{}\t{}\t{}\n",
                c.name,
                c.tier.key(),
                c.contact,
                c.region,
                c.host,
                c.endpoints
            ));
        }
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, s)?;
        std::fs::rename(tmp, path)
    }

    /// Validate and store a new client.
    pub fn add(&mut self, mut client: Client) -> Result<(), &'static str> {
        client.name = clean(&client.name);
        client.contact = clean(&client.contact);
        client.region = clean(&client.region);
        client.host = clean(&client.host);
        if client.name.is_empty() {
            return Err("Name is empty");
        }
        if client.host.is_empty() {
            return Err("Primary host is empty");
        }
        if self
            .items
            .iter()
            .any(|c| c.name.eq_ignore_ascii_case(&client.name))
        {
            return Err("A client with this name already exists");
        }
        self.items.push(client);
        self.save().map_err(|_| "Could not save clients")
    }

    pub fn remove(&mut self, name: &str) {
        self.items.retain(|c| c.name != name);
        let _ = self.save();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(name: &str) -> Client {
        Client {
            name: name.into(),
            host: "10.0.0.1".into(),
            endpoints: 3,
            ..Client::default()
        }
    }

    #[test]
    fn add_rejects_empty_and_duplicate_names() {
        let mut c = Clients::in_memory();
        assert!(c.add(sample("  ")).is_err());
        assert!(c.add(sample("Acme")).is_ok());
        assert!(c.add(sample("acme")).is_err());
        assert_eq!(c.items.len(), 1);
    }

    #[test]
    fn add_requires_a_host() {
        let mut c = Clients::in_memory();
        let mut client = sample("Acme");
        client.host.clear();
        assert!(c.add(client).is_err());
    }

    #[test]
    fn round_trips_through_disk() {
        let dir = std::env::temp_dir().join(format!("nexdesk-clients-{}", std::process::id()));
        let path = dir.join("clients");
        let mut c = Clients::load(&path);
        let mut a = sample("Acme\tCorp");
        a.tier = Tier::Managed;
        a.contact = "Ann".into();
        c.add(a).unwrap();
        let back = Clients::load(&path);
        assert_eq!(back.items.len(), 1);
        assert_eq!(back.items[0].name, "Acme Corp");
        assert_eq!(back.items[0].tier, Tier::Managed);
        assert_eq!(back.items[0].endpoints, 3);
        let _ = std::fs::remove_dir_all(dir);
    }
}
