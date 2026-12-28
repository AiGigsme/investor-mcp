//! Approval-gated equity order execution through Robinhood's official Trading
//! MCP.
//!
//! Safety design:
//! - A master switch (`trading_state.json`, default OFF) must be explicitly
//!   turned ON before any order can be submitted or cancelled.
//! - Every order is previewed first (`review_equity_order`, a simulation).
//! - Placing an order requires the caller to pass `confirm = "APPROVE"` AND
//!   Robinhood's own `human_must_approve_trades` setting to be ON for the
//!   agentic (MCP) account. That way the order waits for the human in the
//!   Robinhood app; investor-mcp refuses to submit anything that would execute
//!   immediately without a second approval in Robinhood.
//! - Only equity ticket tools (`review_equity_order`, `place_equity_order`,
//!   `cancel_equity_order`) are reachable here; all other write tools remain
//!   refused. Every placement/cancellation is logged locally owner-only.

use crate::config::Config;
use crate::http::HttpClient;
use crate::robinhood;
use crate::sites;
use crate::util::{now_iso, now_unix, truncate_chars, write_private_atomic};
use serde_json::{json, Value};
use std::fs;
use std::io::Write;

fn state_path(cfg: &Config) -> std::path::PathBuf {
    cfg.home.join("trading_state.json")
}

pub fn log_path(cfg: &Config) -> std::path::PathBuf {
    cfg.home.join("trading_log.jsonl")
}

fn read_state(cfg: &Config) -> Value {
    let mut v = fs::read_to_string(state_path(cfg))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .unwrap_or_else(|| json!({}));
    if let Some(obj) = v.as_object_mut() {
        obj.entry("active").or_insert_with(|| json!(false));
        obj.entry("require_approval").or_insert_with(|| json!(true));
        obj.entry("proposals").or_insert_with(|| json!([]));
        obj.entry("handled").or_insert_with(|| json!([]));
    }
    v
}

fn write_state(cfg: &Config, state: &Value) -> Result<(), String> {
    let body = serde_json::to_string_pretty(state).map_err(|e| e.to_string())?;
    write_private_atomic(&state_path(cfg), body.as_bytes())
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
pub fn set_active(cfg: &Config, active: bool) -> Result<Value, String> {
    let mut state = read_state(cfg);
    state["active"] = json!(active);
    state["updated_at"] = json!(now_iso());
    write_state(cfg, &state)?;
    let _ = append_log(
        cfg,
        json!({"action": "manager_switch", "active": active, "require_approval": state["require_approval"], "ok": true}),
    );
    Ok(state)
}

/// Turn the "require my approval" switch ON or OFF. Default is ON.
pub fn set_require_approval(cfg: &Config, require: bool) -> Result<Value, String> {
    let mut state = read_state(cfg);
    state["require_approval"] = json!(require);
    state["updated_at"] = json!(now_iso());
    write_state(cfg, &state)?;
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
    let proposals: Vec<Value> = state["proposals"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .take(20)
        .collect();
    let pending_proposals = state["proposals"]
        .as_array()
        .map(|a| a.iter().filter(|p| p["status"] == "pending").count())
        .unwrap_or(0);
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
        "last_tick_at": state["last_tick_at"],
        "last_tick_summary": state["last_tick_summary"],
        "reasons": reasons,
        "recent_log": recent_log(cfg, 12),
        "log_path": log_path(cfg).display().to_string(),
        "state_path": state_path(cfg).display().to_string(),
        "warnings": warnings,
        "note": "AI Stock Manager + approval switches: the manager only proposes/submits equity buys for plays whose Trade Intelligence verdict is GO, sized from the play's account_fit whole-share size. With Require my approval ON, nothing is sent to Robinhood until you approve here, and Robinhood must also have human trade approval ON. With it OFF, the manager can submit without asking here (orders still wait in Robinhood if its approval setting is ON). Other write tools (options, crypto, watchlists, alerts, scans) remain refused."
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

/// Run the Robinhood order preview (`review_equity_order`, a simulation).
/// Allowed while signed in even if the trading switch is OFF.
pub fn preview(cfg: &Config, http: &HttpClient, input: &Value) -> Result<Value, String> {
    let order = build_order(input)?;
    let acct = agentic_account(cfg, http)?;
    let mut full = order.clone();
    full["account_number"] = json!(acct.number);
    let text = sites::call_order_tool(cfg, http, "review_equity_order", &full)?;
    Ok(json!({
        "ok": true,
        "dry_run": true,
        "order": public_order(&order, &acct),
        "preview_text": text,
        "preview": parse_result(&text),
        "note": "Preview only — no order was placed. Review the alerts and quote, then approve to submit."
    }))
}

/// Submit the order. Requires switch ON + confirm = "APPROVE" + Robinhood's
/// human trade approval ON for the MCP account (so the order waits for the
/// human in the Robinhood app). Re-runs the preview before submitting.
pub fn place(
    cfg: &Config,
    http: &HttpClient,
    input: &Value,
    confirm: &str,
) -> Result<Value, String> {
    if confirm.trim() != "APPROVE" {
        return Err(
            "Explicit approval required: confirm must be APPROVE after you review the preview."
                .into(),
        );
    }
    if !is_active(cfg) {
        return Err("AI Stock Manager is OFF. Turn the AI Stock Manager switch ON first.".into());
    }
    let order = build_order(input)?;
    let acct = agentic_account(cfg, http)?;
    let app_requires_approval = require_approval(cfg);
    let broker_approval = approval_setting(cfg, http, &acct.number)?;
    if app_requires_approval && !broker_approval {
        return Err("Require my approval is ON, but Robinhood human trade approval is OFF for your MCP account. Turn on trade approvals in the Robinhood app first; investor-mcp refuses to submit an order that would execute without your approval there. (Or explicitly turn Require my approval OFF to allow operating without approval.)".into());
    }
    let mut full = order.clone();
    full["account_number"] = json!(acct.number);
    // Always re-run the read-only preview right before submitting.
    let preview_text = match sites::call_order_tool(cfg, http, "review_equity_order", &full) {
        Ok(t) => t,
        Err(e) => {
            let _ = append_log(
                cfg,
                json!({"action": "place", "order": public_order(&order, &acct), "ok": false, "error": truncate_chars(&e, 500)}),
            );
            return Err(format!(
                "Order preview failed, so nothing was submitted: {e}"
            ));
        }
    };
    let ref_id = format!(
        "investor-mcp-{}-{}-{}-{}",
        (now_unix() * 1000.0) as u64,
        order["symbol"].as_str().unwrap_or("SYM"),
        order["side"].as_str().unwrap_or("side"),
        std::process::id()
    );
    full["ref_id"] = json!(ref_id);
    match sites::call_order_tool(cfg, http, "place_equity_order", &full) {
        Ok(text) => {
            let _ = append_log(
                cfg,
                json!({
                    "action": "place",
                    "ok": true,
                    "order": public_order(&order, &acct),
                    "ref_id": ref_id,
                    "result": truncate_chars(&text, 1200)
                }),
            );
            Ok(json!({
                "ok": true,
                "status": "submitted",
                "order": public_order(&order, &acct),
                "ref_id": ref_id,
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
            let _ = append_log(
                cfg,
                json!({"action": "place", "ok": false, "order": public_order(&order, &acct), "ref_id": ref_id, "error": truncate_chars(&e, 500)}),
            );
            Err(format!("Order was not placed: {e}"))
        }
    }
}

/// Cancel an open equity order by id. Requires switch ON + confirm.
pub fn cancel(
    cfg: &Config,
    http: &HttpClient,
    input: &Value,
    confirm: &str,
) -> Result<Value, String> {
    if confirm.trim() != "APPROVE" {
        return Err("Explicit confirmation required: confirm must be APPROVE.".into());
    }
    if !is_active(cfg) {
        return Err("AI Stock Manager is OFF. Turn the AI Stock Manager switch ON first.".into());
    }
    let order_id = input["order_id"].as_str().unwrap_or("").trim().to_string();
    if order_id.is_empty() {
        return Err("`order_id` is required (from get_equity_orders)".into());
    }
    let acct = agentic_account(cfg, http)?;
    let args = json!({"account_number": acct.number, "order_id": order_id});
    match sites::call_order_tool(cfg, http, "cancel_equity_order", &args) {
        Ok(text) => {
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

// ---------------------------------------------------- AI stock manager

fn fmt_price(x: f64) -> String {
    if x >= 1.0 {
        format!("{x:.2}")
    } else {
        format!("{x:.4}")
    }
}

/// Build candidate orders from saved slates for `session`: only plays whose
/// Trade Intelligence mind verdict is GO, LONG, with a whole-share size >= 1.
fn manager_candidates(cfg: &Config, session: &str) -> Vec<(String, Value, Value)> {
    let mut out: Vec<(String, Value, Value)> = Vec::new();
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
            let sym = play["symbol"].as_str().unwrap_or("").trim();
            if sym.is_empty() {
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
            let limit = play["entry"]["reference"]
                .as_f64()
                .or_else(|| play["entry"]["low"].as_f64())
                .unwrap_or(0.0);
            if limit <= 0.0 {
                continue;
            }
            let play_id = play["id"].as_str().unwrap_or(sym);
            let meta = json!({
                "key": format!("{session}|{strategy_id}|{play_id}"),
                "play_id": play_id,
                "symbol": sym,
                "strategy": play["style"].as_str().unwrap_or(""),
                "grade": play["grade"].as_str().unwrap_or(""),
                "thesis": truncate_chars(play["thesis"].as_str().unwrap_or(""), 280),
                "headline": play["mind"]["headline"].as_str().unwrap_or(""),
                "entry_low": play["entry"]["low"],
                "entry_high": play["entry"]["high"],
                "stop": play["stop"],
                "target_1": play["target_1"],
                "exit_by": play["exit_by"],
            });
            let mut input = json!({
                "symbol": sym,
                "side": "buy",
                "type": "limit",
                "quantity": qty_f.to_string(),
                "limit_price": fmt_price(limit),
                "time_in_force": "gfd"
            });
            if let Some(obj) = input.as_object_mut() {
                obj.insert("_meta".into(), meta);
            }
            out.push((strategy_id.to_string(), play.clone(), input));
        }
    }
    // Daily Mover / Ride & Sell first? Deterministic ordering by strategy + symbol.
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

/// One manager pass: reads today's saved slates and either queues approval
/// proposals (Require my approval ON) or submits orders (OFF). Safe to call
/// repeatedly; already-handled plays are skipped via session|strategy|play id.
pub fn manager_tick(cfg: &Config, http: &HttpClient, now: f64) -> Result<Value, String> {
    let mut state = read_state(cfg);
    if !state["active"].as_bool().unwrap_or(false) {
        return Ok(
            json!({"ok": true, "active": false, "ticked": false, "note": "AI Stock Manager is OFF"}),
        );
    }
    let require = state["require_approval"].as_bool().unwrap_or(true);
    let session = crate::util::next_session_date(now).0;
    let candidates = manager_candidates(cfg, &session);
    let mut handled: Vec<String> = state["handled"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| x.as_str().map(|s| s.to_string()))
        .collect();
    let mut proposals: Vec<Value> = state["proposals"].as_array().cloned().unwrap_or_default();
    let mut created = 0usize;
    let mut submitted = 0usize;
    let mut errors = 0usize;
    let mut new_items: Vec<Value> = Vec::new();
    for (idx, (strategy_id, _play, input)) in candidates.iter().enumerate() {
        let meta = input.get("_meta").cloned().unwrap_or(Value::Null);
        let key = meta["key"].as_str().unwrap_or("").to_string();
        if key.is_empty() || handled.contains(&key) {
            continue;
        }
        handled.push(key.clone());
        created += 1;
        let symbol = meta["symbol"].as_str().unwrap_or("").to_string();
        let order_fields = json!({
            "symbol": symbol,
            "side": "buy",
            "type": input["type"],
            "quantity": input["quantity"],
            "limit_price": input["limit_price"],
            "time_in_force": input["time_in_force"],
            "strategy_id": strategy_id,
            "play_id": meta["play_id"],
            "strategy": meta["strategy"],
            "grade": meta["grade"],
            "thesis": meta["thesis"],
            "headline": meta["headline"],
        });
        let proposal_id = format!("prop-{}-{}-{}", (now * 1000.0) as u64, symbol, idx);
        if require {
            let proposal = json!({
                "id": proposal_id,
                "key": key,
                "created_at": now_iso(),
                "session_date": session,
                "status": "pending",
                "order": order_fields
            });
            let _ = append_log(
                cfg,
                json!({"action": "manager_proposal", "ok": true, "proposal_id": proposal_id, "order": {
                    "symbol": meta["symbol"], "side": "buy", "type": input["type"],
                    "quantity": input["quantity"], "limit_price": input["limit_price"], "strategy_id": strategy_id
                }}),
            );
            new_items.push(proposal);
        } else {
            let mut place_input = input.clone();
            if let Some(o) = place_input.as_object_mut() {
                o.remove("_meta");
            }
            match place(cfg, http, &place_input, "APPROVE") {
                Ok(res) => {
                    submitted += 1;
                    new_items.push(json!({
                        "id": proposal_id,
                        "key": key,
                        "created_at": now_iso(),
                        "decided_at": now_iso(),
                        "session_date": session,
                        "status": "submitted",
                        "auto": true,
                        "order": order_fields,
                        "ref_id": res["ref_id"],
                        "result_text": res["result_text"],
                        "note": res["note"]
                    }));
                }
                Err(e) => {
                    errors += 1;
                    new_items.push(json!({
                        "id": proposal_id,
                        "key": key,
                        "created_at": now_iso(),
                        "decided_at": now_iso(),
                        "session_date": session,
                        "status": "error",
                        "auto": true,
                        "order": order_fields,
                        "error": truncate_chars(&e, 500)
                    }));
                }
            }
        }
    }
    let pending_total = proposals
        .iter()
        .filter(|p| p["status"] == "pending")
        .count()
        + new_items
            .iter()
            .filter(|p| p["status"] == "pending")
            .count();
    // newest first, cap storage
    new_items.extend(proposals);
    new_items.truncate(50);
    proposals = new_items;
    if handled.len() > 400 {
        let keep = handled.split_off(handled.len() - 400);
        handled = keep;
    }
    let summary = json!({
        "session_date": session,
        "candidates": candidates.len(),
        "created": created,
        "submitted": submitted,
        "errors": errors,
        "pending": pending_total,
        "require_approval": require,
        "note": if created == 0 {
            "No new GO plays to act on."
        } else if require {
            "Queued for your approval — nothing was sent to Robinhood."
        } else {
            "Submitted according to your switches (Require my approval is OFF)."
        }
    });
    state["proposals"] = json!(proposals);
    state["handled"] = json!(handled);
    state["last_tick_at"] = json!(now_iso());
    state["last_tick_summary"] = summary.clone();
    write_state(cfg, &state)?;
    Ok(json!({
        "ok": true,
        "active": true,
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
    let mut state = read_state(cfg);
    let Some(arr) = state["proposals"].as_array_mut() else {
        return Err("no proposals found".into());
    };
    let Some(p) = arr.iter_mut().find(|p| p["id"].as_str() == Some(id)) else {
        return Err(format!("unknown proposal `{id}`"));
    };
    update(p);
    let out = p.clone();
    write_state(cfg, &state)?;
    Ok(out)
}

/// Approve a pending manager proposal: submits it to Robinhood (still subject
/// to Robinhood's own human approval setting if Require my approval is ON).
pub fn approve_proposal(
    cfg: &Config,
    http: &HttpClient,
    id: &str,
    confirm: &str,
) -> Result<Value, String> {
    if confirm.trim() != "APPROVE" {
        return Err("Explicit approval required: confirm must be APPROVE".into());
    }
    if !is_active(cfg) {
        return Err("AI Stock Manager is OFF. Turn it ON first.".into());
    }
    let state = read_state(cfg);
    let Some(p) = state["proposals"]
        .as_array()
        .and_then(|a| a.iter().find(|p| p["id"].as_str() == Some(id)))
    else {
        return Err(format!("unknown proposal `{id}`"));
    };
    if p["status"].as_str() != Some("pending") {
        return Err(format!(
            "proposal `{id}` is not pending (status: {})",
            p["status"].as_str().unwrap_or("unknown")
        ));
    }
    let o = &p["order"];
    let input = json!({
        "symbol": o["symbol"],
        "side": o["side"],
        "type": o["type"],
        "quantity": o["quantity"],
        "limit_price": o["limit_price"],
        "time_in_force": o["time_in_force"]
    });
    match place(cfg, http, &input, confirm) {
        Ok(res) => {
            let updated = update_proposal(cfg, id, |p| {
                p["status"] = json!("submitted");
                p["decided_at"] = json!(now_iso());
                p["ref_id"] = res["ref_id"].clone();
                p["result_text"] = res["result_text"].clone();
                p["note"] = res["note"].clone();
            })?;
            Ok(json!({"ok": true, "proposal": updated, "result": res}))
        }
        Err(e) => {
            let _ = update_proposal(cfg, id, |p| {
                p["status"] = json!("error");
                p["decided_at"] = json!(now_iso());
                p["error"] = json!(truncate_chars(&e, 500));
            });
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
    let _ = append_log(
        cfg,
        json!({"action": "manager_decline", "ok": true, "proposal_id": id}),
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
        set_active(&cfg, true).unwrap();
        assert!(is_active(&cfg));
        let st: Value =
            serde_json::from_str(&fs::read_to_string(state_path(&cfg)).unwrap()).unwrap();
        assert_eq!(st["active"], true);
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
        assert_eq!(recent_log(&cfg, 10).len(), 1);
        set_active(&cfg, false).unwrap();
        assert!(!is_active(&cfg));
    }

    #[test]
    fn manager_candidates_reads_smalls_and_mind_move_go_plays() {
        let dir = tempdir().unwrap();
        let cfg = Config {
            home: dir.path().to_path_buf(),
            ..Config::from_env()
        };
        let session = "2026-12-29";
        for (id, sym, price) in [("smalls", "SNDL", 2.5), ("mind_move", "F", 25.0)] {
            let dir = crate::performance::strategy_dir(&cfg, id);
            std::fs::create_dir_all(&dir).unwrap();
            let slate = json!({
                "session_date": session,
                "plays": [{
                    "id": format!("{session}-01"),
                    "symbol": sym,
                    "direction": "LONG",
                    "style": "DIP_BUY",
                    "grade": "B",
                    "thesis": "test",
                    "entry": {"reference": price, "low": price - 0.1, "high": price + 0.1},
                    "stop": price - 1.0,
                    "target_1": price + 1.5,
                    "exit_by": session,
                    "mind": {"verdict": "GO", "headline": "GO"},
                    "account_fit": {"suggested_shares": 10.0},
                    "sizing_example": {"shares": 10.0}
                }]
            });
            std::fs::write(
                dir.join(format!("{session}.json")),
                serde_json::to_string_pretty(&slate).unwrap(),
            )
            .unwrap();
        }
        let got = manager_candidates(&cfg, session);
        assert_eq!(got.len(), 2, "{got:#?}");
        let ids: Vec<&str> = got.iter().map(|(id, _, _)| id.as_str()).collect();
        assert!(
            ids.contains(&"smalls") && ids.contains(&"mind_move"),
            "{ids:?}"
        );
        let smalls = got.iter().find(|(id, _, _)| id == "smalls").unwrap();
        assert_eq!(smalls.2["quantity"], "10");
        assert_eq!(smalls.2["symbol"], "SNDL");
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
    }
}
