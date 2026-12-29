//! Shadow performance tracking for every generated strategy play.
//!
//! Every play in every slate is recorded in an append-only ledger regardless
//! of whether the user actually took it, then evaluated against public daily
//! bars (fill on the session day, conservative stop-first ordering, 50% at
//! target 1, stop to breakeven after target 1, remainder at target 2 or time
//! exit on `exit_by`). This is a daily-bar approximation — not actual fills.

use crate::config::Config;
use crate::http::HttpClient;
use crate::indicators::Bar;
use crate::util::{
    date_add_days, days_between, eastern_time, format_eastern, format_iso, now_iso, round_to,
    truncate_chars,
};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::PathBuf;

pub const RISK_PER_PLAY_PCT: f64 = 1.0;
pub const EXAMPLE_ACCOUNT: f64 = 10_000.0;

pub struct StrategyMeta {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub route: &'static str,
    pub static_page: &'static str,
}

pub fn strategies_dir(cfg: &Config) -> PathBuf {
    cfg.home.join("strategies")
}

pub fn strategy_dir(cfg: &Config, strategy_id: &str) -> PathBuf {
    strategies_dir(cfg).join(strategy_id)
}

pub fn ledger_path(cfg: &Config, strategy_id: &str) -> PathBuf {
    strategy_dir(cfg, strategy_id).join("ledger.jsonl")
}

fn f(v: &Value, path: &[&str]) -> f64 {
    let mut cur = v;
    for key in path {
        match cur.get(*key) {
            Some(x) => cur = x,
            None => return 0.0,
        }
    }
    cur.as_f64().unwrap_or(0.0)
}

fn s<'a>(v: &'a Value, path: &[&str]) -> &'a str {
    let mut cur = v;
    for key in path {
        match cur.get(*key) {
            Some(x) => cur = x,
            None => return "",
        }
    }
    cur.as_str().unwrap_or("")
}

fn ensure_private_dir(dir: &std::path::Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("could not create {}: {e}", dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

fn ledger_key(session: &str, play: &Value) -> String {
    format!("{session}|{}|{}", s(play, &["symbol"]), s(play, &["style"]))
}

/// Append every play of a slate to the strategy ledger, deduplicated by
/// session, symbol and style, so a refresh does not inflate history. Play ids
/// are only positions in a slate: keying on them silently dropped any new pick
/// that a refresh put in an already-used position.
/// Returns the number of newly added play records.
pub fn record_slate(cfg: &Config, strategy_id: &str, slate: &Value) -> Result<usize, String> {
    let session_date = s(slate, &["session_date"]);
    if session_date.len() != 10 {
        return Err("slate has no valid session_date".into());
    }
    let slate_generated_at = s(slate, &["generated_at"]).to_string();
    let plays = slate["plays"].as_array().cloned().unwrap_or_default();
    if plays.is_empty() {
        return Ok(0);
    }
    let path = ledger_path(cfg, strategy_id);
    if let Some(parent) = path.parent() {
        ensure_private_dir(parent)?;
    }
    let mut existing: HashSet<String> = HashSet::new();
    if let Ok(text) = fs::read_to_string(&path) {
        for line in text.lines() {
            if let Ok(v) = serde_json::from_str::<Value>(line) {
                existing.insert(ledger_key(s(&v, &["session_date"]), &v));
            }
        }
    }
    let recorded_at = now_iso();
    let mut append = String::new();
    let mut added = 0usize;
    for p in &plays {
        let pid = s(p, &["id"]).to_string();
        if pid.is_empty() {
            continue;
        }
        let key = ledger_key(session_date, p);
        if existing.contains(&key) {
            continue;
        }
        let record = json!({
            "strategy": strategy_id,
            "session_date": session_date,
            "slate_generated_at": slate_generated_at,
            "recorded_at": recorded_at,
            "play_id": pid,
            "rank": p["rank"],
            "symbol": s(p, &["symbol"]),
            "asset_type": s(p, &["asset_type"]),
            "direction": s(p, &["direction"]),
            "style": s(p, &["style"]),
            "slot": s(p, &["slot"]),
            "timing": s(p, &["timing"]),
            "grade": s(p, &["grade"]),
            "conviction": p["conviction"].as_f64().unwrap_or(0.0),
            "thesis": truncate_chars(s(p, &["thesis"]), 300),
            "entry": {
                "type": s(p, &["entry", "type"]),
                "low": f(p, &["entry", "low"]),
                "high": f(p, &["entry", "high"]),
                "trigger": p["entry"]["trigger"].clone(),
                "reference": f(p, &["entry", "reference"]),
            },
            "stop": f(p, &["stop"]),
            "target_1": f(p, &["target_1"]),
            "target_2": f(p, &["target_2"]),
            "exit_by": s(p, &["exit_by"]),
            "horizon_days": p["horizon_days"].clone(),
            "earnings": p.get("earnings").cloned().unwrap_or(Value::Null),
        });
        append.push_str(&record.to_string());
        append.push('\n');
        existing.insert(key);
        added += 1;
    }
    if added > 0 {
        let mut opts = fs::OpenOptions::new();
        opts.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts
            .open(&path)
            .map_err(|e| format!("could not open ledger {}: {e}", path.display()))?;
        file.write_all(append.as_bytes())
            .map_err(|e| format!("could not append ledger {}: {e}", path.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
        }
    }
    Ok(added)
}

pub fn load_records(cfg: &Config, strategy_id: &str) -> Vec<Value> {
    let path = ledger_path(cfg, strategy_id);
    let Ok(text) = fs::read_to_string(&path) else {
        return Vec::new();
    };
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn closed_value(
    status: &str,
    entry_date: &str,
    fill: f64,
    exit_date: &str,
    avg_exit: f64,
    risk: f64,
    r: f64,
    t1_hit: bool,
    note: Option<&str>,
) -> Value {
    let mut out = Map::new();
    out.insert("status".into(), json!(status));
    out.insert("entered".into(), json!(true));
    out.insert("entry_date".into(), json!(entry_date));
    out.insert("entry_price".into(), json!(round_to(fill, 4)));
    out.insert("exit_date".into(), json!(exit_date));
    out.insert("exit_price".into(), json!(round_to(avg_exit, 4)));
    out.insert("r_multiple".into(), json!(round_to(r, 3)));
    out.insert(
        "return_pct".into(),
        json!(round_to(
            if fill > 0.0 {
                r * risk / fill * 100.0
            } else {
                0.0
            },
            2
        )),
    );
    out.insert("risk_per_share".into(), json!(round_to(risk, 4)));
    out.insert("t1_hit".into(), json!(t1_hit));
    if let Some(n) = note {
        out.insert("note".into(), json!(n));
    }
    Value::Object(out)
}

fn not_entered(status: &str, note: &str) -> Value {
    json!({
        "status": status,
        "entered": false,
        "entry_date": Value::Null,
        "entry_price": Value::Null,
        "exit_date": Value::Null,
        "exit_price": Value::Null,
        "r_multiple": Value::Null,
        "return_pct": Value::Null,
        "t1_hit": false,
        "note": note,
    })
}

/// Evaluate one recorded play against daily bars. Pure function (unit-testable).
/// `today_date` is the current US/Eastern date (`YYYY-MM-DD`).
pub fn evaluate_play(rec: &Value, bars: &[Bar], today_date: &str) -> Value {
    let session_date = s(rec, &["session_date"]);
    if session_date.len() != 10 {
        return not_entered("NO_DATA", "record has no valid session_date");
    }
    if session_date > today_date {
        return not_entered("PENDING", "session date is in the future");
    }
    let entry_type = s(rec, &["entry", "type"]);
    let zone_low = f(rec, &["entry", "low"]);
    let zone_high = f(rec, &["entry", "high"]);
    let reference = f(rec, &["entry", "reference"]);
    let stop = f(rec, &["stop"]);
    let t1 = f(rec, &["target_1"]);
    let t2 = f(rec, &["target_2"]);
    let exit_by = s(rec, &["exit_by"]);
    let trigger = rec["entry"]["trigger"].as_f64();
    if !(stop > 0.0 && t1 > 0.0 && t2 > 0.0 && reference > 0.0 && exit_by.len() == 10) {
        return not_entered("NO_DATA", "record has incomplete or invalid plan levels");
    }
    let ei = match bars.iter().position(|b| b.date.as_str() >= session_date) {
        Some(i) => i,
        None => {
            if today_date == session_date {
                return not_entered(
                    "PENDING",
                    "session bar is not available yet (market may still be open or data delayed)",
                );
            }
            return not_entered(
                "NO_DATA",
                "no daily bar found for or after the session date",
            );
        }
    };
    let eb = &bars[ei];
    if eb.date.as_str() > session_date {
        // Holiday adjustment: allow the next available bar within 4 calendar days.
        if days_between(session_date, &eb.date).unwrap_or(99) > 4 {
            return not_entered(
                "NO_DATA",
                "no daily bar near the session date (holiday/weekend not covered by data)",
            );
        }
    }
    // Entry fill.
    let fill = match entry_type {
        "STOP_BREAKOUT" => {
            let tr = trigger.unwrap_or(zone_low);
            if !(tr.is_finite() && tr > 0.0) || eb.high < tr {
                return not_entered(
                    "NO_ENTRY",
                    "buy-stop trigger was not reached on the session bar",
                );
            }
            if eb.open >= tr {
                eb.open
            } else {
                tr
            }
        }
        _ => {
            let hi = zone_high.max(zone_low);
            if eb.low > hi {
                return not_entered(
                    "NO_ENTRY",
                    "price never traded down into the buy-limit zone on the session bar",
                );
            }
            if eb.open <= hi {
                eb.open
            } else {
                hi
            }
        }
    };
    if !(fill.is_finite() && fill > 0.0) {
        return not_entered("NO_ENTRY", "no valid fill price");
    }
    let risk = {
        let planned = reference - stop;
        if planned > 0.0 {
            planned
        } else {
            (fill - stop).max(0.0001)
        }
    };
    let half_r = 0.5 * (t1 - fill) / risk;
    let mut realized_r = 0.0f64;
    let mut remaining = 1.0f64;
    let mut t1_hit = false;
    let mut exit_acc = 0.0f64; // weighted sum of quantity * price (weight units 0..1)
    let mut exit_weight = 0.0f64;

    // Entry-day stop first (conservative).
    if eb.low <= stop {
        let px = if fill <= stop { fill } else { stop };
        let r = (px - fill) / risk;
        return closed_value(
            "CLOSED_STOP",
            &eb.date,
            fill,
            &eb.date,
            px,
            risk,
            r,
            false,
            Some("stop touched on the entry day (stop-first conservative ordering)"),
        );
    }
    // Entry-day target 1 / target 2.
    if eb.high >= t1 {
        t1_hit = true;
        realized_r += half_r;
        remaining = 0.5;
        exit_acc += 0.5 * t1;
        exit_weight += 0.5;
        if eb.high >= t2 {
            exit_acc += 0.5 * t2;
            exit_weight += 0.5;
            let r = realized_r + 0.5 * (t2 - fill) / risk;
            return closed_value(
                "CLOSED_TARGET2",
                &eb.date,
                fill,
                &eb.date,
                exit_acc / exit_weight,
                risk,
                r,
                true,
                Some("both targets reached on the entry day"),
            );
        }
    }
    if eb.date.as_str() >= exit_by {
        let px = eb.close;
        exit_acc += remaining * px;
        exit_weight += remaining;
        let r = realized_r + remaining * (px - fill) / risk;
        let status = if t1_hit {
            "CLOSED_T1_TIME"
        } else {
            "CLOSED_TIME"
        };
        return closed_value(
            status,
            &eb.date,
            fill,
            &eb.date,
            exit_acc / exit_weight,
            risk,
            r,
            t1_hit,
            Some("time exit at the session close"),
        );
    }

    let mut last_bar = eb;
    for b in bars.iter().skip(ei + 1) {
        if b.date.as_str() > exit_by {
            break;
        }
        last_bar = b;
        let eff_stop = if t1_hit { fill } else { stop };
        // Conservative: stop is checked before targets on every bar.
        if b.low <= eff_stop {
            let px = if b.open <= eff_stop { b.open } else { eff_stop };
            exit_acc += remaining * px;
            exit_weight += remaining;
            let r = realized_r + remaining * (px - fill) / risk;
            let status = if t1_hit {
                if px < fill - 1e-9 {
                    "CLOSED_T1_STOP"
                } else {
                    "CLOSED_T1_BREAKEVEN"
                }
            } else {
                "CLOSED_STOP"
            };
            return closed_value(
                status,
                &eb.date,
                fill,
                &b.date,
                exit_acc / exit_weight,
                risk,
                r,
                t1_hit,
                if t1_hit {
                    Some("stop moved to breakeven after target 1")
                } else {
                    None
                },
            );
        }
        if !t1_hit {
            if b.high >= t1 {
                t1_hit = true;
                realized_r += half_r;
                remaining = 0.5;
                exit_acc += 0.5 * t1;
                exit_weight += 0.5;
                if b.high >= t2 {
                    exit_acc += 0.5 * t2;
                    exit_weight += 0.5;
                    let r = realized_r + 0.5 * (t2 - fill) / risk;
                    return closed_value(
                        "CLOSED_TARGET2",
                        &eb.date,
                        fill,
                        &b.date,
                        exit_acc / exit_weight,
                        risk,
                        r,
                        true,
                        None,
                    );
                }
            }
        } else if b.high >= t2 {
            exit_acc += remaining * t2;
            exit_weight += remaining;
            let r = realized_r + remaining * (t2 - fill) / risk;
            return closed_value(
                "CLOSED_TARGET2",
                &eb.date,
                fill,
                &b.date,
                exit_acc / exit_weight,
                risk,
                r,
                true,
                Some("runner reached target 2"),
            );
        }
        if b.date.as_str() >= exit_by {
            let px = b.close;
            exit_acc += remaining * px;
            exit_weight += remaining;
            let r = realized_r + remaining * (px - fill) / risk;
            let status = if t1_hit {
                "CLOSED_T1_TIME"
            } else {
                "CLOSED_TIME"
            };
            return closed_value(
                status,
                &eb.date,
                fill,
                &b.date,
                exit_acc / exit_weight,
                risk,
                r,
                t1_hit,
                Some("time exit on exit_by close"),
            );
        }
    }

    // Loop ended without a signal: either time is up (holiday gap / no bar on
    // exit_by) or the position is still open and marked to market.
    if exit_by <= today_date {
        let px = last_bar.close;
        exit_acc += remaining * px;
        exit_weight += remaining;
        let r = realized_r + remaining * (px - fill) / risk;
        let status = if t1_hit {
            "CLOSED_T1_TIME"
        } else {
            "CLOSED_TIME"
        };
        closed_value(
            status,
            &eb.date,
            fill,
            &last_bar.date,
            exit_acc / exit_weight,
            risk,
            r,
            t1_hit,
            Some("time exit at the last available close on/after exit_by"),
        )
    } else {
        let px = last_bar.close;
        let unreal = realized_r + remaining * (px - fill) / risk;
        json!({
            "status": "OPEN",
            "entered": true,
            "entry_date": eb.date,
            "entry_price": round_to(fill, 4),
            "exit_date": Value::Null,
            "exit_price": Value::Null,
            "mark_date": last_bar.date,
            "mark_price": round_to(px, 4),
            "r_multiple": round_to(unreal, 3),
            "return_pct": round_to(if fill > 0.0 { unreal * risk / fill * 100.0 } else { 0.0 }, 2),
            "risk_per_share": round_to(risk, 4),
            "t1_hit": t1_hit,
            "note": "position still open; r_multiple is unrealized mark-to-market",
        })
    }
}

fn mean_of(values: &[f64]) -> Option<f64> {
    if values.is_empty() {
        None
    } else {
        Some(values.iter().sum::<f64>() / values.len() as f64)
    }
}

fn opt_round(v: Option<f64>, digits: i32) -> Value {
    match v {
        Some(x) if x.is_finite() => json!(round_to(x, digits)),
        _ => Value::Null,
    }
}

/// Aggregate metrics from evaluated plays (closed trades drive win rate / R;
/// no-entry and pending plays are counted separately; open trades excluded
/// from closed-trade statistics).
pub fn compute_metrics(evals: &[Value]) -> Value {
    let tracked = evals.len() as i64;
    let mut counts: BTreeMap<String, i64> = BTreeMap::new();
    let mut closed: Vec<&Value> = Vec::new();
    let mut open = 0i64;
    for e in evals {
        let st = s(e, &["status"]);
        *counts.entry(st.to_string()).or_insert(0) += 1;
        if st == "OPEN" {
            open += 1;
        } else if st.starts_with("CLOSED_") && e["r_multiple"].as_f64().is_some() {
            closed.push(e);
        }
    }
    let pending = *counts.get("PENDING").unwrap_or(&0);
    let no_data = *counts.get("NO_DATA").unwrap_or(&0);
    let no_entry = *counts.get("NO_ENTRY").unwrap_or(&0);
    let closed_n = closed.len() as i64;
    let entered = closed_n + open;
    let r_values: Vec<f64> = closed
        .iter()
        .filter_map(|e| e["r_multiple"].as_f64())
        .collect();
    let wins: Vec<f64> = r_values.iter().copied().filter(|r| *r > 0.0).collect();
    let losses: Vec<f64> = r_values.iter().copied().filter(|r| *r <= 0.0).collect();
    let sum_r: f64 = r_values.iter().sum();
    let gross_win: f64 = wins.iter().sum();
    let gross_loss: f64 = losses.iter().sum::<f64>().abs();
    let profit_factor = if gross_loss > 0.0 {
        json!(round_to(gross_win / gross_loss, 2))
    } else if gross_win > 0.0 {
        Value::Null
    } else {
        json!(0.0)
    };
    let returns: Vec<f64> = closed
        .iter()
        .filter_map(|e| e["return_pct"].as_f64())
        .collect();
    let decided = no_entry + entered; // evaluated plays whose entry question is settled
    let trigger_rate = if decided > 0 {
        Some(entered as f64 / decided as f64 * 100.0)
    } else {
        None
    };
    let win_rate = if closed_n > 0 {
        Some(wins.len() as f64 / closed_n as f64 * 100.0)
    } else {
        None
    };
    let status_counts: Map<String, Value> =
        counts.into_iter().map(|(k, v)| (k, json!(v))).collect();
    json!({
        "plays_tracked": tracked,
        "pending": pending,
        "no_data": no_data,
        "no_entry": no_entry,
        "entered": entered,
        "open": open,
        "closed": closed_n,
        "trigger_rate_pct": opt_round(trigger_rate, 1),
        "wins": wins.len() as i64,
        "losses": losses.len() as i64,
        "win_rate_pct": opt_round(win_rate, 1),
        "avg_r": opt_round(mean_of(&r_values), 3),
        "total_r": if r_values.is_empty() { Value::Null } else { json!(round_to(sum_r, 3)) },
        "avg_win_r": opt_round(mean_of(&wins), 3),
        "avg_loss_r": opt_round(mean_of(&losses), 3),
        "profit_factor": profit_factor,
        "best_r": r_values.iter().copied().reduce(f64::max).map(|x| json!(round_to(x, 3))).unwrap_or(Value::Null),
        "worst_r": r_values.iter().copied().reduce(f64::min).map(|x| json!(round_to(x, 3))).unwrap_or(Value::Null),
        "avg_return_pct": opt_round(mean_of(&returns), 2),
        "hypothetical_account_pct_at_1pct_risk": if r_values.is_empty() { Value::Null } else { json!(round_to(sum_r * RISK_PER_PLAY_PCT, 2)) },
        "hypothetical_usd_on_10k": if r_values.is_empty() { Value::Null } else { json!(round_to(sum_r * RISK_PER_PLAY_PCT / 100.0 * EXAMPLE_ACCOUNT, 2)) },
        "status_counts": Value::Object(status_counts),
    })
}

/// Evaluate all ledgers and build the multi-strategy summary object.
pub fn summarize(
    cfg: &Config,
    http: &HttpClient,
    metas: &[StrategyMeta],
    now: f64,
) -> Result<Value, String> {
    let today = eastern_time(now).date.clone();
    let mut records: Vec<(usize, Value)> = Vec::new();
    let mut per_strategy_records: Vec<Vec<Value>> = Vec::new();
    for (idx, meta) in metas.iter().enumerate() {
        let recs = load_records(cfg, meta.id);
        for r in &recs {
            records.push((idx, r.clone()));
        }
        per_strategy_records.push(recs);
    }
    // Fetch bars only for symbols with a session date that has already arrived.
    let mut needed: Vec<String> = Vec::new();
    let mut oldest: Option<String> = None;
    for (_, r) in &records {
        if s(r, &["session_date"]) > today.as_str() {
            continue;
        }
        let sym = s(r, &["symbol"]).to_string();
        if !sym.is_empty() && !needed.contains(&sym) {
            needed.push(sym);
        }
        let sd = s(r, &["session_date"]);
        if oldest.as_deref().map(|o| sd < o).unwrap_or(true) {
            oldest = Some(sd.to_string());
        }
    }
    let span = oldest
        .as_deref()
        .and_then(|o| days_between(o, &today))
        .map(|d| if d > 300 { "5year" } else { "year" })
        .unwrap_or("year");
    let fetched: Vec<(String, Result<Vec<Bar>, String>)> =
        crate::playbook::parallel_map(&needed, 4, |sym| {
            (
                sym.clone(),
                crate::robinhood::history(http, &cfg.robinhood_base, sym, "day", span),
            )
        });
    let mut bars_by_symbol: HashMap<String, Vec<Bar>> = HashMap::new();
    let mut bar_errors: HashMap<String, String> = HashMap::new();
    for (sym, res) in fetched {
        match res {
            Ok(bars) => {
                bars_by_symbol.insert(sym, bars);
            }
            Err(e) => {
                bar_errors.insert(sym, e);
            }
        }
    }

    let evaluate_records = |idx: usize, meta: &StrategyMeta, recs: &[Value]| -> Vec<Value> {
        let mut out = Vec::new();
        for rec in recs {
            let sym = s(rec, &["symbol"]).to_string();
            let session_date = s(rec, &["session_date"]);
            let eval = if session_date > today.as_str() {
                not_entered("PENDING", "session date is in the future")
            } else if let Some(err) = bar_errors.get(&sym) {
                not_entered("NO_DATA", &format!("daily history unavailable: {err}"))
            } else {
                let bars = bars_by_symbol
                    .get(&sym)
                    .map(|b| b.as_slice())
                    .unwrap_or(&[]);
                evaluate_play(rec, bars, &today)
            };
            let mut merged = eval;
            if let Some(obj) = merged.as_object_mut() {
                obj.insert("strategy".into(), json!(meta.id));
                obj.insert("strategy_name".into(), json!(meta.name));
                obj.insert("strategy_index".into(), json!(idx));
                obj.insert("play_id".into(), json!(s(rec, &["play_id"])));
                obj.insert("session_date".into(), json!(session_date));
                obj.insert("recorded_at".into(), json!(s(rec, &["recorded_at"])));
                obj.insert("symbol".into(), json!(sym));
                obj.insert("asset_type".into(), json!(s(rec, &["asset_type"])));
                obj.insert("direction".into(), json!(s(rec, &["direction"])));
                obj.insert("style".into(), json!(s(rec, &["style"])));
                obj.insert("slot".into(), json!(s(rec, &["slot"])));
                obj.insert("grade".into(), json!(s(rec, &["grade"])));
                obj.insert(
                    "thesis".into(),
                    json!(truncate_chars(s(rec, &["thesis"]), 200)),
                );
                obj.insert("exit_by".into(), json!(s(rec, &["exit_by"])));
                obj.insert(
                    "plan_reference".into(),
                    json!(f(rec, &["entry", "reference"])),
                );
                obj.insert("plan_stop".into(), json!(f(rec, &["stop"])));
                obj.insert("plan_target_1".into(), json!(f(rec, &["target_1"])));
                obj.insert("plan_target_2".into(), json!(f(rec, &["target_2"])));
            }
            out.push(merged);
        }
        out
    };

    let mut strategies_json: Vec<Value> = Vec::new();
    let mut all_evals: Vec<Value> = Vec::new();
    for (idx, meta) in metas.iter().enumerate() {
        let evals = evaluate_records(idx, meta, &per_strategy_records[idx]);
        let metrics = compute_metrics(&evals);
        let mut recent: Vec<Value> = evals.iter().rev().take(15).cloned().collect();
        recent.sort_by(|a, b| {
            s(b, &["session_date"])
                .cmp(s(a, &["session_date"]))
                .then_with(|| s(a, &["play_id"]).cmp(s(b, &["play_id"])))
        });
        recent.truncate(12);
        let recent_compact: Vec<Value> = recent
            .iter()
            .map(|e| {
                json!({
                    "strategy": s(e, &["strategy"]),
                    "strategy_name": s(e, &["strategy_name"]),
                    "play_id": s(e, &["play_id"]),
                    "session_date": s(e, &["session_date"]),
                    "symbol": s(e, &["symbol"]),
                    "style": s(e, &["style"]),
                    "grade": s(e, &["grade"]),
                    "status": s(e, &["status"]),
                    "entered": e["entered"],
                    "entry_date": e["entry_date"],
                    "entry_price": e["entry_price"],
                    "exit_date": e["exit_date"],
                    "exit_price": e["exit_price"],
                    "r_multiple": e["r_multiple"],
                    "return_pct": e["return_pct"],
                    "exit_by": s(e, &["exit_by"]),
                    "thesis": s(e, &["thesis"]),
                })
            })
            .collect();
        strategies_json.push(json!({
            "id": meta.id,
            "name": meta.name,
            "description": meta.description,
            "route": meta.route,
            "static_page": meta.static_page,
            "metrics": metrics,
            "recent_plays": recent_compact,
        }));
        all_evals.extend(evals);
    }
    let overall = compute_metrics(&all_evals);
    Ok(json!({
        "kind": "investor-mcp/strategy-summary",
        "generated_at": format_iso(now),
        "generated_at_et": format_eastern(now),
        "as_of_date": today,
        "risk_model": {
            "risk_per_play_pct": RISK_PER_PLAY_PCT,
            "example_account": EXAMPLE_ACCOUNT,
            "note": "Shadow-tracked performance: every generated play is evaluated whether or not you took it, assuming 1% of the account is risked per play.",
        },
        "overall": overall,
        "strategies": strategies_json,
        "methodology": "Every generated play is recorded append-only per strategy (deduplicated by session date, symbol and style). Shadow evaluation uses public daily OHLCV: entry only on the assigned session day (zone limit or breakout trigger; daily-bar approximation of the timing window); if stop and a target are both touched on the same day, the stop is assumed first (conservative); 50% exits at target 1 with the remainder's stop moved to breakeven; remainder exits at target 2 or at the close of exit_by. No fees, slippage, taxes or dividends; NO_ENTRY and PENDING are excluded from win-rate/R; OPEN positions are marked to market but excluded from closed metrics. This is a simulation of the plans, not your actual fills or advice.",
        "disclaimer": "Hypothetical shadow performance only — not investment advice and not a promise of future results. Real fills, gaps, slippage and news can differ materially.",
    }))
}

/// Best-effort list of current saved slate JSON files for 7 Plays (legacy
/// `playbooks/YYYY-MM-DD.json`).
pub fn legacy_playbook_files(cfg: &Config) -> Vec<PathBuf> {
    let dir = crate::playbook::playbook_dir(cfg);
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = rd
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            let name = p.file_name().and_then(|x| x.to_str()).unwrap_or("");
            name.len() == 15
                && name.ends_with(".json")
                && name[..10].chars().all(|c| c.is_ascii_digit() || c == '-')
        })
        .collect();
    files.sort();
    files
}

/// Convenience for tests: date `days_after` a session date string.
pub fn add_days(date: &str, days: i64) -> Option<String> {
    date_add_days(date, days)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::indicators::Bar;
    use tempfile::tempdir;

    fn bar(date: &str, open: f64, high: f64, low: f64, close: f64) -> Bar {
        Bar {
            date: date.into(),
            open,
            high,
            low,
            close,
            volume: 1_000_000.0,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn record(
        entry_type: &str,
        low: f64,
        high: f64,
        trigger: Option<f64>,
        reference: f64,
        stop: f64,
        t1: f64,
        t2: f64,
        exit_by: &str,
    ) -> Value {
        json!({
            "session_date": "2026-01-05",
            "play_id": "test-01",
            "symbol": "TEST",
            "entry": {"type": entry_type, "low": low, "high": high, "trigger": trigger, "reference": reference},
            "stop": stop, "target_1": t1, "target_2": t2, "exit_by": exit_by
        })
    }

    const TODAY: &str = "2026-01-20";

    #[test]
    fn future_and_missing_bars_are_pending_or_no_data() {
        let rec = record(
            "BUY_LIMIT",
            99.0,
            101.0,
            None,
            100.0,
            95.0,
            107.5,
            112.5,
            "2026-01-09",
        );
        // Session in the future relative to today.
        let r = evaluate_play(&rec, &[], "2026-01-01");
        assert_eq!(r["status"], "PENDING");
        assert_eq!(r["entered"], false);
        // Session today but no bar yet.
        let r = evaluate_play(&rec, &[], "2026-01-05");
        assert_eq!(r["status"], "PENDING");
        // Session in the past with no bars at all.
        let r = evaluate_play(&rec, &[], TODAY);
        assert_eq!(r["status"], "NO_DATA");
        // Invalid levels.
        let bad = json!({"session_date": "2026-01-05", "entry": {"type": "BUY_LIMIT", "low": 99, "high": 101, "reference": 100}, "stop": 0, "target_1": 0, "target_2": 0, "exit_by": "2026-01-09"});
        assert_eq!(
            evaluate_play(&bad, &[bar("2026-01-05", 100.0, 102.0, 98.0, 101.0)], TODAY)["status"],
            "NO_DATA"
        );
    }

    #[test]
    fn buy_limit_no_entry_when_low_stays_above_zone() {
        let rec = record(
            "BUY_LIMIT",
            98.0,
            99.0,
            None,
            98.5,
            95.0,
            103.75,
            107.25,
            "2026-01-09",
        );
        let bars = vec![
            bar("2026-01-05", 101.0, 102.0, 99.5, 101.5),
            bar("2026-01-06", 101.0, 104.0, 100.0, 103.0),
        ];
        let r = evaluate_play(&rec, &bars, TODAY);
        assert_eq!(r["status"], "NO_ENTRY");
        assert_eq!(r["entered"], false);
        assert!(r["r_multiple"].is_null());
    }

    #[test]
    fn target2_full_path_gives_2r_with_plan_levels() {
        // Entry ref 100, stop 95 (R=5), T1 107.5 (+1.5R), T2 112.5 (+2.5R), exit_by Jan 9.
        let rec = record(
            "BUY_LIMIT",
            99.0,
            101.0,
            None,
            100.0,
            95.0,
            107.5,
            112.5,
            "2026-01-09",
        );
        let bars = vec![
            bar("2026-01-05", 100.0, 102.0, 98.5, 101.0), // fill at open 100; no stop/T1
            bar("2026-01-06", 101.0, 108.0, 99.0, 107.0), // T1 hit at 107.5; stop -> 100
            bar("2026-01-07", 107.0, 113.0, 106.0, 112.0), // T2 hit 112.5
        ];
        let r = evaluate_play(&rec, &bars, TODAY);
        assert_eq!(r["status"], "CLOSED_TARGET2");
        assert_eq!(r["entered"], true);
        assert_eq!(r["entry_price"], 100.0);
        assert_eq!(r["entry_date"], "2026-01-05");
        assert_eq!(r["exit_date"], "2026-01-07");
        assert_eq!(r["r_multiple"], 2.0);
        assert_eq!(r["t1_hit"], true);
        // avg exit = (107.5 + 112.5)/2 = 110 -> 10% return on fill 100.
        assert_eq!(r["exit_price"], 110.0);
        assert_eq!(r["return_pct"], 10.0);
    }

    #[test]
    fn stop_first_same_day_and_stop_after_entry() {
        // Same day touches both stop (low <= 95) and T1 (high >= 107.5): stop wins.
        let rec = record(
            "BUY_LIMIT",
            99.0,
            101.0,
            None,
            100.0,
            95.0,
            107.5,
            112.5,
            "2026-01-09",
        );
        let r = evaluate_play(&rec, &[bar("2026-01-05", 100.0, 108.0, 94.0, 104.0)], TODAY);
        assert_eq!(r["status"], "CLOSED_STOP");
        assert_eq!(r["r_multiple"], -1.0);
        assert_eq!(r["return_pct"], -5.0);
        // Entry day fine; next day low under stop.
        let bars = vec![
            bar("2026-01-05", 100.0, 101.0, 99.0, 100.5),
            bar("2026-01-06", 99.0, 100.0, 94.0, 96.0),
        ];
        let r = evaluate_play(&rec, &bars, TODAY);
        assert_eq!(r["status"], "CLOSED_STOP");
        assert_eq!(r["r_multiple"], -1.0); // fill at open 100 -> stop 95 => -1R
        assert_eq!(r["exit_price"], 95.0);
        // Gap below stop fills at the open, not the stop price.
        let bars = vec![
            bar("2026-01-05", 100.0, 101.0, 99.0, 100.5),
            bar("2026-01-06", 93.0, 94.0, 92.0, 93.5),
        ];
        let r = evaluate_play(&rec, &bars, TODAY);
        assert_eq!(r["status"], "CLOSED_STOP");
        assert_eq!(r["exit_price"], 93.0);
        assert_eq!(r["r_multiple"], -1.4);
    }

    #[test]
    fn t1_then_breakeven_and_t1_then_time_exit() {
        let rec = record(
            "BUY_LIMIT",
            99.0,
            101.0,
            None,
            100.0,
            95.0,
            107.5,
            112.5,
            "2026-01-09",
        );
        // T1 hit day 2, stop moves to breakeven (fill=100), next day dips to 100 -> remainder exits at 100.
        let bars = vec![
            bar("2026-01-05", 100.0, 102.0, 99.0, 101.0),
            bar("2026-01-06", 101.0, 108.0, 100.5, 107.0),
            bar("2026-01-07", 106.0, 106.5, 100.0, 101.0),
        ];
        let r = evaluate_play(&rec, &bars, TODAY);
        assert_eq!(r["status"], "CLOSED_T1_BREAKEVEN");
        assert_eq!(r["r_multiple"], 0.75);
        assert_eq!(r["exit_date"], "2026-01-07");

        // T1 hit, remainder rides to exit_by close (112.5 not hit) => 0.75 + 0.5*(exit-fill)/R.
        let bars = vec![
            bar("2026-01-05", 100.0, 102.0, 99.0, 101.0),
            bar("2026-01-06", 101.0, 108.0, 100.5, 107.0),
            bar("2026-01-09", 107.0, 109.0, 106.0, 109.0),
        ];
        let r = evaluate_play(&rec, &bars, TODAY);
        assert_eq!(r["status"], "CLOSED_T1_TIME");
        // 0.75 + 0.5*(9/5)=1.65
        assert_eq!(r["r_multiple"], 1.65);
        assert_eq!(r["exit_date"], "2026-01-09");
    }

    #[test]
    fn time_exit_same_day_for_daily_mover() {
        // exit_by == session_date: no stop/target hit -> exit at close.
        let rec = record(
            "BUY_LIMIT",
            99.0,
            101.0,
            None,
            100.0,
            95.0,
            107.5,
            112.5,
            "2026-01-05",
        );
        let bars = vec![bar("2026-01-05", 100.0, 102.0, 98.0, 101.5)];
        let r = evaluate_play(&rec, &bars, TODAY);
        assert_eq!(r["status"], "CLOSED_TIME");
        assert_eq!(r["exit_price"], 101.5);
        assert_eq!(r["r_multiple"], 0.3);
        // Same-day T1 hit -> remainder exits at close.
        let bars = vec![bar("2026-01-05", 100.0, 108.0, 99.0, 106.0)];
        let r = evaluate_play(&rec, &bars, TODAY);
        assert_eq!(r["status"], "CLOSED_T1_TIME");
        // 0.75 + 0.5*(6/5)=1.35
        assert_eq!(r["r_multiple"], 1.35);
    }

    #[test]
    fn stop_breakout_trigger_fill_and_gap() {
        // Trigger 101, stop 95, ref 101 (R=6), T1 110 (+1.5R), T2 116 (+2.5R).
        let rec = record(
            "STOP_BREAKOUT",
            101.0,
            102.0,
            Some(101.0),
            101.0,
            95.0,
            110.0,
            116.0,
            "2026-01-05",
        );
        // No trigger.
        let r = evaluate_play(&rec, &[bar("2026-01-05", 99.0, 100.5, 98.0, 100.0)], TODAY);
        assert_eq!(r["status"], "NO_ENTRY");
        // Trigger touched intraday -> fill at trigger; T2 reached.
        let r = evaluate_play(&rec, &[bar("2026-01-05", 99.0, 117.0, 98.5, 115.0)], TODAY);
        assert_eq!(r["status"], "CLOSED_TARGET2");
        assert_eq!(r["entry_price"], 101.0);
        assert_eq!(r["r_multiple"], 2.0);
        // Gap open above trigger -> fill at open, not trigger.
        let r = evaluate_play(
            &rec,
            &[bar("2026-01-05", 105.0, 118.0, 104.0, 117.0)],
            TODAY,
        );
        assert_eq!(r["status"], "CLOSED_TARGET2");
        assert_eq!(r["entry_price"], 105.0);
        assert_eq!(r["r_multiple"], 1.333); // gap fill 105: half 110 (+5/6*.5) + half 116 (+11/6*.5)=1.333
    }

    #[test]
    fn open_position_marks_to_market_and_is_excluded_from_closed_metrics() {
        let rec = record(
            "BUY_LIMIT",
            99.0,
            101.0,
            None,
            100.0,
            95.0,
            107.5,
            112.5,
            "2026-01-09",
        );
        let bars = vec![
            bar("2026-01-05", 100.0, 102.0, 99.0, 101.0),
            bar("2026-01-06", 101.0, 105.0, 100.0, 104.0),
        ];
        // Today is Jan 7: exit_by Jan 9 not reached and no stop/T1.
        let r = evaluate_play(&rec, &bars, "2026-01-07");
        assert_eq!(r["status"], "OPEN");
        assert_eq!(r["entered"], true);
        assert_eq!(r["mark_price"], 104.0);
        assert_eq!(r["r_multiple"], 0.8);
        assert!(r["exit_date"].is_null());

        let closed = evaluate_play(
            &record(
                "BUY_LIMIT",
                99.0,
                101.0,
                None,
                100.0,
                95.0,
                107.5,
                112.5,
                "2026-01-05",
            ),
            &[bar("2026-01-05", 100.0, 108.0, 99.0, 106.0)],
            TODAY,
        );
        let no_entry = evaluate_play(
            &record(
                "BUY_LIMIT",
                90.0,
                91.0,
                None,
                90.5,
                85.0,
                97.0,
                101.0,
                "2026-01-05",
            ),
            &[bar("2026-01-05", 100.0, 102.0, 98.0, 101.0)],
            TODAY,
        );
        let pending = not_entered("PENDING", "future");
        let metrics = compute_metrics(&[r, closed, no_entry, pending]);
        assert_eq!(metrics["plays_tracked"], 4);
        assert_eq!(metrics["pending"], 1);
        assert_eq!(metrics["no_entry"], 1);
        assert_eq!(metrics["open"], 1);
        assert_eq!(metrics["closed"], 1);
        assert_eq!(metrics["entered"], 2);
        assert_eq!(metrics["wins"], 1);
        assert_eq!(metrics["losses"], 0);
        assert_eq!(metrics["win_rate_pct"], 100.0);
        assert_eq!(metrics["avg_r"], 1.35);
        assert_eq!(metrics["total_r"], 1.35);
        assert_eq!(metrics["hypothetical_account_pct_at_1pct_risk"], 1.35);
        assert_eq!(metrics["hypothetical_usd_on_10k"], 135.0);
        assert_eq!(metrics["trigger_rate_pct"], 66.7);
    }

    #[test]
    fn metrics_with_only_pending_and_no_entry_are_null_not_nan() {
        let m = compute_metrics(&[not_entered("PENDING", "x"), not_entered("NO_ENTRY", "y")]);
        assert_eq!(m["plays_tracked"], 2);
        assert!(m["win_rate_pct"].is_null());
        assert!(m["avg_r"].is_null());
        assert!(m["hypothetical_account_pct_at_1pct_risk"].is_null());
        assert_eq!(m["trigger_rate_pct"], 0.0);
        let empty = compute_metrics(&[]);
        assert_eq!(empty["plays_tracked"], 0);
        assert!(empty["win_rate_pct"].is_null());
        assert!(empty["trigger_rate_pct"].is_null());
    }

    #[test]
    fn refreshed_picks_in_a_used_slot_are_still_recorded() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = Config::from_env();
        cfg.home = dir.path().to_path_buf();
        let slate = |sym: &str| json!({"session_date": "2026-12-28", "plays": [{"id": "2026-12-28-01", "symbol": sym, "style": "BREAKOUT"}]});
        assert_eq!(record_slate(&cfg, "seven_plays", &slate("AA")).unwrap(), 1);
        assert_eq!(record_slate(&cfg, "seven_plays", &slate("AA")).unwrap(), 0);
        assert_eq!(record_slate(&cfg, "seven_plays", &slate("GM")).unwrap(), 1);
    }

    #[test]
    fn ledger_records_slate_once_and_persists_owner_only() {
        let dir = tempdir().unwrap();
        let cfg = Config {
            home: dir.path().to_path_buf(),
            http_timeout_secs: 10,
            llm_timeout_secs: 10,
            cache_ttl_secs: 0,
            robinhood_base: "http://127.0.0.1:1".into(),
            robinhood_mcp_url: "http://127.0.0.1:1/mcp".into(),
            gamma_base: "http://127.0.0.1:1".into(),
            clob_base: "http://127.0.0.1:1".into(),
            kalshi_base: "http://127.0.0.1:1".into(),
            stocktwits_base: "http://127.0.0.1:1".into(),
            google_news_base: "http://127.0.0.1:1".into(),
            yahoo_base: "http://127.0.0.1:1".into(),
        };
        let slate = json!({
            "session_date": "2026-12-28",
            "generated_at": "2026-12-27T03:00:00Z",
            "plays": [
                {"id":"2026-12-28-01","rank":1,"symbol":"GNRC","asset_type":"STOCK","direction":"LONG","style":"BREAKOUT","slot":"MORNING","timing":"09:30–11:00 ET","grade":"A","conviction":84.3,"thesis":"A thesis that is long enough.","entry":{"type":"BUY_LIMIT","low":99,"high":101,"reference":100,"trigger":null},"stop":95,"target_1":107.5,"target_2":112.5,"exit_by":"2026-12-28","horizon_days":1},
                {"id":"2026-12-28-02","rank":2,"symbol":"AMZN","asset_type":"STOCK","direction":"LONG","style":"TREND","slot":"MORNING","timing":"09:30–11:00 ET","grade":"B","conviction":80.0,"thesis":"Second thesis.","entry":{"type":"STOP_BREAKOUT","low":201,"high":202,"reference":201,"trigger":201},"stop":195,"target_1":210,"target_2":216,"exit_by":"2027-01-04","horizon_days":7}
            ]
        });
        assert_eq!(record_slate(&cfg, "seven_plays", &slate).unwrap(), 2);
        // Re-recording the same session/play ids adds nothing (refresh-safe).
        assert_eq!(record_slate(&cfg, "seven_plays", &slate).unwrap(), 0);
        // A different strategy has an independent ledger.
        assert_eq!(record_slate(&cfg, "daily_mover", &slate).unwrap(), 2);
        let recs = load_records(&cfg, "seven_plays");
        assert_eq!(recs.len(), 2);
        assert_eq!(recs[0]["play_id"], "2026-12-28-01");
        assert_eq!(recs[0]["entry"]["low"], 99.0);
        assert_eq!(recs[0]["symbol"], "GNRC");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let p = ledger_path(&cfg, "seven_plays");
            assert_eq!(
                fs::metadata(&p).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        // Pending summary evaluation without network for future sessions.
        let no_bars = summarize(
            &cfg,
            &HttpClient::new(5),
            &[StrategyMeta {
                id: "seven_plays",
                name: "7 Plays",
                description: "",
                route: "/",
                static_page: "seven-plays.html",
            }],
            crate::util::parse_iso_unix("2026-12-27T03:00:00Z").unwrap(),
        );
        // Network fetch for GNRC/AMZN will fail against port 1 -> NO_DATA, no panic.
        let v = no_bars.unwrap();
        assert_eq!(v["strategies"].as_array().unwrap().len(), 1);
        assert_eq!(v["strategies"][0]["metrics"]["plays_tracked"], 2);
    }
}
