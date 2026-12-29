//! Approval-gated equity order execution through Robinhood's official Trading
//! MCP.
//!
//! Safety design:
//! - A master switch (`trading_state.json`, default OFF) must be explicitly
//!   turned ON before any order can be submitted or cancelled. Turning it OFF
//!   increments a control epoch (so an in-flight check cannot write OFF back
//!   ON) and best-effort cancels orders the manager placed.
//! - Every order is previewed first (`review_equity_order`, a simulation), and
//!   the switch/approval state is re-checked immediately before placing.
//! - Placing an order requires the caller to pass `confirm = "APPROVE"` AND
//!   while Require my approval is ON, Robinhood's own
//!   `human_must_approve_trades` setting must be ON for the agentic (MCP)
//!   account. investor-mcp refuses to submit an order that would execute
//!   immediately without a second approval in Robinhood.
//! - Entries are limited to grade A/B LONG plays with a GO mind verdict, only
//!   inside the play's US/Eastern entry window and only on trading days.
//!   Breakout plays wait for a live quote at/above the trigger (never a resting
//!   limit below the trigger). Sizing refuses to trade if the account cannot be
//!   read, and enforces per-position (10%), per-trade risk (1%) and daily new-buy
//!   (20% of account) limits across all strategies.
//! - Manager entries get an exit plan: stop-loss, target 1 (sell half, stop to
//!   breakeven), target 2 and a timed exit by `exit_by` (15:45 ET). Exits follow
//!   the same approval switch and are only placed against shares actually held.
//! - Every order uses a stable `ref_id`; a timeout is reported as UNKNOWN (may
//!   have been placed) rather than "not placed", and retries reuse the same id.
//! - Only equity ticket tools (`review_equity_order`, `place_equity_order`,
//!   `cancel_equity_order`) are reachable here; all other write tools remain
//!   refused. Every placement/cancellation is logged locally owner-only.

use crate::config::Config;
use crate::http::HttpClient;
use crate::playbook::Slot;
use crate::robinhood;
use crate::sites;
use crate::util::{
    days_between, eastern_time, is_market_holiday, next_session_date, now_iso, now_unix,
    truncate_chars, write_private_atomic,
};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::sync::{Mutex, MutexGuard, OnceLock};

const MAX_SINGLE_POSITION_PCT: f64 = 10.0;
const MAX_DAILY_DEPLOYED_PCT: f64 = 20.0;
const MAX_RISK_PER_TRADE_PCT: f64 = 1.0;
const MAX_OPEN_POSITIONS: usize = 5;
const EXIT_PROPOSAL_TTL_SECS: f64 = 900.0;
const MAX_PROPOSAL_AGE_SECS: f64 = 12.0 * 3600.0;

fn state_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

fn tick_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

fn lock_state() -> MutexGuard<'static, ()> {
    state_lock().lock().unwrap_or_else(|e| e.into_inner())
}

/// Trading/gating clock. Production uses the real time; tests may pin an
/// explicit timestamp with `INVESTOR_TRADING_NOW_UNIX`.
pub fn clock_now() -> f64 {
    std::env::var("INVESTOR_TRADING_NOW_UNIX")
        .ok()
        .and_then(|s| s.trim().parse::<f64>().ok())
        .filter(|x| x.is_finite() && *x > 0.0)
        .unwrap_or_else(now_unix)
}

fn state_path(cfg: &Config) -> std::path::PathBuf {
    cfg.home.join("trading_state.json")
}

pub fn log_path(cfg: &Config) -> std::path::PathBuf {
    cfg.home.join("trading_log.jsonl")
}

fn normalize_state(mut v: Value) -> Value {
    if !v.is_object() {
        v = json!({});
    }
    if let Some(obj) = v.as_object_mut() {
        obj.entry("active").or_insert_with(|| json!(false));
        obj.insert(
            "active".into(),
            json!(obj.get("active").and_then(|x| x.as_bool()).unwrap_or(false)),
        );
        let require = obj
            .get("require_approval")
            .and_then(|x| x.as_bool())
            .unwrap_or(true);
        obj.insert("require_approval".into(), json!(require));
        obj.entry("control_epoch").or_insert_with(|| json!(0));
        obj.entry("proposals").or_insert_with(|| json!([]));
        obj.entry("handled").or_insert_with(|| json!([]));
        obj.entry("managed_positions").or_insert_with(|| json!([]));
        obj.entry("open_orders").or_insert_with(|| json!([]));
        obj.entry("daily_budget")
            .or_insert_with(|| json!({"date": "", "committed": 0.0}));
        for key in ["proposals", "handled", "managed_positions", "open_orders"] {
            if !obj.get(key).is_some_and(|x| x.is_array()) {
                obj.insert(key.into(), json!([]));
            }
        }
        if !obj.get("daily_budget").is_some_and(|x| x.is_object()) {
            obj.insert("daily_budget".into(), json!({"date": "", "committed": 0.0}));
        }
    }
    v
}

fn read_state(cfg: &Config) -> Value {
    let v = fs::read_to_string(state_path(cfg))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .unwrap_or_else(|| json!({}));
    normalize_state(v)
}

fn write_state(cfg: &Config, state: &Value) -> Result<(), String> {
    let body = serde_json::to_string_pretty(state).map_err(|e| e.to_string())?;
    write_private_atomic(&state_path(cfg), body.as_bytes())
}

fn mutate_state<T>(cfg: &Config, f: impl FnOnce(&mut Value) -> T) -> Result<T, String> {
    let _guard = lock_state();
    let mut state = read_state(cfg);
    let out = f(&mut state);
    state["updated_at"] = json!(now_iso());
    write_state(cfg, &state)?;
    Ok(out)
}

fn state_epoch(state: &Value) -> u64 {
    state["control_epoch"].as_u64().unwrap_or(0)
}

pub fn is_active(cfg: &Config) -> bool {
    read_state(cfg)["active"].as_bool().unwrap_or(false)
}

/// Whether the AI stock manager / manual ticket requires your explicit
/// approval (default true). When false the manager may submit orders without
/// asking you in this app (Robinhood's own approval setting may still hold
/// them for approval in the Robinhood app).
pub fn require_approval(cfg: &Config) -> bool {
    read_state(cfg)["require_approval"]
        .as_bool()
        .unwrap_or(true)
}

fn append_log(cfg: &Config, mut entry: Value) -> Result<(), String> {
    let path = log_path(cfg);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("could not create {}: {e}", parent.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
        }
    }
    if let Some(obj) = entry.as_object_mut() {
        obj.entry("ts").or_insert_with(|| json!(now_iso()));
    }
    let mut opts = fs::OpenOptions::new();
    opts.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts
        .open(&path)
        .map_err(|e| format!("could not open trading log: {e}"))?;
    writeln!(f, "{}", entry).map_err(|e| format!("could not write trading log: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

pub fn recent_log(cfg: &Config, limit: usize) -> Vec<Value> {
    let Ok(text) = fs::read_to_string(log_path(cfg)) else {
        return Vec::new();
    };
    let mut out: Vec<Value> = text
        .lines()
        .rev()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .take(limit.max(1))
        .collect();
    out.reverse();
    out
}

/// Turn the AI stock manager / trading switch ON or OFF. Default is OFF.
/// Incrementing `control_epoch` invalidates any manager pass already in flight
/// so a slow tick can never persist the old ON state over a newer OFF.
pub fn set_active(cfg: &Config, active: bool) -> Result<Value, String> {
    let state = mutate_state(cfg, |state| {
        state["active"] = json!(active);
        let next = state_epoch(state) + 1;
        state["control_epoch"] = json!(next);
        state.clone()
    })?;
    let _ = append_log(
        cfg,
        json!({"action": "manager_switch", "active": active, "require_approval": state["require_approval"], "ok": true}),
    );
    Ok(state)
}

/// Turn the "require my approval" switch ON or OFF. Default is ON.
pub fn set_require_approval(cfg: &Config, require: bool) -> Result<Value, String> {
    let state = mutate_state(cfg, |state| {
        state["require_approval"] = json!(require);
        let next = state_epoch(state) + 1;
        state["control_epoch"] = json!(next);
        state.clone()
    })?;
    let _ = append_log(
        cfg,
        json!({"action": "approval_switch", "require_approval": require, "ok": true}),
    );
    Ok(state)
}

struct AgenticAccount {
    number: String,
    label: String,
    mask: String,
}

fn mask_account(num: &str) -> String {
    let last4: String = num
        .chars()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    if last4.len() == 4 {
        format!("••••{last4}")
    } else {
        "••••".into()
    }
}

fn agentic_account(cfg: &Config, http: &HttpClient) -> Result<AgenticAccount, String> {
    let text =
        sites::call_read_only_tool(cfg, http, sites::ROBINHOOD_SITE, "get_accounts", &json!({}))?;
    let v: Value =
        serde_json::from_str(&text).map_err(|e| format!("get_accounts returned bad JSON: {e}"))?;
    let arr = v
        .pointer("/data/accounts")
        .and_then(|x| x.as_array())
        .ok_or("Robinhood returned no accounts")?;
    let a = arr
        .iter()
        .find(|a| a.get("agentic_allowed").and_then(|x| x.as_bool()) == Some(true))
        .ok_or("no agentic-enabled (MCP) Robinhood account was found")?;
    let number = a["account_number"]
        .as_str()
        .unwrap_or("")
        .trim()
        .to_string();
    if number.is_empty() {
        return Err("the agentic account had no account_number".into());
    }
    let label = a["nickname"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("Robinhood MCP account")
        .to_string();
    Ok(AgenticAccount {
        mask: mask_account(&number),
        number,
        label,
    })
}

fn approval_setting(cfg: &Config, http: &HttpClient, account_number: &str) -> Result<bool, String> {
    let text = sites::call_read_only_tool(
        cfg,
        http,
        sites::ROBINHOOD_SITE,
        "get_trade_approval_setting",
        &json!({"account_number": account_number}),
    )?;
    let v: Value = serde_json::from_str(&text)
        .map_err(|e| format!("approval setting returned bad JSON: {e}"))?;
    v.pointer("/data/setting/human_must_approve_trades")
        .and_then(|x| x.as_bool())
        .ok_or_else(|| "approval setting was missing human_must_approve_trades".to_string())
}

fn pending_approvals(
    cfg: &Config,
    http: &HttpClient,
    account_number: &str,
) -> Result<Vec<Value>, String> {
    let text = sites::call_read_only_tool(
        cfg,
        http,
        sites::ROBINHOOD_SITE,
        "get_trade_approvals",
        &json!({"account_number": account_number}),
    )?;
    let v: Value =
        serde_json::from_str(&text).map_err(|e| format!("approvals returned bad JSON: {e}"))?;
    let arr = v
        .pointer("/data/approvals")
        .and_then(|x| x.as_array())
        .cloned()
        .unwrap_or_default();
    Ok(arr
        .into_iter()
        .take(8)
        .map(|x| {
            let title = x["title"].as_str().unwrap_or("Pending approval");
            let summary = x["summary_lines"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|s| s.as_str())
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .unwrap_or_default();
            json!({"title": title, "summary": truncate_chars(&summary, 240)})
        })
        .collect())
}

fn proposal_expired(p: &Value, now: f64) -> bool {
    if p["status"].as_str() != Some("pending") {
        return false;
    }
    if let Some(exp) = p["expires_at"].as_f64() {
        if exp > 0.0 && now > exp {
            return true;
        }
    }
    if let Some(created) = p["created_unix"].as_f64() {
        if created > 0.0 && now - created > MAX_PROPOSAL_AGE_SECS {
            return true;
        }
    }
    if p["intent"].as_str() != Some("exit") {
        if let Some(session) = p["session_date"].as_str() {
            if session.len() == 10 && session != next_session_date(now).0 {
                return true;
            }
        }
    }
    false
}

/// Safe readiness/status payload for the trading panel. Read-only.
pub fn status(cfg: &Config, http: &HttpClient) -> Value {
    let state = read_state(cfg);
    let active = state["active"].as_bool().unwrap_or(false);
    let require = state["require_approval"].as_bool().unwrap_or(true);
    let updated_at = state["updated_at"].as_str().unwrap_or("");
    let rv = sites::robinhood_view(cfg);
    let signed_in = rv["signed_in"].as_bool().unwrap_or(false);
    let mut account: Option<AgenticAccount> = None;
    let mut approval: Option<bool> = None;
    let mut pending: Vec<Value> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    if signed_in {
        match agentic_account(cfg, http) {
            Ok(a) => {
                match approval_setting(cfg, http, &a.number) {
                    Ok(b) => approval = Some(b),
                    Err(e) => warnings.push(format!("approval setting unavailable: {e}")),
                }
                match pending_approvals(cfg, http, &a.number) {
                    Ok(p) => pending = p,
                    Err(e) => warnings.push(format!("pending approvals unavailable: {e}")),
                }
                account = Some(a);
            }
            Err(e) => warnings.push(e),
        }
    }
    let mut reasons: Vec<&str> = Vec::new();
    if !active {
        reasons
            .push("AI Stock Manager is OFF — turn it ON to submit orders or let the manager work");
    }
    if !signed_in {
        reasons.push("Robinhood is not connected");
    }
    if signed_in && require && approval == Some(false) {
        reasons.push("Require my approval is ON, but Robinhood human trade approval is OFF — turn it ON in the Robinhood app");
    }
    if signed_in && approval.is_none() {
        reasons.push("Robinhood trade-approval setting could not be read");
    }
    if signed_in && account.is_none() {
        reasons.push("No agentic-enabled (MCP) Robinhood account found");
    }
    let can_trade = active
        && signed_in
        && account.is_some()
        && approval.is_some()
        && (!require || approval == Some(true));
    let autonomy_effective = active && !require && approval == Some(false) && account.is_some();
    let now = clock_now();
    let proposals: Vec<Value> = state["proposals"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .take(20)
        .map(|mut p| {
            if proposal_expired(&p, now) {
                p["status"] = json!("expired");
                p["effective_expired"] = json!(true);
            }
            p
        })
        .collect();
    let pending_proposals = proposals
        .iter()
        .filter(|p| p["status"] == "pending")
        .count();
    let managed_positions: Vec<Value> = state["managed_positions"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .rev()
        .take(20)
        .collect();
    let open_orders: Vec<Value> = state["open_orders"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .rev()
        .take(12)
        .collect();
    json!({
        "ok": true,
        "active": active,
        "manager_enabled": active,
        "require_approval": require,
        "updated_at": updated_at,
        "signed_in": signed_in,
        "approval_required": approval,
        "broker_approval_required": approval,
        "pending_approvals": pending,
        "pending_approvals_count": pending.len(),
        "account": account.as_ref().map(|a| json!({"label": a.label, "mask": a.mask})),
        "can_trade": can_trade,
        "autonomy_effective": autonomy_effective,
        "proposals": proposals,
        "pending_proposals_count": pending_proposals,
        "managed_positions": managed_positions,
        "open_orders": open_orders,
        "daily_budget": state["daily_budget"],
        "risk_limits": {
            "max_single_position_pct": MAX_SINGLE_POSITION_PCT,
            "max_daily_deployed_pct": MAX_DAILY_DEPLOYED_PCT,
            "max_risk_per_trade_pct": MAX_RISK_PER_TRADE_PCT,
            "max_open_positions": MAX_OPEN_POSITIONS,
            "require_account_balance": true,
            "only_grade_a_b": true,
            "entry_windows_et": true,
            "breakout_waits_for_trigger": true,
            "protected_exits": "stop loss, target 1 (half, stop to breakeven), target 2, timed exit 15:45 ET on exit_by"
        },
        "last_tick_at": state["last_tick_at"],
        "last_tick_summary": state["last_tick_summary"],
        "reasons": reasons,
        "recent_log": recent_log(cfg, 12),
        "log_path": log_path(cfg).display().to_string(),
        "state_path": state_path(cfg).display().to_string(),
        "warnings": warnings,
        "note": "AI Stock Manager + approval switches: the manager only proposes/submits equity orders for grade A/B LONG plays whose Trade Intelligence verdict is GO, inside the play's ET window, sized with 10% per-position / 1% risk / 20% daily limits from your real Robinhood account (it refuses to trade if the balance cannot be read). Manager entries get stop/target/timed exit management (only sells shares actually held). With Require my approval ON, nothing is sent to Robinhood until you approve here, and Robinhood must also have human trade approval ON. With it OFF, the manager can submit without asking here (orders still wait in Robinhood if its approval setting is ON). Turning the manager OFF cancels orders it placed that are still open. Other write tools (options, crypto, watchlists, alerts, scans) remain refused."
    })
}

fn number_string(v: &Value, key: &str, required: bool) -> Result<Option<String>, String> {
    match v.get(key) {
        None | Some(Value::Null) => {
            if required {
                Err(format!("`{key}` is required"))
            } else {
                Ok(None)
            }
        }
        Some(Value::Number(n)) => {
            let f = n.as_f64().unwrap_or(f64::NAN);
            if !f.is_finite() || f <= 0.0 {
                return Err(format!("`{key}` must be a positive number"));
            }
            Ok(Some(n.to_string()))
        }
        Some(Value::String(s)) => {
            let t = s.trim().replace(['$', ','], "");
            if t.is_empty() {
                return Err(format!("`{key}` must not be empty"));
            }
            let f: f64 = t
                .parse()
                .map_err(|_| format!("`{key}` must be a number, got '{s}'"))?;
            if !f.is_finite() || f <= 0.0 {
                return Err(format!("`{key}` must be positive"));
            }
            if f >= 10_000_000.0 {
                return Err(format!("`{key}` is unreasonably large"));
            }
            // Keep a plain decimal string without exponent notation.
            let out = if t.contains('.') {
                let trimmed = t.trim_end_matches('0').trim_end_matches('.');
                if trimmed.is_empty() {
                    "0".into()
                } else {
                    trimmed.to_string()
                }
            } else {
                t
            };
            Ok(Some(out))
        }
        Some(_) => Err(format!("`{key}` must be a number")),
    }
}

/// Validate the simplified equity ticket and build the Robinhood args
/// (without account_number / ref_id). Only regular-hours market and limit
/// orders are enabled here.
pub fn build_order(input: &Value) -> Result<Value, String> {
    let sym_raw = input["symbol"].as_str().unwrap_or("").trim();
    if sym_raw.is_empty() {
        return Err("`symbol` is required (e.g. AAPL)".into());
    }
    let symbol = robinhood::normalize_symbol(sym_raw)?;
    let side = input["side"]
        .as_str()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if side != "buy" && side != "sell" {
        return Err("`side` must be buy or sell".into());
    }
    let otype = input["type"]
        .as_str()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if otype != "market" && otype != "limit" {
        return Err("`type` must be market or limit".into());
    }
    let qty = number_string(input, "quantity", true)?.unwrap();
    let qf: f64 = qty.parse().unwrap_or(0.0);
    let fractional = (qf.fract()).abs() > 1e-9;
    let tif = match input["time_in_force"]
        .as_str()
        .unwrap_or("gfd")
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "gfd" | "" => "gfd".to_string(),
        "gtc" => "gtc".to_string(),
        _ => return Err("`time_in_force` must be gfd or gtc".into()),
    };
    if input
        .get("market_hours")
        .and_then(|v| v.as_str())
        .is_some_and(|m| !m.trim().is_empty() && m.trim() != "regular_hours")
    {
        return Err("Only regular-hours orders (9:30–16:00 ET) are enabled in this ticket. Use the Robinhood app for extended-hours orders.".into());
    }
    let mut order = json!({
        "symbol": symbol,
        "side": side,
        "type": otype,
        "quantity": qty,
        "time_in_force": tif,
        "market_hours": "regular_hours",
    });
    if otype == "limit" {
        if fractional {
            return Err("Limit orders take whole shares only.".into());
        }
        let lp = number_string(input, "limit_price", true)?.unwrap();
        order["limit_price"] = json!(lp);
    } else if fractional && tif != "gfd" {
        return Err("Fractional market orders must be good-for-day (gfd).".into());
    }
    Ok(order)
}

fn public_order(order: &Value, acct: &AgenticAccount) -> Value {
    let mut o = order.clone();
    if let Some(obj) = o.as_object_mut() {
        obj.insert("account".into(), json!(acct.label));
        obj.insert("account_mask".into(), json!(acct.mask));
    }
    o
}

fn parse_result(text: &str) -> Value {
    serde_json::from_str::<Value>(text).unwrap_or(Value::Null)
}

fn extract_order_id(text: &str) -> String {
    let v = parse_result(text);
    for ptr in [
        "/data/id",
        "/data/order_id",
        "/data/order/id",
        "/data/order/order_id",
        "/id",
        "/order_id",
    ] {
        if let Some(s) = v.pointer(ptr).and_then(|x| x.as_str()) {
            if !s.trim().is_empty() {
                return s.trim().to_string();
            }
        }
    }
    String::new()
}

fn fmt_price(x: f64) -> String {
    if x >= 1.0 {
        format!("{x:.2}")
    } else {
        format!("{x:.4}")
    }
}

fn fmt_qty(x: f64) -> String {
    if (x.fract()).abs() < 1e-9 {
        format!("{}", x.round() as i64)
    } else {
        format!("{x:.6}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_string()
    }
}

fn new_ref_id(symbol: &str, side: &str) -> String {
    format!(
        "investor-mcp-{}-{}-{}-{}",
        (now_unix() * 1000.0) as u64,
        symbol,
        side,
        std::process::id()
    )
}

fn clean_ref_id(input: &Value) -> Option<String> {
    let s = input
        .get("ref_id")
        .or_else(|| input.get("order_ref"))
        .and_then(|v| v.as_str())?
        .trim();
    if s.len() < 12 || s.len() > 96 || !s.starts_with("investor-mcp-") {
        return None;
    }
    if !s
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return None;
    }
    Some(s.to_string())
}

fn track_order(
    cfg: &Config,
    acct: &AgenticAccount,
    order: &Value,
    ref_id: &str,
    order_id: &str,
    managed: bool,
    status: &str,
) {
    let _ = mutate_state(cfg, |state| {
        if let Some(arr) = state["open_orders"].as_array_mut() {
            arr.push(json!({
                "order_id": order_id,
                "ref_id": ref_id,
                "symbol": order["symbol"],
                "side": order["side"],
                "type": order["type"],
                "quantity": order["quantity"],
                "limit_price": order.get("limit_price"),
                "managed": managed,
                "status": status,
                "placed_at": now_iso(),
                "placed_unix": now_unix(),
                "account_mask": acct.mask,
            }));
            if arr.len() > 100 {
                let drop = arr.len() - 100;
                arr.drain(0..drop);
            }
        }
    });
}

fn update_open_order_status(cfg: &Config, order_id: &str, status: &str, extra: Value) {
    if order_id.trim().is_empty() {
        return;
    }
    let _ = mutate_state(cfg, |state| {
        if let Some(arr) = state["open_orders"].as_array_mut() {
            for o in arr.iter_mut().rev() {
                if o["order_id"].as_str() == Some(order_id) {
                    o["status"] = json!(status);
                    if let Some(obj) = extra.as_object() {
                        for (k, v) in obj {
                            o[k] = v.clone();
                        }
                    }
                    o["updated_at"] = json!(now_iso());
                    break;
                }
            }
        }
    });
}

/// Run the Robinhood order preview (`review_equity_order`, a simulation).
/// Allowed while signed in even if the trading switch is OFF. Returns a stable
/// `ref_id` that the caller can pass back to `/api/trading/place`.
pub fn preview(cfg: &Config, http: &HttpClient, input: &Value) -> Result<Value, String> {
    let order = build_order(input)?;
    let acct = agentic_account(cfg, http)?;
    let ref_id = clean_ref_id(input).unwrap_or_else(|| {
        new_ref_id(
            order["symbol"].as_str().unwrap_or("SYM"),
            order["side"].as_str().unwrap_or("side"),
        )
    });
    let mut full = order.clone();
    full["account_number"] = json!(acct.number);
    let text = sites::call_order_tool(cfg, http, "review_equity_order", &full)?;
    Ok(json!({
        "ok": true,
        "dry_run": true,
        "ref_id": ref_id,
        "order": public_order(&order, &acct),
        "preview_text": text,
        "preview": parse_result(&text),
        "note": "Preview only — no order was placed. Review the alerts and quote, then approve to submit. The ref_id is reused if you retry this order."
    }))
}

fn place_internal(
    cfg: &Config,
    http: &HttpClient,
    input: &Value,
    confirm: &str,
    managed: bool,
) -> Result<Value, String> {
    if confirm.trim() != "APPROVE" {
        return Err(
            "Explicit approval required: confirm must be APPROVE after you review the preview."
                .into(),
        );
    }
    let start_state = read_state(cfg);
    if !start_state["active"].as_bool().unwrap_or(false) {
        return Err("AI Stock Manager is OFF. Turn the AI Stock Manager switch ON first.".into());
    }
    let start_epoch = state_epoch(&start_state);
    let order = build_order(input)?;
    let acct = agentic_account(cfg, http)?;
    let app_requires_approval = start_state["require_approval"].as_bool().unwrap_or(true);
    let broker_approval = approval_setting(cfg, http, &acct.number)?;
    if app_requires_approval && !broker_approval {
        return Err("Require my approval is ON, but Robinhood human trade approval is OFF for your MCP account. Turn on trade approvals in the Robinhood app first; investor-mcp refuses to submit an order that would execute without your approval there. (Or explicitly turn Require my approval OFF to allow operating without approval.)".into());
    }
    let ref_id = clean_ref_id(input).unwrap_or_else(|| {
        new_ref_id(
            order["symbol"].as_str().unwrap_or("SYM"),
            order["side"].as_str().unwrap_or("side"),
        )
    });
    // If a recent attempt for the same ticket has an UNKNOWN outcome, require
    // the caller to reuse that same ref_id instead of creating a possible
    // duplicate order with a fresh id.
    if let Some(prior) = read_state(cfg)["open_orders"]
        .as_array()
        .and_then(|a| {
            a.iter().find(|o| {
                o["status"].as_str() == Some("unknown_outcome")
                    && o["symbol"].as_str() == order["symbol"].as_str()
                    && o["side"].as_str() == order["side"].as_str()
                    && o["quantity"].as_str() == order["quantity"].as_str()
                    && o["ref_id"].as_str().is_some_and(|r| r != ref_id)
                    && o["placed_unix"]
                        .as_f64()
                        .map(|t| now_unix() - t < 86_400.0)
                        .unwrap_or(true)
            })
        })
        .map(|o| o["ref_id"].as_str().unwrap_or("").to_string())
    {
        return Err(format!("A previous order attempt for {} {} {} has UNKNOWN outcome (ref_id {prior}) — check Robinhood open orders/approvals first. If you retry, reuse that same ref_id; a new ref_id is refused for 24h to prevent a duplicate order.", order["symbol"].as_str().unwrap_or(""), order["side"].as_str().unwrap_or(""), order["quantity"].as_str().unwrap_or("")));
    }
    let mut full = order.clone();
    full["account_number"] = json!(acct.number);
    // Always re-run the read-only preview right before submitting.
    let preview_text = match sites::call_order_tool(cfg, http, "review_equity_order", &full) {
        Ok(t) => t,
        Err(e) => {
            let _ = append_log(
                cfg,
                json!({"action": "place", "ok": false, "status": "preview_failed", "order": public_order(&order, &acct), "ref_id": ref_id, "error": truncate_chars(&e, 500)}),
            );
            return Err(format!(
                "Order preview failed, so nothing was submitted: {e}"
            ));
        }
    };
    // A switch toggle / approval change during preview invalidates this pass.
    let now_state = read_state(cfg);
    if !now_state["active"].as_bool().unwrap_or(false) || state_epoch(&now_state) != start_epoch {
        let _ = append_log(
            cfg,
            json!({"action": "place", "ok": false, "status": "aborted_switch_changed", "order": public_order(&order, &acct), "ref_id": ref_id}),
        );
        return Err("AI Stock Manager switch or approval setting changed during preview — order was not submitted.".into());
    }
    if app_requires_approval {
        match approval_setting(cfg, http, &acct.number) {
            Ok(true) => {}
            Ok(false) => {
                let _ = append_log(
                    cfg,
                    json!({"action": "place", "ok": false, "status": "aborted_broker_approval_off", "order": public_order(&order, &acct), "ref_id": ref_id}),
                );
                return Err("Robinhood human trade approval changed to OFF during preview — order was not submitted.".into());
            }
            Err(e) => {
                return Err(format!(
                    "Could not re-verify Robinhood human trade approval, so nothing was submitted: {e}"
                ));
            }
        }
    }
    full["ref_id"] = json!(ref_id);
    match sites::call_order_tool(cfg, http, "place_equity_order", &full) {
        Ok(text) => {
            let order_id = extract_order_id(&text);
            let _ = append_log(
                cfg,
                json!({
                    "action": "place",
                    "ok": true,
                    "status": "submitted",
                    "managed": managed,
                    "order": public_order(&order, &acct),
                    "ref_id": ref_id,
                    "order_id": order_id,
                    "result": truncate_chars(&text, 1200)
                }),
            );
            track_order(cfg, &acct, &order, &ref_id, &order_id, managed, "open");
            if managed {
                let after = read_state(cfg);
                if !after["active"].as_bool().unwrap_or(false) || state_epoch(&after) != start_epoch
                {
                    if !order_id.is_empty() {
                        let args = json!({"account_number": acct.number, "order_id": order_id});
                        let cancel_res =
                            sites::call_order_tool(cfg, http, "cancel_equity_order", &args);
                        if cancel_res.is_ok() {
                            update_open_order_status(
                                cfg,
                                &order_id,
                                "cancelled",
                                json!({"cancel_reason": "manager switched OFF / approval changed while order was in flight"}),
                            );
                        }
                        let _ = append_log(
                            cfg,
                            json!({"action": "cancel_on_off", "ok": cancel_res.is_ok(), "order_id": order_id, "ref_id": ref_id, "managed": true}),
                        );
                    }
                    return Err("AI Stock Manager switch or approval setting changed while the order was in flight; the order was submitted but cancellation was requested — check Robinhood open orders. Do not resubmit automatically.".into());
                }
            }
            Ok(json!({
                "ok": true,
                "status": "submitted",
                "order": public_order(&order, &acct),
                "ref_id": ref_id,
                "order_id": order_id,
                "preview_text": preview_text,
                "result_text": text,
                "result": parse_result(&text),
                "require_approval": app_requires_approval,
                "broker_approval_required": broker_approval,
                "note": if broker_approval {
                    "Order submitted to Robinhood. Because Robinhood human trade approval is ON, review and approve or decline it in your Robinhood app — nothing executes without that approval."
                } else if app_requires_approval {
                    "Order submitted to Robinhood (Robinhood human approval is OFF, so it may execute immediately)."
                } else {
                    "Order submitted WITHOUT approval (Require my approval is OFF and Robinhood human trade approval is OFF) — it may execute immediately."
                }
            }))
        }
        Err(e) => {
            // The request may have reached Robinhood before the timeout/error.
            // Never claim "not placed" when the outcome is unknown.
            let msg = format!("Order outcome UNKNOWN: Robinhood did not confirm whether the order was placed (it may have been accepted). Do NOT retry with a new order id/ref_id; check Robinhood open orders and approvals first, then retry only with the same ref_id `{ref_id}`. Detail: {e}");
            let _ = append_log(
                cfg,
                json!({"action": "place", "ok": false, "status": "unknown_outcome", "managed": managed, "order": public_order(&order, &acct), "ref_id": ref_id, "error": truncate_chars(&e, 500)}),
            );
            track_order(cfg, &acct, &order, &ref_id, "", managed, "unknown_outcome");
            Err(msg)
        }
    }
}

/// Submit a manual equity order. Requires switch ON + confirm = "APPROVE" +
/// Robinhood's human trade approval ON while Require my approval is ON.
pub fn place(
    cfg: &Config,
    http: &HttpClient,
    input: &Value,
    confirm: &str,
) -> Result<Value, String> {
    place_internal(cfg, http, input, confirm, false)
}

/// Cancel an open equity order by id. Allowed even while the manager is OFF
/// (cancelling is risk-reducing), but still requires explicit confirmation.
pub fn cancel(
    cfg: &Config,
    http: &HttpClient,
    input: &Value,
    confirm: &str,
) -> Result<Value, String> {
    if confirm.trim() != "APPROVE" {
        return Err("Explicit confirmation required: confirm must be APPROVE.".into());
    }
    let order_id = input["order_id"].as_str().unwrap_or("").trim().to_string();
    if order_id.is_empty() {
        return Err("`order_id` is required (from get_equity_orders)".into());
    }
    let acct = agentic_account(cfg, http)?;
    let args = json!({"account_number": acct.number, "order_id": order_id});
    match sites::call_order_tool(cfg, http, "cancel_equity_order", &args) {
        Ok(text) => {
            update_open_order_status(cfg, &order_id, "cancelled", json!({}));
            let _ = append_log(
                cfg,
                json!({"action": "cancel", "ok": true, "order_id": order_id, "account_mask": acct.mask, "result": truncate_chars(&text, 800)}),
            );
            Ok(json!({
                "ok": true,
                "status": "cancelled",
                "order_id": order_id,
                "account_mask": acct.mask,
                "result_text": text,
                "result": parse_result(&text)
            }))
        }
        Err(e) => {
            let _ = append_log(
                cfg,
                json!({"action": "cancel", "ok": false, "order_id": order_id, "account_mask": acct.mask, "error": truncate_chars(&e, 500)}),
            );
            Err(format!("Cancel failed: {e}"))
        }
    }
}

/// Best-effort cancellation of manager-placed orders that are still tracked as
/// open. Called when the AI Stock Manager switch is turned OFF.
pub fn cancel_managed_open_orders(cfg: &Config, http: &HttpClient) -> Value {
    let state = read_state(cfg);
    let mut ids: Vec<String> = Vec::new();
    for o in state["open_orders"].as_array().into_iter().flatten() {
        if o["managed"].as_bool() == Some(true)
            && o["status"].as_str() == Some("open")
            && !o["order_id"].as_str().unwrap_or("").is_empty()
        {
            let id = o["order_id"].as_str().unwrap_or("").to_string();
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    let mut cancelled = 0usize;
    let mut errors = 0usize;
    if ids.is_empty() {
        return json!({"ok": true, "attempted": 0, "cancelled": 0, "errors": 0});
    }
    let acct = match agentic_account(cfg, http) {
        Ok(a) => a,
        Err(e) => {
            return json!({"ok": false, "attempted": ids.len(), "cancelled": 0, "errors": ids.len(), "error": e});
        }
    };
    for id in &ids {
        let args = json!({"account_number": acct.number, "order_id": id});
        match sites::call_order_tool(cfg, http, "cancel_equity_order", &args) {
            Ok(_) => {
                cancelled += 1;
                update_open_order_status(
                    cfg,
                    id,
                    "cancelled",
                    json!({"cancel_reason": "AI Stock Manager switched OFF"}),
                );
                let _ = append_log(
                    cfg,
                    json!({"action": "cancel_on_off", "ok": true, "order_id": id, "account_mask": acct.mask}),
                );
            }
            Err(e) => {
                errors += 1;
                let _ = append_log(
                    cfg,
                    json!({"action": "cancel_on_off", "ok": false, "order_id": id, "account_mask": acct.mask, "error": truncate_chars(&e, 400)}),
                );
            }
        }
    }
    json!({"ok": errors == 0, "attempted": ids.len(), "cancelled": cancelled, "errors": errors})
}

// ---------------------------------------------------- account / market helpers

struct AccountSnapshot {
    total_value: f64,
    buying_power: f64,
}

fn account_snapshot(
    cfg: &Config,
    http: &HttpClient,
    acct: &AgenticAccount,
) -> Result<AccountSnapshot, String> {
    let text = sites::call_read_only_tool(
        cfg,
        http,
        sites::ROBINHOOD_SITE,
        "get_portfolio",
        &json!({"account_number": acct.number}),
    )?;
    let v: Value =
        serde_json::from_str(&text).map_err(|e| format!("get_portfolio returned bad JSON: {e}"))?;
    let d = v.get("data").unwrap_or(&v);
    let total_value = crate::util::as_f64(&d["total_value"]).unwrap_or(0.0);
    let buying_power = crate::util::as_f64(&d["buying_power"]["buying_power"])
        .or_else(|| crate::util::as_f64(&d["buying_power"]))
        .or_else(|| crate::util::as_f64(&d["cash"]))
        .unwrap_or(0.0);
    if !total_value.is_finite() || total_value < 1.0 {
        return Err(
            "account total value is unavailable — refusing to size trades without a real balance"
                .into(),
        );
    }
    if !buying_power.is_finite() || buying_power <= 0.0 {
        return Err("account buying power is unavailable or zero — refusing new buys".into());
    }
    Ok(AccountSnapshot {
        total_value,
        buying_power,
    })
}

fn positions_map(
    cfg: &Config,
    http: &HttpClient,
    acct: &AgenticAccount,
) -> Result<HashMap<String, f64>, String> {
    let text = sites::call_read_only_tool(
        cfg,
        http,
        sites::ROBINHOOD_SITE,
        "get_equity_positions",
        &json!({"account_number": acct.number}),
    )?;
    let v: Value = serde_json::from_str(&text)
        .map_err(|e| format!("get_equity_positions returned bad JSON: {e}"))?;
    let arr = v
        .pointer("/data/positions")
        .and_then(|x| x.as_array())
        .cloned()
        .unwrap_or_default();
    let mut out: HashMap<String, f64> = HashMap::new();
    for p in arr {
        let sym = p["symbol"]
            .as_str()
            .unwrap_or("")
            .trim()
            .to_ascii_uppercase();
        let qty = crate::util::as_f64(&p["quantity"])
            .or_else(|| crate::util::as_f64(&p["shares_available_for_sells"]))
            .unwrap_or(0.0);
        if !sym.is_empty() && qty > 0.0 {
            *out.entry(sym).or_insert(0.0) += qty;
        }
    }
    Ok(out)
}

fn market_quotes(cfg: &Config, http: &HttpClient, symbols: &[String]) -> HashMap<String, f64> {
    let mut out = HashMap::new();
    if symbols.is_empty() {
        return out;
    }
    let args = json!({"symbols": symbols});
    let Ok(text) =
        sites::call_read_only_tool(cfg, http, sites::ROBINHOOD_SITE, "get_equity_quotes", &args)
    else {
        return out;
    };
    let Ok(v) = serde_json::from_str::<Value>(&text) else {
        return out;
    };
    for r in v
        .pointer("/data/results")
        .and_then(|x| x.as_array())
        .into_iter()
        .flatten()
    {
        let sym = r["symbol"]
            .as_str()
            .unwrap_or("")
            .trim()
            .to_ascii_uppercase();
        let price = crate::util::as_f64(&r["quote"]["last_trade_price"])
            .or_else(|| crate::util::as_f64(&r["quote"]["last_non_reg_trade_price"]))
            .or_else(|| crate::util::as_f64(&r["close"]["price"]))
            .or_else(|| crate::util::as_f64(&r["price"]))
            .or_else(|| crate::util::as_f64(&r["last_trade_price"]));
        if !sym.is_empty() {
            if let Some(p) = price.filter(|p| p.is_finite() && *p > 0.0) {
                out.insert(sym, p);
            }
        }
    }
    out
}

fn slot_from_play(play: &Value) -> Option<Slot> {
    if let Some(key) = play["slot"].as_str() {
        if let Some(slot) = Slot::from_key(key.trim().to_ascii_uppercase().as_str()) {
            return Some(slot);
        }
    }
    None
}

fn market_open_now(now: f64) -> bool {
    let et = eastern_time(now);
    (1..=5).contains(&et.weekday)
        && !is_market_holiday(&et.date)
        && et.minutes_of_day >= 9 * 60 + 30
        && et.minutes_of_day < 16 * 60
}

fn entry_window_open(play: &Value, session: &str, now: f64) -> bool {
    let et = eastern_time(now);
    if et.date != session || is_market_holiday(session) || !(1..=5).contains(&et.weekday) {
        return false;
    }
    let Some(slot) = slot_from_play(play) else {
        return false;
    };
    et.hour * 60 + et.minute >= slot.start_min() && et.hour * 60 + et.minute < slot.end_min()
}

fn window_end_unix(now: f64, session: &str, slot: Slot) -> f64 {
    let et = eastern_time(now);
    let days = days_between(&et.date, session).unwrap_or(0);
    let current = (et.hour * 60 + et.minute) as i64 * 60 + et.second as i64;
    let target = slot.end_min() as i64 * 60;
    now + (days * 86_400 + target - current) as f64
}

fn size_entry(
    play: &Value,
    limit_price: f64,
    account_value: f64,
    buying_power: f64,
    remaining_budget: f64,
) -> Option<f64> {
    let stop = play["stop"].as_f64().unwrap_or(0.0);
    if !limit_price.is_finite() || limit_price <= 0.0 || stop <= 0.0 || stop >= limit_price {
        return None;
    }
    let suggested = play["account_fit"]["suggested_shares"]
        .as_f64()
        .or_else(|| play["sizing_example"]["shares"].as_f64())
        .unwrap_or(0.0)
        .floor();
    if suggested < 1.0 {
        return None;
    }
    let risk_ps = (limit_price - stop).max(0.01);
    let by_risk = (account_value * MAX_RISK_PER_TRADE_PCT / 100.0 / risk_ps).floor();
    let by_position = (account_value * MAX_SINGLE_POSITION_PCT / 100.0 / limit_price).floor();
    let by_buying_power = (buying_power / limit_price).floor();
    let by_budget = (remaining_budget.max(0.0) / limit_price).floor();
    let qty = suggested
        .min(by_risk)
        .min(by_position)
        .min(by_buying_power)
        .min(by_budget)
        .floor();
    if qty >= 1.0 {
        Some(qty)
    } else {
        None
    }
}

/// For a candidate play, decide the limit price at which an entry can be
/// placed right now. Breakouts require a live quote at/above the trigger and
/// inside the entry zone; they never rest a limit below the trigger.
fn entry_limit_for(meta: &Value, quote: Option<f64>) -> Result<f64, String> {
    let etype = meta["entry_type"].as_str().unwrap_or("BUY_LIMIT");
    let low = meta["entry_low"].as_f64().unwrap_or(0.0);
    let high = meta["entry_high"].as_f64().unwrap_or(0.0);
    let reference = meta["reference"].as_f64().unwrap_or(0.0);
    let stop = meta["stop"].as_f64().unwrap_or(0.0);
    if !reference.is_finite() || reference <= 0.0 {
        return Err("missing entry reference".into());
    }
    if etype == "STOP_BREAKOUT" {
        let trigger = meta["trigger"].as_f64().unwrap_or(reference);
        if stop > 0.0 && trigger <= stop {
            return Err("breakout trigger is not above the stop".into());
        }
        let q = quote.ok_or_else(|| {
            "waiting for a live quote to confirm the breakout trigger".to_string()
        })?;
        if q < trigger {
            return Err(format!(
                "waiting for price to reach the ${} breakout trigger (now ${})",
                fmt_price(trigger),
                fmt_price(q)
            ));
        }
        let cap = if high > 0.0 { high } else { trigger * 1.008 };
        if q > cap {
            return Err(format!(
                "price ${} is above the breakout entry zone (${}–${}) — not chasing",
                fmt_price(q),
                fmt_price(trigger),
                fmt_price(cap)
            ));
        }
        return Ok(cap.max(trigger));
    }
    if stop > 0.0 {
        if let Some(q) = quote {
            if q < stop {
                return Err(format!(
                    "price ${} is below the ${} stop — setup invalidated",
                    fmt_price(q),
                    fmt_price(stop)
                ));
            }
        }
    }
    let (lo, hi) = if low > 0.0 && high >= low {
        (low, high)
    } else {
        (reference, reference)
    };
    Ok(reference.clamp(lo, hi))
}

#[derive(Debug, Clone, PartialEq)]
struct ExitAction {
    kind: &'static str,
    qty: f64,
    order_type: &'static str,
    limit_price: Option<f64>,
}

/// Decide what exit (if any) a managed plan needs right now. Only sells shares
/// actually held, and only during the regular US session.
fn exit_decision(plan: &Value, held_qty: f64, last: Option<f64>, now: f64) -> Option<ExitAction> {
    if !market_open_now(now) {
        return None;
    }
    let qty_ordered = plan["qty_ordered"].as_f64().unwrap_or(0.0);
    let qty_remaining = plan["qty_remaining"].as_f64().unwrap_or(qty_ordered);
    let available = qty_remaining.min(held_qty).floor();
    if available < 1.0 {
        return None;
    }
    let et = eastern_time(now);
    let exit_by = plan["exit_by"].as_str().unwrap_or("");
    let time_due = !exit_by.is_empty()
        && (et.date.as_str() > exit_by
            || (et.date.as_str() == exit_by && et.minutes_of_day >= 15 * 60 + 45));
    if time_due {
        return Some(ExitAction {
            kind: "time",
            qty: available,
            order_type: "market",
            limit_price: None,
        });
    }
    let stop = plan["stop"].as_f64().unwrap_or(0.0);
    let entry = plan["entry_price"].as_f64().unwrap_or(0.0);
    let t1 = plan["target_1"].as_f64().unwrap_or(0.0);
    let t2 = plan["target_2"].as_f64().unwrap_or(0.0);
    let t1_done = plan["t1_done"].as_bool().unwrap_or(false);
    let last = last?;
    let effective_stop = if t1_done { stop.max(entry) } else { stop };
    if effective_stop > 0.0 && last <= effective_stop {
        return Some(ExitAction {
            kind: "stop",
            qty: available,
            order_type: "market",
            limit_price: None,
        });
    }
    if !t1_done && t1 > 0.0 && last >= t1 {
        let half = (qty_ordered / 2.0).floor().max(1.0).min(available);
        return Some(ExitAction {
            kind: "target_1",
            qty: half,
            order_type: "limit",
            limit_price: Some(t1),
        });
    }
    if t1_done && t2 > 0.0 && last >= t2 {
        return Some(ExitAction {
            kind: "target_2",
            qty: available,
            order_type: "limit",
            limit_price: Some(t2),
        });
    }
    None
}

fn active_with_epoch(cfg: &Config, epoch: u64) -> bool {
    let st = read_state(cfg);
    st["active"].as_bool().unwrap_or(false) && state_epoch(&st) == epoch
}

// ---------------------------------------------------- AI stock manager

enum EntryClaim {
    Skip(String),
    Proposal,
    Auto,
}

/// Build candidate orders from saved slates for `session`: only grade A/B
/// LONG plays whose Trade Intelligence mind verdict is GO. Candidates are
/// deduped by symbol across strategies and use a rank-independent key
/// (`session|symbol`) so a refresh that reorders rank cannot re-buy the same
/// stock or make a new stock reuse an already-handled play id.
fn manager_candidates(cfg: &Config, session: &str) -> Vec<(String, Value, Value)> {
    let mut out: Vec<(String, Value, Value)> = Vec::new();
    let mut seen_symbols: HashSet<String> = HashSet::new();
    let mut slates: Vec<(&str, std::path::PathBuf)> = Vec::new();
    let (seven_json, _) = crate::playbook::playbook_paths(cfg, session);
    slates.push(("seven_plays", seven_json));
    for id in ["daily_mover", "ride_sell", "smalls", "mind_move"] {
        slates.push((
            id,
            crate::performance::strategy_dir(cfg, id).join(format!("{session}.json")),
        ));
    }
    for (strategy_id, path) in slates {
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(slate) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        if slate["session_date"].as_str() != Some(session) {
            continue;
        }
        let Some(plays) = slate["plays"].as_array() else {
            continue;
        };
        for play in plays {
            if play["mind"]["verdict"].as_str() != Some("GO") {
                continue;
            }
            if play["direction"].as_str() != Some("LONG") {
                continue;
            }
            let grade = play["grade"]
                .as_str()
                .unwrap_or("")
                .trim()
                .to_ascii_uppercase();
            if grade != "A" && grade != "B" {
                continue;
            }
            let sym = play["symbol"]
                .as_str()
                .unwrap_or("")
                .trim()
                .to_ascii_uppercase();
            if sym.is_empty() || !seen_symbols.insert(sym.clone()) {
                continue;
            }
            let stop = play["stop"].as_f64().unwrap_or(0.0);
            let target_1 = play["target_1"].as_f64().unwrap_or(0.0);
            let target_2 = play["target_2"].as_f64().unwrap_or(0.0);
            let exit_by = play["exit_by"].as_str().unwrap_or("").to_string();
            let reference = play["entry"]["reference"]
                .as_f64()
                .or_else(|| play["entry"]["low"].as_f64())
                .unwrap_or(0.0);
            if stop <= 0.0 || target_1 <= 0.0 || reference <= 0.0 || exit_by.is_empty() {
                continue;
            }
            let qty_f = play["account_fit"]["suggested_shares"]
                .as_f64()
                .or_else(|| play["sizing_example"]["shares"].as_f64())
                .unwrap_or(0.0)
                .floor();
            if qty_f < 1.0 || qty_f > 100_000.0 {
                continue;
            }
            let play_id = play["id"].as_str().unwrap_or(&sym).to_string();
            let key = format!("{session}|{sym}");
            let meta = json!({
                "key": key,
                "session_date": session,
                "play_id": play_id,
                "symbol": sym,
                "strategy": play["style"].as_str().unwrap_or(""),
                "grade": grade,
                "thesis": truncate_chars(play["thesis"].as_str().unwrap_or(""), 280),
                "headline": play["mind"]["headline"].as_str().unwrap_or(""),
                "entry_type": play["entry"]["type"].as_str().unwrap_or("BUY_LIMIT"),
                "entry_low": play["entry"]["low"],
                "entry_high": play["entry"]["high"],
                "trigger": play["entry"]["trigger"],
                "reference": reference,
                "stop": stop,
                "target_1": target_1,
                "target_2": target_2,
                "exit_by": exit_by,
                "slot": play["slot"].clone(),
                "strategy_id": strategy_id,
            });
            let mut input = json!({
                "symbol": sym,
                "side": "buy",
                "type": "limit",
                "quantity": fmt_qty(qty_f),
                "limit_price": fmt_price(reference),
                "time_in_force": "gfd"
            });
            if let Some(obj) = input.as_object_mut() {
                obj.insert("_meta".into(), meta);
            }
            out.push((strategy_id.to_string(), play.clone(), input));
        }
    }
    out.sort_by(|a, b| {
        let key = |(sid, p, _): &(String, Value, Value)| {
            (
                sid.clone(),
                p["symbol"].as_str().unwrap_or("").to_string(),
                p["id"].as_str().unwrap_or("").to_string(),
            )
        };
        key(a).cmp(&key(b))
    });
    out
}

fn make_plan(
    meta: &Value,
    qty: f64,
    limit_price: f64,
    ref_id: &str,
    order_id: &str,
    status: &str,
    now: f64,
) -> Value {
    let sym = meta["symbol"].as_str().unwrap_or("").to_string();
    json!({
        "id": format!("plan-{}-{}-{status}", (now * 1000.0) as u64, sym),
        "symbol": sym,
        "strategy_id": meta["strategy_id"],
        "play_id": meta["play_id"],
        "session_date": meta["session_date"],
        "entry_ref_id": ref_id,
        "entry_order_id": order_id,
        "qty_ordered": qty,
        "qty_remaining": qty,
        "entry_price": limit_price,
        "stop": meta["stop"],
        "target_1": meta["target_1"],
        "target_2": meta["target_2"],
        "exit_by": meta["exit_by"],
        "t1_done": false,
        "t2_done": false,
        "status": status,
        "skip_exit_sig": "",
        "created_at": now_iso(),
        "created_unix": now,
    })
}

fn plan_order_fields(meta: &Value) -> Value {
    json!({
        "symbol": meta["symbol"],
        "side": "buy",
        "type": "limit",
        "time_in_force": "gfd",
        "strategy_id": meta["strategy_id"],
        "play_id": meta["play_id"],
        "strategy": meta["strategy"],
        "grade": meta["grade"],
        "thesis": meta["thesis"],
        "headline": meta["headline"],
        "stop": meta["stop"],
        "target_1": meta["target_1"],
        "target_2": meta["target_2"],
        "exit_by": meta["exit_by"],
        "entry_type": meta["entry_type"],
        "slot": meta["slot"],
        "intent": "entry",
    })
}

fn add_proposal(state: &mut Value, proposal: Value) {
    if let Some(arr) = state["proposals"].as_array_mut() {
        arr.insert(0, proposal);
        if arr.len() > 100 {
            arr.truncate(100);
        }
    } else {
        state["proposals"] = json!([proposal]);
    }
}

fn update_plan_after_exit(cfg: &Config, plan_id: &str, kind: &str, qty: f64) -> Result<(), String> {
    mutate_state(cfg, |state| {
        if let Some(arr) = state["managed_positions"].as_array_mut() {
            if let Some(p) = arr.iter_mut().find(|p| p["id"].as_str() == Some(plan_id)) {
                let old = p["qty_remaining"].as_f64().unwrap_or(0.0);
                let left = (old - qty).max(0.0);
                p["qty_remaining"] = json!(left);
                if kind == "target_1" {
                    p["t1_done"] = json!(true);
                }
                if kind == "target_2" {
                    p["t2_done"] = json!(true);
                }
                if left <= 1e-6 {
                    p["status"] = json!("exited");
                    p["exited_at"] = json!(now_iso());
                } else {
                    p["last_exit_kind"] = json!(kind);
                    p["last_exit_qty"] = json!(qty);
                    p["last_exit_at"] = json!(now_iso());
                }
            }
        }
    })
}

fn manage_exits(
    cfg: &Config,
    http: &HttpClient,
    start_epoch: u64,
    now: f64,
) -> Result<Value, String> {
    let st = read_state(cfg);
    if !st["active"].as_bool().unwrap_or(false) {
        return Ok(json!({"checked": 0, "note": "manager OFF"}));
    }
    let plans: Vec<Value> = st["managed_positions"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|p| matches!(p["status"].as_str(), Some("open") | Some("entry_unknown")))
        .collect();
    if plans.is_empty() {
        return Ok(json!({"checked": 0, "queued": 0, "submitted": 0, "errors": 0}));
    }
    let acct = agentic_account(cfg, http)?;
    let held = positions_map(cfg, http, &acct)?;
    let mut symbols: Vec<String> = plans
        .iter()
        .filter_map(|p| p["symbol"].as_str().map(|s| s.to_string()))
        .collect();
    symbols.sort();
    symbols.dedup();
    let quotes = market_quotes(cfg, http, &symbols);
    let mut queued = 0usize;
    let mut submitted = 0usize;
    let mut errors = 0usize;
    let mut notes: Vec<String> = Vec::new();
    let plan_count = plans.len();
    for mut plan in plans {
        if !active_with_epoch(cfg, start_epoch) {
            break;
        }
        let plan_id = plan["id"].as_str().unwrap_or("").to_string();
        let sym = plan["symbol"].as_str().unwrap_or("").to_string();
        if plan_id.is_empty() || sym.is_empty() {
            continue;
        }
        let held_qty = held.get(&sym).copied().unwrap_or(0.0);
        if plan["status"].as_str() == Some("entry_unknown") && held_qty > 0.0 {
            let _ = mutate_state(cfg, |state| {
                if let Some(arr) = state["managed_positions"].as_array_mut() {
                    if let Some(p) = arr
                        .iter_mut()
                        .find(|p| p["id"].as_str() == Some(plan_id.as_str()))
                    {
                        p["status"] = json!("open");
                        p["activated_from_unknown_entry"] = json!(true);
                    }
                }
            });
            plan["status"] = json!("open");
        }
        if plan["status"].as_str() != Some("open") {
            continue;
        }
        let Some(action) = exit_decision(&plan, held_qty, quotes.get(&sym).copied(), now) else {
            continue;
        };
        let et = eastern_time(now);
        let sig = format!(
            "{}|{}|{}|{}|{}",
            action.kind,
            et.date,
            fmt_qty(action.qty),
            action
                .limit_price
                .map(fmt_price)
                .unwrap_or_else(|| "-".into()),
            plan_id
        );
        let st_now = read_state(cfg);
        if !st_now["active"].as_bool().unwrap_or(false) || state_epoch(&st_now) != start_epoch {
            break;
        }
        let require = st_now["require_approval"].as_bool().unwrap_or(true);
        let plan_now = st_now["managed_positions"]
            .as_array()
            .and_then(|a| {
                a.iter()
                    .find(|p| p["id"].as_str() == Some(plan_id.as_str()))
            })
            .cloned()
            .unwrap_or_else(|| plan.clone());
        if plan_now["skip_exit_sig"].as_str() == Some(sig.as_str()) {
            continue;
        }
        // Expire stale exit proposals and skip if a live pending exit exists.
        let mut pending_exists = false;
        for prop in st_now["proposals"].as_array().into_iter().flatten() {
            if prop["intent"].as_str() == Some("exit")
                && prop["order"]["plan_id"].as_str() == Some(plan_id.as_str())
                && prop["status"].as_str() == Some("pending")
            {
                if proposal_expired(prop, now) {
                    let pid = prop["id"].as_str().unwrap_or("").to_string();
                    let _ = mutate_state(cfg, |state| {
                        if let Some(arr) = state["proposals"].as_array_mut() {
                            if let Some(p) = arr
                                .iter_mut()
                                .find(|p| p["id"].as_str() == Some(pid.as_str()))
                            {
                                p["status"] = json!("expired");
                                p["decided_at"] = json!(now_iso());
                            }
                        }
                    });
                } else {
                    pending_exists = true;
                }
            }
        }
        if pending_exists {
            continue;
        }
        let ref_id = new_ref_id(&sym, "sell");
        let mut order = json!({
            "symbol": sym,
            "side": "sell",
            "type": action.order_type,
            "quantity": fmt_qty(action.qty),
            "time_in_force": "gfd",
            "strategy_id": plan_now["strategy_id"],
            "play_id": plan_now["play_id"],
            "intent": "exit",
            "plan_id": plan_id,
            "exit_kind": action.kind,
            "exit_reason": match action.kind {
                "stop" => "stop loss triggered",
                "target_1" => "target 1 reached — sell half, move stop to breakeven",
                "target_2" => "target 2 reached — sell remainder",
                "time" => "exit_by 15:45 ET time stop",
                _ => "exit rule",
            },
            "exit_sig": sig,
        });
        if let Some(lp) = action.limit_price {
            order["limit_price"] = json!(fmt_price(lp));
        }
        if require {
            let proposal_id = format!("prop-exit-{}-{}", (now * 1000.0) as u64, sym);
            let prop = json!({
                "id": proposal_id,
                "key": format!("exit|{}|{}", plan_id, sig),
                "created_at": now_iso(),
                "created_unix": now,
                "expires_at": now + EXIT_PROPOSAL_TTL_SECS,
                "session_date": eastern_time(now).date,
                "status": "pending",
                "intent": "exit",
                "ref_id": ref_id,
                "order": order,
            });
            let added = mutate_state(cfg, |state| -> bool {
                if !state["active"].as_bool().unwrap_or(false) || state_epoch(state) != start_epoch
                {
                    return false;
                }
                // Avoid duplicate pending exit proposal for the same plan.
                let dup = state["proposals"]
                    .as_array()
                    .map(|a| {
                        a.iter().any(|p| {
                            p["intent"].as_str() == Some("exit")
                                && p["order"]["plan_id"].as_str() == Some(plan_id.as_str())
                                && p["status"].as_str() == Some("pending")
                        })
                    })
                    .unwrap_or(false);
                if dup {
                    return false;
                }
                add_proposal(state, prop.clone());
                true
            })?;
            if added {
                queued += 1;
                let _ = append_log(
                    cfg,
                    json!({"action": "manager_exit_proposal", "ok": true, "proposal_id": proposal_id, "order": order}),
                );
            }
        } else {
            let mut input = json!({
                "symbol": sym,
                "side": "sell",
                "type": action.order_type,
                "quantity": fmt_qty(action.qty),
                "time_in_force": "gfd",
                "ref_id": ref_id,
            });
            if let Some(lp) = action.limit_price {
                input["limit_price"] = json!(fmt_price(lp));
            }
            match place_internal(cfg, http, &input, "APPROVE", true) {
                Ok(res) => {
                    submitted += 1;
                    let _ = update_plan_after_exit(cfg, &plan_id, action.kind, action.qty);
                    let _ = append_log(
                        cfg,
                        json!({"action": "manager_exit_submitted", "ok": true, "plan_id": plan_id, "exit_kind": action.kind, "order": order, "ref_id": res["ref_id"]}),
                    );
                }
                Err(e) => {
                    errors += 1;
                    notes.push(format!("{sym}: {e}"));
                    let _ = mutate_state(cfg, |state| {
                        if let Some(arr) = state["managed_positions"].as_array_mut() {
                            if let Some(p) = arr
                                .iter_mut()
                                .find(|p| p["id"].as_str() == Some(plan_id.as_str()))
                            {
                                p["skip_exit_sig"] = json!(sig);
                                p["last_exit_error"] = json!(truncate_chars(&e, 300));
                            }
                        }
                    });
                }
            }
        }
    }
    Ok(json!({
        "checked": plan_count,
        "queued": queued,
        "submitted": submitted,
        "errors": errors,
        "notes": notes,
    }))
}

/// One manager pass: manages exits for previously submitted entries, reads
/// today's saved slates and either queues approval proposals (Require my
/// approval ON) or submits orders (OFF). Safe to call repeatedly; a tick lock
/// prevents overlapping passes, handled keys prevent duplicate buys, and all
/// state writes merge with the latest switches so OFF can never be undone by a
/// slow pass.
pub fn manager_tick(cfg: &Config, http: &HttpClient, now: f64) -> Result<Value, String> {
    let _tick_guard = match tick_lock().try_lock() {
        Ok(g) => g,
        Err(_) => {
            return Ok(json!({
                "ok": true,
                "active": is_active(cfg),
                "ticked": false,
                "note": "A manager check is already running — skipped to avoid duplicate orders."
            }))
        }
    };
    let start_state = read_state(cfg);
    if !start_state["active"].as_bool().unwrap_or(false) {
        return Ok(
            json!({"ok": true, "active": false, "ticked": false, "note": "AI Stock Manager is OFF"}),
        );
    }
    let start_epoch = state_epoch(&start_state);
    let require = start_state["require_approval"].as_bool().unwrap_or(true);
    let session = next_session_date(now).0;
    let mut created = 0usize;
    let mut submitted = 0usize;
    let mut errors = 0usize;
    let mut skipped = json!({
        "handled_or_pending": 0,
        "already_held": 0,
        "outside_window": 0,
        "waiting_or_zone": 0,
        "too_small": 0,
        "daily_cap": 0,
        "not_ready": 0,
    });
    let mut aborted = false;
    let mut notes: Vec<String> = Vec::new();

    // 1) Exits first: protect/reduce existing manager positions.
    let exit_summary = match manage_exits(cfg, http, start_epoch, now) {
        Ok(v) => v,
        Err(e) => {
            notes.push(format!("exit management: {e}"));
            json!({"checked": 0, "queued": 0, "submitted": 0, "errors": 0, "error": e})
        }
    };
    if !active_with_epoch(cfg, start_epoch) {
        aborted = true;
    }

    // 2) New entries: only if exit monitoring succeeded (never open new risk
    // while existing manager positions cannot be checked) and a real account
    // balance is readable.
    let candidates = manager_candidates(cfg, &session);
    let exits_ok = exit_summary.get("error").is_none();
    if !aborted && exits_ok && !candidates.is_empty() {
        let acct_res = agentic_account(cfg, http);
        let snap_res = acct_res.and_then(|a| {
            let snap = account_snapshot(cfg, http, &a)?;
            Ok((a, snap))
        });
        if let Err(e) = &snap_res {
            notes.push(format!("new entries skipped: {e}"));
            skipped["not_ready"] = json!(candidates.len());
        } else {
            let (acct, snap) = snap_res.unwrap();
            let held_res = positions_map(cfg, http, &acct);
            if let Err(e) = &held_res {
                notes.push(format!(
                    "new entries skipped: cannot read current positions: {e}"
                ));
                skipped["not_ready"] = json!(candidates.len());
            } else {
                let held = held_res.unwrap();
                let mut quote_symbols: Vec<String> = candidates
                    .iter()
                    .filter_map(|(_, _, input)| {
                        input["_meta"]["symbol"].as_str().map(|s| s.to_string())
                    })
                    .collect();
                quote_symbols.sort();
                quote_symbols.dedup();
                let quotes = market_quotes(cfg, http, &quote_symbols);
                for (_strategy_id, play, input) in &candidates {
                    if !active_with_epoch(cfg, start_epoch) {
                        aborted = true;
                        break;
                    }
                    let meta = input.get("_meta").cloned().unwrap_or(Value::Null);
                    let key = meta["key"].as_str().unwrap_or("").to_string();
                    let sym = meta["symbol"].as_str().unwrap_or("").to_string();
                    if key.is_empty() || sym.is_empty() {
                        continue;
                    }
                    if !entry_window_open(play, &session, now) {
                        skipped["outside_window"] =
                            json!(skipped["outside_window"].as_u64().unwrap_or(0) + 1);
                        continue;
                    }
                    // Snapshot for duplicate checks / limits.
                    let st = read_state(cfg);
                    let handled_dup = st["handled"]
                        .as_array()
                        .map(|a| a.iter().any(|x| x.as_str() == Some(key.as_str())))
                        .unwrap_or(false);
                    let pending_dup = st["proposals"]
                        .as_array()
                        .map(|a| {
                            a.iter().any(|p| {
                                p["intent"].as_str() != Some("exit")
                                    && p["order"]["symbol"].as_str() == Some(sym.as_str())
                                    && matches!(
                                        p["status"].as_str(),
                                        Some("pending") | Some("submitting") | Some("submitted")
                                    )
                                    && p["session_date"].as_str() == Some(session.as_str())
                            })
                        })
                        .unwrap_or(false);
                    let plan_dup = st["managed_positions"]
                        .as_array()
                        .map(|a| {
                            a.iter().any(|p| {
                                p["symbol"].as_str() == Some(sym.as_str())
                                    && matches!(
                                        p["status"].as_str(),
                                        Some("open") | Some("entry_unknown") | Some("exiting")
                                    )
                            })
                        })
                        .unwrap_or(false);
                    if handled_dup || pending_dup || plan_dup {
                        skipped["handled_or_pending"] =
                            json!(skipped["handled_or_pending"].as_u64().unwrap_or(0) + 1);
                        continue;
                    }
                    if held.get(&sym).copied().unwrap_or(0.0) > 0.0 {
                        skipped["already_held"] =
                            json!(skipped["already_held"].as_u64().unwrap_or(0) + 1);
                        continue;
                    }
                    let open_positions = st["managed_positions"]
                        .as_array()
                        .map(|a| {
                            a.iter()
                                .filter(|p| {
                                    matches!(
                                        p["status"].as_str(),
                                        Some("open") | Some("entry_unknown")
                                    )
                                })
                                .count()
                        })
                        .unwrap_or(0);
                    if open_positions >= MAX_OPEN_POSITIONS {
                        skipped["too_small"] =
                            json!(skipped["too_small"].as_u64().unwrap_or(0) + 1);
                        notes.push(format!(
                            "{sym}: max {MAX_OPEN_POSITIONS} open manager positions reached"
                        ));
                        continue;
                    }
                    let limit_price = match entry_limit_for(&meta, quotes.get(&sym).copied()) {
                        Ok(p) => p,
                        Err(_e) => {
                            skipped["waiting_or_zone"] =
                                json!(skipped["waiting_or_zone"].as_u64().unwrap_or(0) + 1);
                            continue;
                        }
                    };
                    let date = eastern_time(now).date.clone();
                    let committed = if st["daily_budget"]["date"].as_str() == Some(date.as_str()) {
                        st["daily_budget"]["committed"].as_f64().unwrap_or(0.0)
                    } else {
                        0.0
                    };
                    let daily_cap = snap.total_value * MAX_DAILY_DEPLOYED_PCT / 100.0;
                    let remaining = (daily_cap - committed).max(0.0);
                    let qty = match size_entry(
                        play,
                        limit_price,
                        snap.total_value,
                        snap.buying_power,
                        remaining,
                    ) {
                        Some(q) => q,
                        None => {
                            if remaining <= 0.0 {
                                skipped["daily_cap"] =
                                    json!(skipped["daily_cap"].as_u64().unwrap_or(0) + 1);
                            } else {
                                skipped["too_small"] =
                                    json!(skipped["too_small"].as_u64().unwrap_or(0) + 1);
                            }
                            continue;
                        }
                    };
                    let notional = qty * limit_price;
                    let ref_id = new_ref_id(&sym, "buy");
                    let slot = slot_from_play(play);
                    let expires_at = slot
                        .map(|s| window_end_unix(now, &session, s))
                        .unwrap_or(now + 900.0);
                    let proposal_id = format!("prop-{}-{}-{}", (now * 1000.0) as u64, sym, created);
                    let mut order_fields = plan_order_fields(&meta);
                    order_fields["quantity"] = json!(fmt_qty(qty));
                    order_fields["limit_price"] = json!(fmt_price(limit_price));
                    let proposal_template = json!({
                        "id": proposal_id,
                        "key": key,
                        "created_at": now_iso(),
                        "created_unix": now,
                        "expires_at": expires_at,
                        "session_date": session,
                        "status": "pending",
                        "intent": "entry",
                        "ref_id": ref_id,
                        "order": order_fields,
                    });
                    let claim = mutate_state(cfg, |state| -> Result<EntryClaim, String> {
                        if !state["active"].as_bool().unwrap_or(false)
                            || state_epoch(state) != start_epoch
                        {
                            return Ok(EntryClaim::Skip("switch changed".into()));
                        }
                        let handled = state["handled"]
                            .as_array()
                            .map(|a| a.iter().any(|x| x.as_str() == Some(key.as_str())))
                            .unwrap_or(false);
                        if handled {
                            return Ok(EntryClaim::Skip("already handled".into()));
                        }
                        let dup = state["proposals"]
                            .as_array()
                            .map(|a| {
                                a.iter().any(|p| {
                                    p["intent"].as_str() != Some("exit")
                                        && p["order"]["symbol"].as_str() == Some(sym.as_str())
                                        && matches!(
                                            p["status"].as_str(),
                                            Some("pending")
                                                | Some("submitting")
                                                | Some("submitted")
                                        )
                                        && p["session_date"].as_str() == Some(session.as_str())
                                })
                            })
                            .unwrap_or(false);
                        if dup {
                            return Ok(EntryClaim::Skip("already proposed".into()));
                        }
                        if state["daily_budget"]["date"].as_str() != Some(date.as_str()) {
                            state["daily_budget"] = json!({"date": date, "committed": 0.0});
                        }
                        let committed = state["daily_budget"]["committed"].as_f64().unwrap_or(0.0);
                        if committed + notional > daily_cap + 1e-6 {
                            return Ok(EntryClaim::Skip(format!(
                                "daily new-buy cap (${:.2} of {:.0}% of account) reached",
                                daily_cap, MAX_DAILY_DEPLOYED_PCT
                            )));
                        }
                        state["daily_budget"]["committed"] = json!(committed + notional);
                        if let Some(arr) = state["handled"].as_array_mut() {
                            arr.push(json!(key));
                            if arr.len() > 800 {
                                let drop = arr.len() - 800;
                                arr.drain(0..drop);
                            }
                        }
                        if require {
                            add_proposal(state, proposal_template.clone());
                            Ok(EntryClaim::Proposal)
                        } else {
                            Ok(EntryClaim::Auto)
                        }
                    })??;
                    match claim {
                        EntryClaim::Skip(reason) => {
                            if reason.contains("daily") {
                                skipped["daily_cap"] =
                                    json!(skipped["daily_cap"].as_u64().unwrap_or(0) + 1);
                            } else if reason.contains("switch") {
                                aborted = true;
                            } else {
                                skipped["handled_or_pending"] =
                                    json!(skipped["handled_or_pending"].as_u64().unwrap_or(0) + 1);
                            }
                        }
                        EntryClaim::Proposal => {
                            created += 1;
                            let _ = append_log(
                                cfg,
                                json!({"action": "manager_proposal", "ok": true, "proposal_id": proposal_template["id"], "order": proposal_template["order"], "ref_id": ref_id}),
                            );
                        }
                        EntryClaim::Auto => {
                            created += 1;
                            let mut place_input = json!({
                                "symbol": sym,
                                "side": "buy",
                                "type": "limit",
                                "quantity": fmt_qty(qty),
                                "limit_price": fmt_price(limit_price),
                                "time_in_force": "gfd",
                                "ref_id": ref_id,
                            });
                            let _ = &mut place_input;
                            match place_internal(cfg, http, &place_input, "APPROVE", true) {
                                Ok(res) => {
                                    submitted += 1;
                                    let order_id =
                                        res["order_id"].as_str().unwrap_or("").to_string();
                                    let plan = make_plan(
                                        &meta,
                                        qty,
                                        limit_price,
                                        &ref_id,
                                        &order_id,
                                        "open",
                                        now,
                                    );
                                    let outcome = mutate_state(cfg, |state| {
                                        let mut prop = proposal_template.clone();
                                        prop["status"] = json!("submitted");
                                        prop["auto"] = json!(true);
                                        prop["decided_at"] = json!(now_iso());
                                        prop["order_id"] = json!(order_id);
                                        prop["result_text"] = json!(truncate_chars(
                                            res["result_text"].as_str().unwrap_or(""),
                                            500
                                        ));
                                        prop["note"] = res["note"].clone();
                                        add_proposal(state, prop);
                                        if let Some(arr) = state["managed_positions"].as_array_mut()
                                        {
                                            arr.push(plan);
                                            if arr.len() > 100 {
                                                let drop = arr.len() - 100;
                                                arr.drain(0..drop);
                                            }
                                        }
                                    });
                                    if let Err(e) = outcome {
                                        errors += 1;
                                        notes.push(format!("{sym}: submitted but could not save manager state: {e}"));
                                    }
                                }
                                Err(e) => {
                                    errors += 1;
                                    notes.push(format!("{sym}: {e}"));
                                    let unknown = e.contains("UNKNOWN");
                                    let order_id = "";
                                    let plan_opt = if unknown {
                                        Some(make_plan(
                                            &meta,
                                            qty,
                                            limit_price,
                                            &ref_id,
                                            order_id,
                                            "entry_unknown",
                                            now,
                                        ))
                                    } else {
                                        None
                                    };
                                    let _ = mutate_state(cfg, |state| {
                                        let mut prop = proposal_template.clone();
                                        prop["status"] = json!(if unknown {
                                            "unknown_outcome"
                                        } else {
                                            "error"
                                        });
                                        prop["auto"] = json!(true);
                                        prop["decided_at"] = json!(now_iso());
                                        prop["error"] = json!(truncate_chars(&e, 500));
                                        prop["ref_id"] = json!(ref_id);
                                        add_proposal(state, prop);
                                        if let Some(plan) = plan_opt {
                                            if let Some(arr) =
                                                state["managed_positions"].as_array_mut()
                                            {
                                                arr.push(plan);
                                            }
                                        }
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    if !active_with_epoch(cfg, start_epoch) {
        aborted = true;
    }
    let pending_total = {
        let st = read_state(cfg);
        st["proposals"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter(|p| p["status"] == "pending" && !proposal_expired(p, now))
                    .count()
            })
            .unwrap_or(0)
    };
    let summary = json!({
        "session_date": session,
        "candidates": candidates.len(),
        "created": created,
        "submitted": submitted,
        "errors": errors,
        "pending": pending_total,
        "require_approval": require,
        "aborted": aborted,
        "exits": exit_summary,
        "skipped": skipped,
        "risk_limits": {
            "max_single_position_pct": MAX_SINGLE_POSITION_PCT,
            "max_daily_deployed_pct": MAX_DAILY_DEPLOYED_PCT,
            "max_risk_per_trade_pct": MAX_RISK_PER_TRADE_PCT,
            "max_open_positions": MAX_OPEN_POSITIONS
        },
        "notes": notes,
        "note": if aborted {
            "Manager switch/approval changed during the check — remaining actions were stopped; nothing stale was written."
        } else if created == 0 {
            "No new GO plays to act on."
        } else if require {
            "Queued for your approval — nothing was sent to Robinhood."
        } else {
            "Submitted according to your switches (Require my approval is OFF)."
        }
    });
    let _ = mutate_state(cfg, |state| {
        // Merge summary into the latest state; never touch active/require/epoch.
        state["last_tick_at"] = json!(now_iso());
        state["last_tick_summary"] = summary.clone();
    });
    Ok(json!({
        "ok": true,
        "active": is_active(cfg),
        "require_approval": require,
        "note": summary["note"],
        "summary": summary,
        "pending_proposals_count": pending_total
    }))
}

fn update_proposal(
    cfg: &Config,
    id: &str,
    update: impl FnOnce(&mut Value),
) -> Result<Value, String> {
    mutate_state(cfg, |state| {
        let Some(arr) = state["proposals"].as_array_mut() else {
            return Err("no proposals found".to_string());
        };
        let Some(p) = arr.iter_mut().find(|p| p["id"].as_str() == Some(id)) else {
            return Err(format!("unknown proposal `{id}`"));
        };
        update(p);
        Ok(p.clone())
    })?
}

/// Approve a pending manager proposal: submits it to Robinhood (still subject
/// to Robinhood's own human approval setting if Require my approval is ON).
/// The proposal is atomically moved to `submitting` first so a double click or
/// retry cannot send a second order, and stale/expired proposals are refused.
pub fn approve_proposal(
    cfg: &Config,
    http: &HttpClient,
    id: &str,
    confirm: &str,
) -> Result<Value, String> {
    if confirm.trim() != "APPROVE" {
        return Err("Explicit approval required: confirm must be APPROVE".into());
    }
    let now = clock_now();
    let claimed = mutate_state(cfg, |state| -> Result<Value, String> {
        if !state["active"].as_bool().unwrap_or(false) {
            return Err("AI Stock Manager is OFF. Turn it ON first.".into());
        }
        let Some(arr) = state["proposals"].as_array_mut() else {
            return Err("no proposals found".into());
        };
        let Some(p) = arr.iter_mut().find(|p| p["id"].as_str() == Some(id)) else {
            return Err(format!("unknown proposal `{id}`"));
        };
        if p["status"].as_str() != Some("pending") {
            return Err(format!(
                "proposal `{id}` is not pending (status: {})",
                p["status"].as_str().unwrap_or("unknown")
            ));
        }
        if proposal_expired(p, now) {
            p["status"] = json!("expired");
            p["decided_at"] = json!(now_iso());
            return Err(format!(
                "proposal `{id}` expired — the entry window closed or the proposal is stale. Run a fresh manager check instead."
            ));
        }
        if p["ref_id"]
            .as_str()
            .map(|s| s.trim().is_empty())
            .unwrap_or(true)
        {
            let sym = p["order"]["symbol"].as_str().unwrap_or("SYM");
            p["ref_id"] = json!(new_ref_id(sym, "buy"));
        }
        p["status"] = json!("submitting");
        p["submitting_at"] = json!(now_iso());
        Ok(p.clone())
    })??;
    let o = &claimed["order"];
    let intent = claimed["intent"].as_str().unwrap_or("entry");
    let ref_id = claimed["ref_id"].as_str().unwrap_or("").to_string();
    let mut input = json!({
        "symbol": o["symbol"],
        "side": o["side"],
        "type": o["type"],
        "quantity": o["quantity"],
        "time_in_force": o["time_in_force"],
        "ref_id": ref_id,
    });
    if o.get("limit_price").is_some_and(|x| !x.is_null()) {
        input["limit_price"] = o["limit_price"].clone();
    }
    match place_internal(cfg, http, &input, confirm, true) {
        Ok(res) => {
            let updated = update_proposal(cfg, id, |p| {
                p["status"] = json!("submitted");
                p["decided_at"] = json!(now_iso());
                p["ref_id"] = res["ref_id"].clone();
                p["order_id"] = res["order_id"].clone();
                p["result_text"] = res["result_text"].clone();
                p["note"] = res["note"].clone();
            })?;
            if intent == "exit" {
                let plan_id = o["plan_id"].as_str().unwrap_or("").to_string();
                let kind = o["exit_kind"].as_str().unwrap_or("").to_string();
                let qty = o["quantity"]
                    .as_str()
                    .and_then(|s| s.parse::<f64>().ok())
                    .unwrap_or(0.0);
                if !plan_id.is_empty() {
                    let _ = update_plan_after_exit(cfg, &plan_id, &kind, qty);
                }
            } else {
                let meta = json!({
                    "symbol": o["symbol"],
                    "strategy_id": o["strategy_id"],
                    "play_id": o["play_id"],
                    "session_date": claimed["session_date"],
                    "stop": o["stop"],
                    "target_1": o["target_1"],
                    "target_2": o["target_2"],
                    "exit_by": o["exit_by"],
                });
                let qty = o["quantity"]
                    .as_str()
                    .and_then(|s| s.parse::<f64>().ok())
                    .unwrap_or(0.0);
                let limit = o["limit_price"]
                    .as_str()
                    .and_then(|s| s.parse::<f64>().ok())
                    .unwrap_or(0.0);
                let plan = make_plan(
                    &meta,
                    qty,
                    limit,
                    &ref_id,
                    res["order_id"].as_str().unwrap_or(""),
                    "open",
                    now,
                );
                let _ = mutate_state(cfg, |state| {
                    if let Some(arr) = state["managed_positions"].as_array_mut() {
                        arr.push(plan);
                        if arr.len() > 100 {
                            let drop = arr.len() - 100;
                            arr.drain(0..drop);
                        }
                    }
                });
            }
            Ok(json!({"ok": true, "proposal": updated, "result": res}))
        }
        Err(e) => {
            let unknown = e.contains("UNKNOWN");
            let updated = update_proposal(cfg, id, |p| {
                p["status"] = json!(if unknown { "unknown_outcome" } else { "error" });
                p["decided_at"] = json!(now_iso());
                p["error"] = json!(truncate_chars(&e, 500));
            })?;
            if intent == "exit" && unknown {
                let plan_id = o["plan_id"].as_str().unwrap_or("").to_string();
                let sig = o["exit_sig"].as_str().unwrap_or("").to_string();
                if !plan_id.is_empty() && !sig.is_empty() {
                    let _ = mutate_state(cfg, |state| {
                        if let Some(arr) = state["managed_positions"].as_array_mut() {
                            if let Some(p) = arr
                                .iter_mut()
                                .find(|p| p["id"].as_str() == Some(plan_id.as_str()))
                            {
                                p["skip_exit_sig"] = json!(sig);
                                p["last_exit_error"] = json!(truncate_chars(&e, 300));
                            }
                        }
                    });
                }
            } else if intent != "exit" && unknown {
                let meta = json!({
                    "symbol": o["symbol"],
                    "strategy_id": o["strategy_id"],
                    "play_id": o["play_id"],
                    "session_date": claimed["session_date"],
                    "stop": o["stop"],
                    "target_1": o["target_1"],
                    "target_2": o["target_2"],
                    "exit_by": o["exit_by"],
                });
                let qty = o["quantity"]
                    .as_str()
                    .and_then(|s| s.parse::<f64>().ok())
                    .unwrap_or(0.0);
                let limit = o["limit_price"]
                    .as_str()
                    .and_then(|s| s.parse::<f64>().ok())
                    .unwrap_or(0.0);
                let plan = make_plan(&meta, qty, limit, &ref_id, "", "entry_unknown", now);
                let _ = mutate_state(cfg, |state| {
                    if let Some(arr) = state["managed_positions"].as_array_mut() {
                        arr.push(plan);
                    }
                });
            }
            let _ = updated;
            Err(e)
        }
    }
}

/// Decline a pending manager proposal. Nothing is sent to Robinhood.
pub fn decline_proposal(cfg: &Config, id: &str, confirm: &str) -> Result<Value, String> {
    if confirm.trim() != "DECLINE" {
        return Err("confirm must be DECLINE to decline a proposal".into());
    }
    let updated = update_proposal(cfg, id, |p| {
        if p["status"].as_str() == Some("pending") {
            p["status"] = json!("rejected");
            p["decided_at"] = json!(now_iso());
        }
    })?;
    if updated["intent"].as_str() == Some("exit") {
        if let Some(plan_id) = updated["order"]["plan_id"].as_str() {
            let sig = updated["order"]["exit_sig"]
                .as_str()
                .unwrap_or("")
                .to_string();
            if !sig.is_empty() {
                let _ = mutate_state(cfg, |state| {
                    if let Some(arr) = state["managed_positions"].as_array_mut() {
                        if let Some(p) = arr.iter_mut().find(|p| p["id"].as_str() == Some(plan_id))
                        {
                            p["skip_exit_sig"] = json!(sig);
                            p["last_declined_exit_at"] = json!(now_iso());
                        }
                    }
                });
            }
        }
    }
    let _ = append_log(
        cfg,
        json!({"action": "manager_decline", "ok": true, "proposal_id": id, "intent": updated["intent"]}),
    );
    Ok(json!({"ok": true, "proposal": updated}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn build_order_validates_ticket_fields() {
        let o =
            build_order(&json!({"symbol":"aapl","side":"BUY","type":"market","quantity":"1.5"}))
                .unwrap();
        assert_eq!(o["symbol"], "AAPL");
        assert_eq!(o["side"], "buy");
        assert_eq!(o["quantity"], "1.5");
        assert_eq!(o["time_in_force"], "gfd");
        assert!(o.get("limit_price").is_none());
        let o = build_order(
            &json!({"symbol":"F","side":"sell","type":"limit","quantity":10,"limit_price":"25.50"}),
        )
        .unwrap();
        assert_eq!(o["type"], "limit");
        assert_eq!(o["quantity"], "10");
        assert_eq!(o["limit_price"], "25.5");
        assert!(
            build_order(&json!({"symbol":"F","side":"hold","type":"market","quantity":1})).is_err()
        );
        assert!(
            build_order(&json!({"symbol":"F","side":"buy","type":"limit","quantity":1})).is_err()
        );
        assert!(build_order(
            &json!({"symbol":"F","side":"buy","type":"limit","quantity":1.5,"limit_price":10})
        )
        .is_err());
        assert!(build_order(
            &json!({"symbol":"F","side":"buy","type":"market","quantity":1.5,"time_in_force":"gtc"})
        )
        .is_err());
        assert!(
            build_order(&json!({"symbol":"F","side":"buy","type":"market","quantity":"0"}))
                .is_err()
        );
        assert!(build_order(&json!({"symbol":"F","side":"buy","type":"market","quantity":1,"market_hours":"extended_hours"})).is_err());
    }

    #[test]
    fn switch_defaults_off_and_persists_owner_only_with_log() {
        let dir = tempdir().unwrap();
        let cfg = Config {
            home: dir.path().to_path_buf(),
            ..Config::from_env()
        };
        assert!(!is_active(&cfg));
        let st0 = read_state(&cfg);
        assert_eq!(state_epoch(&st0), 0);
        set_active(&cfg, true).unwrap();
        assert!(is_active(&cfg));
        assert_eq!(state_epoch(&read_state(&cfg)), 1);
        set_active(&cfg, false).unwrap();
        assert!(!is_active(&cfg));
        assert_eq!(state_epoch(&read_state(&cfg)), 2);
        let st: Value =
            serde_json::from_str(&fs::read_to_string(state_path(&cfg)).unwrap()).unwrap();
        assert_eq!(st["active"], false);
        assert_eq!(st["require_approval"], true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(state_path(&cfg)).unwrap().permissions().mode() & 0o777,
                0o600
            );
            assert_eq!(
                fs::metadata(log_path(&cfg)).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        assert_eq!(recent_log(&cfg, 10).len(), 2);
    }

    fn seed_play(dir: &std::path::Path, strategy: &str, id: &str, sym: &str, grade: &str) {
        let session = "2026-12-29";
        let sdir = dir.join("strategies").join(strategy);
        std::fs::create_dir_all(&sdir).unwrap();
        let slate = json!({
            "session_date": session,
            "plays": [{
                "id": id,
                "symbol": sym,
                "direction": "LONG",
                "style": "DIP_BUY",
                "slot": "MORNING",
                "grade": grade,
                "thesis": "test",
                "entry": {"type": "BUY_LIMIT", "reference": 2.0, "low": 1.8, "high": 2.2, "trigger": null},
                "stop": 1.5,
                "target_1": 2.5,
                "target_2": 3.0,
                "exit_by": "2027-01-05",
                "mind": {"verdict": "GO", "headline": "GO"},
                "account_fit": {"suggested_shares": 10.0},
                "sizing_example": {"shares": 10.0}
            }]
        });
        std::fs::write(
            sdir.join(format!("{session}.json")),
            serde_json::to_string_pretty(&slate).unwrap(),
        )
        .unwrap();
    }

    #[test]
    fn manager_candidates_filters_grades_and_dedupes_symbols_across_rank_changes() {
        let dir = tempdir().unwrap();
        let cfg = Config {
            home: dir.path().to_path_buf(),
            ..Config::from_env()
        };
        // Same symbol in two strategies, different play ids: only one candidate.
        seed_play(dir.path(), "daily_mover", "2026-12-29-01", "F", "B");
        seed_play(dir.path(), "smalls", "2026-12-29-99", "F", "A");
        // C-grade GO play must be ignored.
        seed_play(dir.path(), "mind_move", "2026-12-29-02", "C", "C");
        // New symbol that reuses an old rank-like play id must not be skipped.
        seed_play(dir.path(), "ride_sell", "2026-12-29-01", "SOFI", "A");
        let got = manager_candidates(&cfg, "2026-12-29");
        assert_eq!(got.len(), 2, "{got:#?}");
        let syms: Vec<String> = got
            .iter()
            .map(|(_, _, i)| i["_meta"]["symbol"].as_str().unwrap().to_string())
            .collect();
        assert!(syms.contains(&"F".to_string()) && syms.contains(&"SOFI".to_string()));
        assert!(!syms.contains(&"C".to_string()));
        for (_, _, input) in &got {
            let key = input["_meta"]["key"].as_str().unwrap();
            assert!(key.starts_with("2026-12-29|"), "{key}");
            assert!(!key.contains("2026-12-29-"), "{key}");
        }
    }

    #[test]
    fn entry_window_and_holidays_are_enforced() {
        // 2026-12-29 10:00 EST = 15:00Z, Tuesday: morning window open.
        let open = crate::util::parse_iso_unix("2026-12-29T15:00:00Z").unwrap();
        let play = json!({"slot": "MORNING"});
        assert!(entry_window_open(&play, "2026-12-29", open));
        assert!(!entry_window_open(&play, "2026-12-30", open));
        let midday = crate::util::parse_iso_unix("2026-12-29T17:30:00Z").unwrap(); // 12:30 EST
        assert!(!entry_window_open(&play, "2026-12-29", midday));
        // New Year's Day 2027 (Friday) is a holiday: no window even at 10:00.
        let holiday = crate::util::parse_iso_unix("2027-01-01T15:00:00Z").unwrap();
        assert!(!entry_window_open(&play, "2027-01-01", holiday));
        assert!(!market_open_now(holiday));
        // Weekend.
        let sat = crate::util::parse_iso_unix("2026-12-26T15:00:00Z").unwrap();
        assert!(!market_open_now(sat));
    }

    #[test]
    fn breakout_waits_for_trigger_and_never_rests_below_it() {
        let meta = json!({
            "entry_type": "STOP_BREAKOUT",
            "entry_low": 100.0, "entry_high": 101.0, "trigger": 100.0,
            "reference": 100.0, "stop": 95.0
        });
        // Below trigger: no order yet.
        assert!(entry_limit_for(&meta, Some(99.5)).is_err());
        // Missing quote: does not guess.
        assert!(entry_limit_for(&meta, None).is_err());
        // At/above trigger within zone: limit at zone high (marketable only now).
        assert_eq!(entry_limit_for(&meta, Some(100.2)).unwrap(), 101.0);
        // Chasing above zone: refused.
        assert!(entry_limit_for(&meta, Some(101.5)).is_err());
        // Normal buy-limit below stop is invalidated.
        let limit = json!({
            "entry_type": "BUY_LIMIT", "entry_low": 99.0, "entry_high": 100.0,
            "reference": 99.5, "stop": 95.0
        });
        assert!(entry_limit_for(&limit, Some(94.0)).is_err());
        assert!(entry_limit_for(&limit, Some(99.0)).is_ok());
    }

    #[test]
    fn sizing_enforces_account_risk_position_and_daily_caps() {
        let play = json!({
            "stop": 1.5,
            "account_fit": {"suggested_shares": 100.0},
            "sizing_example": {"shares": 100.0}
        });
        // $150 account, 10% position cap = $15; at $2 that is 7 shares;
        // 1% risk = $1.50 / $0.50 = 3 shares -> binding cap is 3.
        let q = size_entry(&play, 2.0, 150.0, 50.0, 1000.0).unwrap();
        assert_eq!(q, 3.0);
        // Daily remaining budget caps it too.
        let q2 = size_entry(&play, 2.0, 150.0, 50.0, 2.0).unwrap();
        assert_eq!(q2, 1.0);
        // Buying power caps it.
        assert!(size_entry(&play, 2.0, 100_000.0, 1.0, 10_000.0).is_none());
        // No account value: refuse.
        assert!(size_entry(&play, 2.0, 0.0, 50.0, 10_000.0).is_none());
    }

    #[test]
    fn exit_decision_covers_stop_target_half_breakeven_and_time_exit() {
        let open = crate::util::parse_iso_unix("2026-12-29T15:00:00Z").unwrap(); // 10:00 EST
        let plan = json!({
            "id": "p1", "symbol": "F", "qty_ordered": 10.0, "qty_remaining": 10.0,
            "entry_price": 25.0, "stop": 23.0, "target_1": 28.0, "target_2": 31.0,
            "exit_by": "2027-01-05", "t1_done": false
        });
        // Outside market hours: no action.
        let closed = crate::util::parse_iso_unix("2026-12-29T22:00:00Z").unwrap(); // 17:00 EST
        assert!(exit_decision(&plan, 10.0, Some(22.0), closed).is_none());
        // No held shares: never sells.
        assert!(exit_decision(&plan, 0.0, Some(22.0), open).is_none());
        // Stop loss -> market sell all available.
        let a = exit_decision(&plan, 10.0, Some(22.5), open).unwrap();
        assert_eq!(a.kind, "stop");
        assert_eq!(a.qty, 10.0);
        assert_eq!(a.order_type, "market");
        // Target 1 -> sell half at limit target_1.
        let a = exit_decision(&plan, 10.0, Some(28.5), open).unwrap();
        assert_eq!(a.kind, "target_1");
        assert_eq!(a.qty, 5.0);
        assert_eq!(a.order_type, "limit");
        assert_eq!(a.limit_price, Some(28.0));
        // After T1: stop moves to breakeven, target 2 sells the rest.
        let mut p2 = plan.clone();
        p2["t1_done"] = json!(true);
        p2["qty_remaining"] = json!(5.0);
        let a = exit_decision(&p2, 5.0, Some(24.5), open).unwrap();
        assert_eq!(a.kind, "stop");
        let a = exit_decision(&p2, 5.0, Some(31.5), open).unwrap();
        assert_eq!(a.kind, "target_2");
        assert_eq!(a.qty, 5.0);
        // Exit-by date/time triggers a market exit.
        let late = crate::util::parse_iso_unix("2027-01-05T20:50:00Z").unwrap(); // 15:50 EST
        let a = exit_decision(&plan, 10.0, Some(25.5), late).unwrap();
        assert_eq!(a.kind, "time");
        assert_eq!(a.order_type, "market");
    }

    #[test]
    fn stale_proposals_expire_and_ref_ids_are_reused_or_generated() {
        let now = crate::util::parse_iso_unix("2026-12-29T15:00:00Z").unwrap();
        let fresh = json!({
            "status": "pending", "created_unix": now - 60.0, "expires_at": now + 600.0,
            "session_date": "2026-12-29"
        });
        assert!(!proposal_expired(&fresh, now));
        let old = json!({
            "status": "pending", "created_unix": now - 4.0 * 7.0 * 86_400.0,
            "expires_at": now - 1.0, "session_date": "2026-12-01"
        });
        assert!(proposal_expired(&old, now));
        let valid = json!({"ref_id": "investor-mcp-123-F-buy-99"});
        assert_eq!(
            clean_ref_id(&valid).as_deref(),
            Some("investor-mcp-123-F-buy-99")
        );
        assert!(clean_ref_id(&json!({"ref_id": "bad id"})).is_none());
    }

    #[test]
    fn place_requires_explicit_approval_before_any_network_call() {
        let dir = tempdir().unwrap();
        let cfg = Config {
            home: dir.path().to_path_buf(),
            ..Config::from_env()
        };
        let http = HttpClient::new(5);
        let input = json!({"symbol":"AAPL","side":"buy","type":"market","quantity":1});
        // Switch OFF / missing confirm are refused locally with no tokens/site.
        let err = place(&cfg, &http, &input, "APPROVE").unwrap_err();
        assert!(err.contains("AI Stock Manager is OFF"), "{err}");
        set_active(&cfg, true).unwrap();
        let err = place(&cfg, &http, &input, "yes").unwrap_err();
        assert!(err.contains("confirm must be APPROVE"), "{err}");
        let err = place(&cfg, &http, &input, "").unwrap_err();
        assert!(err.contains("confirm must be APPROVE"), "{err}");
        let err = cancel(&cfg, &http, &json!({"order_id":"x"}), "").unwrap_err();
        assert!(err.contains("confirm must be APPROVE"), "{err}");
        // Cancel no longer requires the manager switch to be ON.
        let err = cancel(&cfg, &http, &json!({"order_id":"x"}), "APPROVE").unwrap_err();
        assert!(!err.contains("AI Stock Manager is OFF"), "{err}");
    }
}
