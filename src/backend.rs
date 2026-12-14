use super::*;
use std::collections::BTreeMap;
#[derive(serde::Serialize, serde::Deserialize, Default)]
pub struct Snapshot {
    pub observed: BTreeMap<String, String>,
    pub live: bool,
    pub enabled: bool,
    pub starting: bool,
    pub error: String,
    pub rates: BTreeMap<u32, [u64; 2]>,
    pub meter: bool,
}
pub fn tick(
    slot: &mut Option<Router>,
    nets: &Nets,
    cfg: &Settings,
    health: &BTreeMap<String, bool>,
    mut enabled: bool,
) -> Snapshot {
    let mut engine = slot.take();
    let mut error = String::new();
    let rules = cfg.effective(nets, health);
    let pool = if cfg.combine {
        cfg.members(nets, health)
    } else {
        vec![]
    };
    let available = !nets.is_empty() && (!cfg.combine || !pool.is_empty());
    let limits = limit::limits(cfg, nets, &rules);
    if let Some(r) = &mut engine {
        if let Ok(Some(code)) = r.child.try_wait() {
            enabled = false;
            error = format!("Routing stopped ({code}): {}", r.error(true));
        }
    }
    if !enabled
        || !available
        || engine.as_ref().is_some_and(|r| {
            r.plan.links != links(&nets) || r.plan.limits != limits || r.plan.pool != pool
        })
    {
        engine = None;
    }
    if enabled && engine.is_none() && available {
        match Plan::build(nets, &rules, limits, pool)
            .and_then(|p| Router::run(p, std::env::current_exe()?.with_file_name("sing-box.exe")))
        {
            Ok(r) => engine = Some(r),
            Err(e) => {
                enabled = false;
                error = e.to_string();
            }
        }
    }
    let mut observed = std::collections::BTreeMap::<String, String>::new();
    let mut live = false;
    if let Some(r) = &mut engine {
        if r.ready() {
            let changed: Vec<_> = rules
                .iter()
                .filter(|(path, val)| {
                    path.as_str() != "*" && (r.first || r.plan.rules.get(*path) != Some(*val))
                })
                .map(|(p, _)| p.clone())
                .collect();
            match r.plan.apply(&rules).and_then(|_| r.plan.flows()) {
                Ok(flows) => {
                    live = true;
                    r.first = false;
                    if !changed.is_empty() {
                        let now = apps(Default::default(), 1.);
                        let pids: Vec<u32> = changed
                            .iter()
                            .filter_map(|p| now.get(p))
                            .flat_map(|a| a.pids.iter().copied())
                            .collect();
                        if let Err(e) = sockets::reconnect(&pids, &nets) {
                            error = format!("Reconnect failed: {e}");
                        }
                    }
                    for c in flows {
                        if let Some(path) = flow_path(&c) {
                            let nic = c["chains"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .filter_map(|v| {
                                    v.as_str()?.strip_prefix("nic")?.parse::<usize>().ok()
                                })
                                .next();
                            let name = nic
                                .and_then(|i| r.plan.links.values().nth(i))
                                .map(String::as_str)
                                .or_else(|| r.plan.limits.get(path).map(|v| v.3.as_str()))
                                .unwrap_or(if cfg.combine { "Combine" } else { "Windows" });
                            observed.insert(path.into(), name.into());
                        }
                    }
                }
                Err(e) => error = format!("Cannot update routing: {e}"),
            }
        }
        let detail = r.error(false);
        if !live && r.started.elapsed() > Duration::from_secs(15) {
            error = format!("Windows did not select SplitterTun. {detail}");
            enabled = false;
            engine = None;
        } else if !detail.is_empty() {
            error = detail;
        }
    }

    let starting = engine.is_some() && !live;
    *slot = engine;
    Snapshot {
        observed,
        live,
        enabled,
        starting,
        error,
        ..Default::default()
    }
}
