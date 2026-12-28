//! Local history for Trade Intelligence "Check a trade" runs.
//!
//! Every successful ticker scan or full trade check is saved owner-only
//! (0600) so the user can reopen past reasoning — strategies that lined up,
//! saved slate mentions, plans, checks, live research and blind second
//! opinions — without calling AI providers again.

use crate::config::Config;
use crate::util::{format_eastern, now_iso, now_unix, truncate_chars, write_private_atomic};
use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;

/// Keep the newest N checks; enough for review without unbounded growth.
pub const HISTORY_LIMIT: usize = 50;

pub fn history_path(cfg: &Config) -> PathBuf {
    cfg.home.join("trade_check_history.json")
}

fn read_entries(cfg: &Config) -> Vec<Value> {
    let Ok(text) = fs::read_to_string(history_path(cfg)) else {
        return Vec::new();
    };
    let Ok(v) = serde_json::from_str::<Value>(&text) else {
        return Vec::new();
    };
    v.as_array()
        .map(|arr| {
            arr.iter()
                .filter(|e| e.get("id").and_then(|x| x.as_str()).is_some())
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

fn write_entries(cfg: &Config, entries: &[Value]) -> Result<(), String> {
    let body = serde_json::to_string_pretty(&Value::Array(entries.to_vec()))
        .map_err(|e| format!("could not serialize check history: {e}"))?;
    write_private_atomic(&history_path(cfg), body.as_bytes())
}

fn input_label(input: &Value, result: &Value) -> String {
    if let Some(t) = input["text"]
        .as_str()
        .map(str::trim)
        .filter(|t| !t.is_empty())
    {
        return truncate_chars(t, 120);
    }
    let sym = input["symbol"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| result["symbol"].as_str())
        .unwrap_or("");
    let has_plan = input.get("entry").and_then(|x| x.as_f64()).is_some()
        && input.get("target").and_then(|x| x.as_f64()).is_some();
    if !sym.is_empty() {
        if has_plan {
            format!("{sym} · full trade")
        } else {
            format!("{sym} · ticker scan")
        }
    } else {
        truncate_chars(result["headline"].as_str().unwrap_or("check"), 120)
    }
}

fn meta_from_entry(e: &Value) -> Value {
    json!({
        "id": e["id"],
        "saved_at": e["saved_at"],
        "saved_at_et": e["saved_at_et"],
        "mode": e["mode"],
        "symbol": e["symbol"],
        "verdict": e["verdict"],
        "score": e["score"],
        "headline": e["headline"],
        "last_price": e["last_price"],
        "input_label": e["input_label"],
        "input": e["input"],
    })
}

/// Save one completed check result. Returns its metadata (including `id`).
/// The stored copy also carries `history_id` / `history_saved_at`.
pub fn save_check(cfg: &Config, input: &Value, result: &Value) -> Result<Value, String> {
    let mut entries = read_entries(cfg);
    let now = now_unix();
    let base = (now * 1000.0).max(0.0) as u64;
    let mut id = format!("chk-{base}");
    let mut n = 1usize;
    while entries
        .iter()
        .any(|e| e.get("id").and_then(|x| x.as_str()) == Some(id.as_str()))
    {
        n += 1;
        id = format!("chk-{base}-{n}");
    }
    let saved_at = now_iso();
    let saved_at_et = format_eastern(now);
    let label = input_label(input, result);
    let mut stored = result.clone();
    if let Some(o) = stored.as_object_mut() {
        o.insert("history_id".into(), json!(id));
        o.insert("history_saved_at".into(), json!(saved_at));
    }
    let entry = json!({
        "id": id,
        "saved_at": saved_at,
        "saved_at_et": saved_at_et,
        "mode": result["mode"].as_str().unwrap_or("trade_check"),
        "symbol": result["symbol"],
        "verdict": result["verdict"],
        "score": result["score"],
        "headline": result["headline"],
        "last_price": result["last_price"],
        "input_label": label,
        "input": input,
        "result": stored,
    });
    entries.insert(0, entry.clone());
    entries.truncate(HISTORY_LIMIT);
    write_entries(cfg, &entries)?;
    Ok(meta_from_entry(&entry))
}

/// Newest-first metadata for the History list. Reading history never touches
/// the network or any AI provider.
pub fn list_checks(cfg: &Config) -> Value {
    let entries = read_entries(cfg);
    let history: Vec<Value> = entries.iter().map(meta_from_entry).collect();
    json!({
        "ok": true,
        "count": history.len(),
        "limit": HISTORY_LIMIT,
        "history": history,
        "note": "Saved locally on this computer; opening a saved check is a local read and never calls AI providers again.",
    })
}

/// Load one saved check (metadata + full stored result). No network/AI calls.
pub fn get_check(cfg: &Config, id: &str) -> Result<Value, String> {
    let id = id.trim();
    if id.is_empty() {
        return Err("missing saved check `id`".into());
    }
    let entries = read_entries(cfg);
    let Some(entry) = entries
        .iter()
        .find(|e| e.get("id").and_then(|x| x.as_str()) == Some(id))
    else {
        return Err(format!("unknown saved check `{id}`"));
    };
    let mut out = meta_from_entry(entry);
    if let Some(o) = out.as_object_mut() {
        o.insert("ok".into(), json!(true));
        o.insert("result".into(), entry["result"].clone());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn saves_lists_and_replays_owner_only_without_network() {
        let dir = tempdir().unwrap();
        let cfg = Config {
            home: dir.path().to_path_buf(),
            ..Config::from_env()
        };
        let input = json!({"text": "R"});
        let result = json!({
            "ok": true,
            "mode": "symbol_scan",
            "symbol": "R",
            "verdict": "ADJUST",
            "score": 83.0,
            "headline": "R: no knowledge-map strategy is live right now.",
            "last_price": 277.37,
            "research": {"status": "ok", "verdict": "CAUTION"}
        });
        let meta = save_check(&cfg, &input, &result).unwrap();
        let id = meta["id"].as_str().unwrap().to_string();
        assert!(id.starts_with("chk-"), "{id}");
        assert_eq!(meta["symbol"], "R");
        assert_eq!(meta["verdict"], "ADJUST");
        assert_eq!(meta["input_label"], "R");

        let listed = list_checks(&cfg);
        assert_eq!(listed["count"], 1);
        assert_eq!(listed["history"][0]["id"], id.as_str());
        assert!(listed["history"][0].get("result").is_none());

        let got = get_check(&cfg, &id).unwrap();
        assert_eq!(got["result"]["symbol"], "R");
        assert_eq!(got["result"]["research"]["verdict"], "CAUTION");
        assert_eq!(got["result"]["history_id"], id.as_str());
        assert!(get_check(&cfg, "chk-nope").is_err());

        // Newest first; full-trade labels distinguish plans from ticker scans.
        let meta2 = save_check(
            &cfg,
            &json!({"symbol": "F", "entry": 25, "target": 27}),
            &json!({"mode": "trade_check", "symbol": "F", "verdict": "GO"}),
        )
        .unwrap();
        assert_eq!(meta2["input_label"], "F · full trade");
        let listed = list_checks(&cfg);
        assert_eq!(listed["count"], 2);
        assert_eq!(listed["history"][0]["symbol"], "F");
        assert_eq!(listed["history"][1]["id"], id.as_str());

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(history_path(&cfg))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }
    }
}
