use crate::{Nets, Rules};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap as Map, BTreeSet},
    time::{SystemTime, UNIX_EPOCH},
};
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Rule {
    pub id: String,
    pub name: String,
    pub backup: String,
    pub strict: bool,
    pub until: u64,
    pub down: u32,
    pub up: u32,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub profile: String,
    pub profiles: Map<String, Map<String, Rule>>,
    pub favorites: BTreeSet<String>,
    pub units: String,
    pub close: bool,
    pub startup: bool,
    pub restore: bool,
    pub enabled: bool,
    pub combine: bool,
    pub test_servers: Map<String, String>,
    pub selected: Option<BTreeSet<String>>,
    pub eco: bool,
    pub notifications: bool,
    pub updates: bool,
    pub health: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            profile: "Default".into(),
            profiles: Map::from([("Default".into(), Map::new())]),
            favorites: BTreeSet::new(),
            units: "Auto".into(),
            close: false,
            startup: false,
            restore: false,
            enabled: false,
            combine: false,
            selected: None,
            test_servers: Map::new(),
            eco: true,
            notifications: true,
            updates: true,
            health: true,
        }
    }
}
impl Settings {
    pub fn members(&self, nets: &Nets, health: &Map<String, bool>) -> Vec<u32> {
        nets.iter()
            .filter(|(id, _)| {
                self.selected.as_ref().is_none_or(|set| set.contains(*id))
                    && (!self.health || health.get(*id) != Some(&false))
            })
            .map(|(_, n)| n.index)
            .collect()
    }
    pub fn expire(&mut self) -> bool {
        let mut changed = false;
        for p in self.profiles.values_mut() {
            let old = p.len();
            p.retain(|_, v| v.until == 0 || v.until > now());
            changed |= old != p.len()
        }
        changed
    }
    pub fn effective(&self, nets: &Nets, health: &Map<String, bool>) -> Rules {
        if self.combine {
            return Rules::new();
        }
        let available =
            |id: &str| nets.contains_key(id) && (!self.health || health.get(id) != Some(&false));
        let mut out = Rules::new();
        for (path, r) in &self.profiles[&self.profile] {
            let id = if available(&r.id) {
                &r.id
            } else if available(&r.backup) {
                &r.backup
            } else if r.strict && path != "*" {
                out.insert(path.clone(), ("reject".into(), "Blocked".into()));
                continue;
            } else {
                continue;
            };
            out.insert(path.clone(), (id.clone(), nets[id].name.clone()));
        }
        out
    }
}
#[test]
fn failover() {
    let mut s = Settings::default();
    let mut n = Nets::new();
    let mut h = Map::new();
    for id in ["wifi", "lan"] {
        n.entry(id.to_string()).or_default();
    }
    s.profiles.get_mut("Default").unwrap().insert(
        "app".into(),
        Rule {
            id: "wifi".into(),
            backup: "lan".into(),
            strict: true,
            ..Default::default()
        },
    );
    assert_eq!(s.effective(&n, &h)["app"].0, "wifi");
    h.insert("wifi".to_string(), false);
    assert_eq!(s.effective(&n, &h)["app"].0, "lan");
    n.remove("lan");
    assert_eq!(s.effective(&n, &h)["app"].0, "reject");
    s.profiles
        .get_mut("Default")
        .unwrap()
        .get_mut("app")
        .unwrap()
        .until = 1;
    assert!(s.expire());
    assert!(s.effective(&n, &h).is_empty());
}

#[test]
fn saved_test_servers_survive_restart() {
    let mut cfg: Settings = serde_json::from_str("{}").unwrap();
    cfg.test_servers
        .insert("Office".into(), "https://example.org/backend/".into());
    cfg.test_servers
        .insert("Gateway".into(), "192.168.1.1".into());
    let loaded: Settings = serde_json::from_slice(&serde_json::to_vec(&cfg).unwrap()).unwrap();
    assert_eq!(loaded.test_servers, cfg.test_servers);
}
