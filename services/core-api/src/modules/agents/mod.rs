//! Agents: agent_runs lifecycle + Tool Gateway (05 §4) + internal API (03 §4). NX-015.
pub mod gateway;
pub mod internal;
pub mod runs;

/// `may_spawn` from agents/<name>/agent.yaml (05 §1). A unit test checks this table against the
/// YAML files so the two cannot drift.
pub const MAY_SPAWN: &[(&str, &[&str])] = &[
    (
        "orchestrator",
        &[
            "business-director",
            "growth-director",
            "creative-director",
            "quality-director",
            "revenue-director",
            "operations-director",
        ],
    ),
    ("business-director", &["research-specialist"]),
    ("research-specialist", &[]),
    ("growth-director", &["seo-specialist"]),
    ("seo-specialist", &[]),
    ("creative-director", &[]),
    ("quality-director", &["qa-specialist"]),
    ("qa-specialist", &[]),
    ("revenue-director", &[]),
    ("operations-director", &[]),
];

pub fn may_spawn(parent: &str, child: &str) -> bool {
    MAY_SPAWN
        .iter()
        .find(|(p, _)| *p == parent)
        .is_some_and(|(_, kids)| kids.contains(&child))
}

pub use nexora_types::AGENTS;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn may_spawn_matches_agent_yaml() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../agents");
        let mut seen = 0;
        for entry in std::fs::read_dir(&root).expect("agents/ dir") {
            let p = entry.unwrap().path().join("agent.yaml");
            if !p.exists() {
                continue;
            }
            let y: serde_yaml::Value = serde_yaml::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
            let name = y["name"].as_str().unwrap().to_string();
            let kids: Vec<String> = y["may_spawn"]
                .as_sequence()
                .map(|s| s.iter().map(|v| v.as_str().unwrap().to_string()).collect())
                .unwrap_or_default();
            let table = MAY_SPAWN
                .iter()
                .find(|(n, _)| *n == name)
                .unwrap_or_else(|| panic!("{name} missing in MAY_SPAWN"));
            let mut a: Vec<&str> = kids.iter().map(String::as_str).collect();
            let mut b: Vec<&str> = table.1.to_vec();
            a.sort();
            b.sort();
            assert_eq!(a, b, "may_spawn drift for {name}");
            seen += 1;
        }
        assert!(seen >= 7, "expected the v1 agent.yaml files, saw {seen}");
    }
}
