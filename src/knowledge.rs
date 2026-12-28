//! Trading knowledge map: the "mind map" that drives the trade orchestrator.
//!
//! Every node is a sourced piece of trading knowledge. Nodes with a `rule` are
//! machine-checked against a map of numeric facts; strategies are data too
//! (`when` conditions plus a volatility-scaled plan). The built-in map ships in
//! `knowledge/trading_map.json`; users add or override nodes by dropping JSON
//! files in `~/.investor-mcp/knowledge/` without touching Rust.

use crate::config::Config;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

const BUILTIN: &str = include_str!("../knowledge/trading_map.json");

/// Numeric facts by name. Booleans are 0/1; an absent key means "unknown".
pub type Facts = BTreeMap<String, f64>;

/// Facts that exist for every historical day, so strategies may use them.
pub const TECH_FACTS: &[&str] = &[
    "price",
    "atr",
    "atr_pct",
    "rsi14",
    "rsi2",
    "rvol",
    "price_vs_sma20_atr",
    "price_vs_sma50_pct",
    "price_vs_sma200_pct",
    "trend_stacked",
    "ret_5d_pct",
    "ret_1mo_pct",
    "dist_high20_atr",
    "range_pos_5d",
    "avg_range_20d",
    "dollar_volume_m",
    "spy_vs_sma50_pct",
    "spy_vs_sma200_pct",
];

/// Facts that only exist for a concrete plan being judged today.
pub const PLAN_FACTS: &[&str] = &[
    "rr",
    "breakeven_win_pct",
    "stop_atr",
    "target_atr",
    "target_reach",
    "stop_pct",
    "target_dollars",
    "stop_dollars",
    "hold_sessions",
    "chase_atr",
    "cost_pct_of_target",
    "risk_pct_account",
    "position_pct_account",
    "spread_pct_of_target",
    "halted",
    "earnings_conflict",
    "news_negative",
    "hist_trades",
    "hist_avg_r",
    "hist_t",
    "hist_win_pct",
    "hist_both_halves",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Op {
    #[serde(rename = ">")]
    Gt,
    #[serde(rename = ">=")]
    Ge,
    #[serde(rename = "<")]
    Lt,
    #[serde(rename = "<=")]
    Le,
    #[serde(rename = "between")]
    Between,
    #[serde(rename = "is_true")]
    IsTrue,
    #[serde(rename = "is_false")]
    IsFalse,
}

fn compare(op: Op, x: f64, value: Option<f64>, value2: Option<f64>) -> bool {
    let v = value.unwrap_or(0.0);
    match op {
        Op::Gt => x > v,
        Op::Ge => x >= v,
        Op::Lt => x < v,
        Op::Le => x <= v,
        Op::Between => x >= v && x <= value2.unwrap_or(v),
        Op::IsTrue => x > 0.5,
        Op::IsFalse => x < 0.5,
    }
}

fn valid_operands(op: Op, value: Option<f64>, value2: Option<f64>) -> bool {
    match op {
        Op::IsTrue | Op::IsFalse => true,
        Op::Between => matches!((value, value2), (Some(a), Some(b)) if a <= b),
        _ => value.is_some(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    /// Failing means "do not take this trade".
    Block,
    /// Failing means "change the plan first".
    Warn,
    /// Context only.
    Info,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Rule {
    pub fact: String,
    pub op: Op,
    #[serde(default)]
    pub value: Option<f64>,
    #[serde(default)]
    pub value2: Option<f64>,
    pub severity: Severity,
    #[serde(default = "one")]
    pub weight: f64,
    /// An unknown required fact caps the rating: missing data is not a pass.
    #[serde(default)]
    pub required: bool,
    pub pass: String,
    pub fail: String,
}

fn one() -> f64 {
    1.0
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Source {
    pub title: String,
    #[serde(default)]
    pub url: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Branch {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub summary: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Node {
    pub id: String,
    pub branch: String,
    pub label: String,
    pub basis: String,
    pub claim: String,
    #[serde(default)]
    pub why: String,
    #[serde(default)]
    pub sources: Vec<Source>,
    #[serde(default)]
    pub caveat: String,
    #[serde(default)]
    pub rule: Option<Rule>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Condition {
    pub fact: String,
    pub op: Op,
    #[serde(default)]
    pub value: Option<f64>,
    #[serde(default)]
    pub value2: Option<f64>,
    pub label: String,
}

impl Condition {
    /// Unknown facts never satisfy a condition.
    pub fn holds(&self, fact: Option<f64>) -> bool {
        fact.is_some_and(|x| compare(self.op, x, self.value, self.value2))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Setup {
    Limit,
    Breakout,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PlanTemplate {
    pub setup: Setup,
    /// Entry offset in ATRs from the anchor (`close` or `high20`).
    pub entry_atr: f64,
    #[serde(default)]
    pub from: Option<String>,
    pub stop_atr: f64,
    pub target_atr: f64,
    pub hold: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Strategy {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub branch: String,
    pub summary: String,
    pub why_better: String,
    pub basis: String,
    #[serde(default)]
    pub sources: Vec<Source>,
    #[serde(default)]
    pub caveat: String,
    pub when: Vec<Condition>,
    pub plan: PlanTemplate,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct KnowledgeMap {
    pub version: u32,
    pub title: String,
    pub branches: Vec<Branch>,
    pub nodes: Vec<Node>,
    pub strategies: Vec<Strategy>,
    #[serde(default)]
    pub user_files: Vec<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Default, Deserialize)]
struct Overlay {
    #[serde(default)]
    branches: Vec<Branch>,
    #[serde(default)]
    nodes: Vec<Node>,
    #[serde(default)]
    strategies: Vec<Strategy>,
    #[serde(default)]
    disable: Vec<String>,
}

pub fn knowledge_dir(cfg: &Config) -> PathBuf {
    cfg.home.join("knowledge")
}

fn check_node(n: &Node, branches: &[Branch]) -> Result<(), String> {
    if n.id.trim().is_empty() {
        return Err("a node has an empty id".into());
    }
    if !branches.iter().any(|b| b.id == n.branch) {
        return Err(format!(
            "node '{}' uses unknown branch '{}'",
            n.id, n.branch
        ));
    }
    if let Some(r) = &n.rule {
        if !TECH_FACTS.contains(&r.fact.as_str()) && !PLAN_FACTS.contains(&r.fact.as_str()) {
            return Err(format!("node '{}' uses unknown fact '{}'", n.id, r.fact));
        }
        if !valid_operands(r.op, r.value, r.value2) {
            return Err(format!("node '{}' has a rule with missing values", n.id));
        }
        if !(r.weight >= 0.0 && r.weight.is_finite()) {
            return Err(format!("node '{}' has an invalid weight", n.id));
        }
    }
    Ok(())
}

fn check_strategy(s: &Strategy) -> Result<(), String> {
    if s.id.trim().is_empty() || s.when.is_empty() {
        return Err(format!("strategy '{}' needs an id and conditions", s.id));
    }
    for c in &s.when {
        // Plan-only facts have no history, so a strategy using one could never
        // be replayed. Reject it instead of silently reporting no evidence.
        if !TECH_FACTS.contains(&c.fact.as_str()) {
            return Err(format!(
                "strategy '{}' condition '{}' is not a price-history fact",
                s.id, c.fact
            ));
        }
        if !valid_operands(c.op, c.value, c.value2) {
            return Err(format!(
                "strategy '{}' has a condition with missing values",
                s.id
            ));
        }
    }
    let p = &s.plan;
    let ok = p.stop_atr > 0.0
        && p.stop_atr <= 10.0
        && p.target_atr > 0.0
        && p.target_atr <= 20.0
        && p.entry_atr.abs() <= 5.0
        && (1..=20).contains(&p.hold)
        && matches!(p.from.as_deref(), None | Some("close") | Some("high20"));
    if !ok {
        return Err(format!("strategy '{}' has an out-of-range plan", s.id));
    }
    Ok(())
}

fn upsert<T>(list: &mut Vec<T>, item: T, same: impl Fn(&T, &T) -> bool) {
    match list.iter().position(|x| same(x, &item)) {
        Some(i) => list[i] = item,
        None => list.push(item),
    }
}

pub fn builtin() -> KnowledgeMap {
    serde_json::from_str(BUILTIN).expect("built-in knowledge map is valid (covered by tests)")
}

/// Built-in map plus every valid user file, in file-name order. A bad file or
/// node is reported in `warnings` and skipped; the rest still loads.
pub fn load(cfg: &Config) -> KnowledgeMap {
    let mut map = builtin();
    let mut files: Vec<PathBuf> = fs::read_dir(knowledge_dir(cfg))
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "json"))
                .collect()
        })
        .unwrap_or_default();
    files.sort();
    for path in files {
        let name = path
            .file_name()
            .map(|x| x.to_string_lossy().to_string())
            .unwrap_or_default();
        let parsed = fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|t| serde_json::from_str::<Overlay>(&t).map_err(|e| e.to_string()));
        let overlay = match parsed {
            Ok(o) => o,
            Err(e) => {
                map.warnings.push(format!("{name} skipped: {e}"));
                continue;
            }
        };
        for b in overlay.branches {
            upsert(&mut map.branches, b, |a, b| a.id == b.id);
        }
        for n in overlay.nodes {
            match check_node(&n, &map.branches) {
                Ok(()) => upsert(&mut map.nodes, n, |a, b| a.id == b.id),
                Err(e) => map.warnings.push(format!("{name}: {e}")),
            }
        }
        for s in overlay.strategies {
            match check_strategy(&s) {
                Ok(()) => upsert(&mut map.strategies, s, |a, b| a.id == b.id),
                Err(e) => map.warnings.push(format!("{name}: {e}")),
            }
        }
        for id in overlay.disable {
            let before = map.nodes.len() + map.strategies.len();
            map.nodes.retain(|n| n.id != id);
            map.strategies.retain(|s| s.id != id);
            if before == map.nodes.len() + map.strategies.len() {
                map.warnings
                    .push(format!("{name}: nothing to disable with id '{id}'"));
            }
        }
        map.user_files.push(name);
    }
    map
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Status {
    Pass,
    Fail,
    Unknown,
}

#[derive(Clone, Debug, Serialize)]
pub struct Check {
    pub node: String,
    pub branch: String,
    pub label: String,
    pub status: Status,
    pub severity: Severity,
    pub weight: f64,
    pub required: bool,
    pub message: String,
}

fn fmt_num(x: f64) -> String {
    let s = if x.abs() >= 100.0 {
        format!("{x:.0}")
    } else if x.abs() >= 10.0 {
        format!("{x:.1}")
    } else {
        format!("{x:.2}")
    };
    let t = if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.')
    } else {
        &s
    };
    if t == "-0" {
        "0".into()
    } else {
        t.into()
    }
}

/// Replace `{fact}` with its value; unknown facts render as "n/a".
fn render(template: &str, facts: &Facts) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        let Some(len) = rest[open..].find('}') else {
            break;
        };
        out.push_str(&rest[..open]);
        match facts.get(&rest[open + 1..open + len]) {
            Some(x) => out.push_str(&fmt_num(*x)),
            None => out.push_str("n/a"),
        }
        rest = &rest[open + len + 1..];
    }
    out.push_str(rest);
    out
}

/// Run every rule in the map against the facts.
pub fn evaluate(map: &KnowledgeMap, facts: &Facts) -> Vec<Check> {
    map.nodes
        .iter()
        .filter_map(|n| {
            let r = n.rule.as_ref()?;
            let (status, message) = match facts.get(&r.fact).filter(|x| x.is_finite()) {
                None => (
                    Status::Unknown,
                    format!("Not checked: no data for \"{}\".", n.label),
                ),
                Some(x) if compare(r.op, *x, r.value, r.value2) => {
                    (Status::Pass, render(&r.pass, facts))
                }
                Some(_) => (Status::Fail, render(&r.fail, facts)),
            };
            Some(Check {
                node: n.id.clone(),
                branch: n.branch.clone(),
                label: n.label.clone(),
                status,
                severity: r.severity,
                weight: r.weight,
                required: r.required,
                message,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn cfg_at(home: &std::path::Path) -> Config {
        let mut c = Config::from_env();
        c.home = home.to_path_buf();
        c
    }

    #[test]
    fn builtin_map_is_valid_and_sourced() {
        let m = builtin();
        let mut ids = std::collections::HashSet::new();
        for n in &m.nodes {
            check_node(n, &m.branches).unwrap();
            assert!(ids.insert(n.id.clone()), "duplicate id {}", n.id);
            if matches!(n.basis.as_str(), "research" | "regulation") {
                assert!(!n.sources.is_empty(), "{} needs a source", n.id);
            }
            for s in &n.sources {
                assert!(s.url.starts_with("https://"), "{}", n.id);
            }
        }
        for s in &m.strategies {
            check_strategy(s).unwrap();
            assert!(ids.insert(s.id.clone()), "duplicate id {}", s.id);
        }
    }

    #[test]
    fn templates_only_use_known_facts() {
        for n in builtin().nodes {
            let Some(r) = n.rule else { continue };
            for t in [r.pass, r.fail] {
                for part in t.split('{').skip(1) {
                    let key = part.split('}').next().unwrap();
                    assert!(
                        TECH_FACTS.contains(&key) || PLAN_FACTS.contains(&key),
                        "{}: unknown {{{key}}}",
                        n.id
                    );
                }
            }
        }
    }

    #[test]
    fn missing_facts_are_unknown_not_pass() {
        let checks = evaluate(&builtin(), &Facts::new());
        assert!(!checks.is_empty());
        assert!(checks.iter().all(|c| c.status == Status::Unknown));
    }

    #[test]
    fn user_files_add_override_disable_and_report_errors() {
        let dir = tempdir().unwrap();
        let cfg = cfg_at(dir.path());
        fs::create_dir_all(knowledge_dir(&cfg)).unwrap();
        fs::write(
            knowledge_dir(&cfg).join("a.json"),
            r#"{"nodes":[
                {"id":"mine","branch":"risk","label":"Mine","basis":"practitioner","claim":"c",
                 "rule":{"fact":"atr_pct","op":"<=","value":6,"severity":"warn","pass":"ok {atr_pct}","fail":"no"}},
                {"id":"bad","branch":"risk","label":"Bad","basis":"x","claim":"c",
                 "rule":{"fact":"moon_phase","op":">","value":1,"severity":"warn","pass":"","fail":""}}],
              "disable":["wash-sale","nope"]}"#,
        )
        .unwrap();
        fs::write(knowledge_dir(&cfg).join("b.json"), "{not json").unwrap();
        let m = load(&cfg);
        assert!(m.nodes.iter().any(|n| n.id == "mine"));
        assert!(!m.nodes.iter().any(|n| n.id == "bad" || n.id == "wash-sale"));
        assert_eq!(m.warnings.len(), 3, "{:?}", m.warnings);
        let facts = Facts::from([("atr_pct".to_string(), 2.5)]);
        let c = evaluate(&m, &facts);
        let mine = c.iter().find(|c| c.node == "mine").unwrap();
        assert_eq!(mine.message, "ok 2.5");
    }

    #[test]
    fn strategies_cannot_use_facts_without_history() {
        let mut s = builtin().strategies[0].clone();
        s.when[0].fact = "earnings_conflict".into();
        assert!(check_strategy(&s).is_err());
    }

    #[test]
    fn number_formatting() {
        assert_eq!(fmt_num(100.0), "100");
        assert_eq!(fmt_num(30.0), "30");
        assert_eq!(fmt_num(1.50), "1.5");
        assert_eq!(fmt_num(-0.001), "0");
    }
}
