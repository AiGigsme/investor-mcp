//! Local 7 Plays dashboard: a tiny 127.0.0.1-only HTTP server (stdlib only)
//! that serves the rendered slate and exposes `/api/playbook` and `/refresh`.

use crate::config::Config;
use crate::http::HttpClient;
use crate::models::{self, ProviderSpec};
use crate::playbook::{self, load_or_generate};
use crate::playbook_html::{dashboard_links, render_summary_page};
use crate::strategies;
use crate::util::now_unix;
use serde_json::json;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::Command;
use std::time::Duration;

/// Open a URL in the user's default browser (best effort).
pub fn open_url(url: &str) -> bool {
    let spawned = if cfg!(target_os = "macos") {
        Command::new("open").arg(url).spawn()
    } else if cfg!(target_os = "windows") {
        Command::new("cmd").args(["/C", "start", "", url]).spawn()
    } else {
        Command::new("xdg-open").arg(url).spawn()
    };
    spawned.is_ok()
}

fn respond(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    content_type: &str,
    body: &str,
) -> std::io::Result<()> {
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\nReferrer-Policy: no-referrer\r\nCross-Origin-Resource-Policy: same-origin\r\nContent-Security-Policy: frame-ancestors 'none'\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(body.as_bytes())?;
    stream.flush()
}

struct Request {
    method: String,
    path: String,
    body: String,
    headers: HashMap<String, String>,
}

fn read_request(stream: &TcpStream) -> Option<Request> {
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut line = String::new();
    if reader.read_line(&mut line).ok()? == 0 {
        return None;
    }
    let parts: Vec<&str> = line.split_whitespace().collect();
    if parts.len() < 2 {
        return None;
    }
    let method = parts[0].to_string();
    let path = parts[1].split('?').next().unwrap_or("/").to_string();
    let mut content_length = 0usize;
    let mut headers = HashMap::new();
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h).ok()? == 0 {
            break;
        }
        if h == "\r\n" || h == "\n" {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let value = v.trim().to_string();
            if key == "content-length" {
                content_length = value.parse().unwrap_or(0);
            }
            headers.insert(key, value);
        }
    }
    let mut body_bytes = Vec::new();
    if content_length > 0 {
        if content_length > 1_048_576 {
            return None;
        }
        body_bytes = vec![0u8; content_length];
        if reader.read_exact(&mut body_bytes).is_err() {
            body_bytes.clear();
        }
    }
    Some(Request {
        method,
        path,
        body: String::from_utf8_lossy(&body_bytes).to_string(),
        headers,
    })
}

fn host_is_loopback(host: &str) -> bool {
    let h = host.trim().to_ascii_lowercase();
    if h.is_empty() {
        return false;
    }
    let name = if let Some(rest) = h.strip_prefix('[') {
        match rest.split_once(']') {
            Some((inside, _)) => format!("[{inside}]"),
            None => return false,
        }
    } else {
        h.split(':').next().unwrap_or("").to_string()
    };
    matches!(name.as_str(), "127.0.0.1" | "localhost" | "[::1]")
}

/// Reject cross-site browser requests (CSRF), DNS-rebinding Host headers and
/// non-JSON POSTs. The dashboard has no CORS headers and no login, so these
/// checks are the boundary that keeps another website from toggling switches
/// or placing orders through the user's local server.
fn validate_request(req: &Request) -> Result<(), (u16, &'static str, String)> {
    let host = req.headers.get("host").map(|s| s.trim()).unwrap_or("");
    if !host_is_loopback(host) {
        return Err((
            403,
            "Forbidden",
            "Host header must be localhost/127.0.0.1 for this local dashboard.".into(),
        ));
    }
    if let Some(site) = req.headers.get("sec-fetch-site") {
        let site = site.trim().to_ascii_lowercase();
        if site != "same-origin" && site != "none" {
            return Err((
                403,
                "Forbidden",
                "Cross-site browser request rejected (Sec-Fetch-Site).".into(),
            ));
        }
    }
    if let Some(origin) = req.headers.get("origin") {
        let expected = format!("http://{}", host.to_ascii_lowercase());
        if origin.trim().to_ascii_lowercase() != expected {
            return Err((
                403,
                "Forbidden",
                "Cross-origin request rejected (Origin must match this local dashboard).".into(),
            ));
        }
    }
    if req.method.eq_ignore_ascii_case("POST") {
        let ctype = req
            .headers
            .get("content-type")
            .map(|s| {
                s.split(';')
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_ascii_lowercase()
            })
            .unwrap_or_default();
        if ctype != "application/json" {
            return Err((
                415,
                "Unsupported Media Type",
                "POST requests must use Content-Type: application/json.".into(),
            ));
        }
    }
    Ok(())
}

fn api_save_key(cfg: &Config, body: &str) -> (u16, serde_json::Value) {
    let parsed: serde_json::Value = match serde_json::from_str(body) {
        Ok(v) => v,
        Err(_) => {
            return (
                400,
                json!({"ok": false, "error": "request body must be JSON"}),
            )
        }
    };
    let spec = match models::resolve_spec(parsed["provider"].as_str().unwrap_or("")) {
        Ok(s) => s,
        Err(e) => return (400, json!({"ok": false, "error": e})),
    };
    let key_raw = parsed
        .get("key")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let model_raw = parsed
        .get("model")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let (current_model, _) = models::effective_model(cfg, spec);
    let mut key_saved = false;
    let mut model_saved = false;
    if !key_raw.is_empty() {
        if let Err(e) = models::set_key(cfg, spec.id, &key_raw) {
            return (400, json!({"ok": false, "error": e}));
        }
        key_saved = true;
    }
    if !model_raw.is_empty() && model_raw != current_model {
        if let Err(e) = models::set_model(cfg, spec.id, &model_raw) {
            return (400, json!({"ok": false, "error": e}));
        }
        model_saved = true;
    }
    if !key_saved && !model_saved {
        return (
            400,
            json!({"ok": false, "error": format!("Nothing to save for {}: paste a key and/or change the model.", spec.name)}),
        );
    }
    (
        200,
        json!({
            "ok": true,
            "provider": spec.id,
            "name": spec.name,
            "key_saved": key_saved,
            "model_saved": model_saved,
            "status": models::provider_status(cfg, spec),
            "models": models::status(cfg),
        }),
    )
}

fn api_remove_key(cfg: &Config, body: &str) -> (u16, serde_json::Value) {
    let parsed: serde_json::Value = match serde_json::from_str(body) {
        Ok(v) => v,
        Err(_) => {
            return (
                400,
                json!({"ok": false, "error": "request body must be JSON"}),
            )
        }
    };
    let spec = match models::resolve_spec(parsed["provider"].as_str().unwrap_or("")) {
        Ok(s) => s,
        Err(e) => return (400, json!({"ok": false, "error": e})),
    };
    match models::remove_key(cfg, spec.id) {
        Ok(v) => (
            200,
            json!({
                "ok": true,
                "provider": spec.id,
                "name": spec.name,
                "removed_from_secrets_file": v["removed_from_secrets_file"],
                "key_configured": v["key_configured"],
                "note": v["note"],
                "models": models::status(cfg),
            }),
        ),
        Err(e) => (400, json!({"ok": false, "error": e})),
    }
}

fn api_test_models(cfg: &Config, body: &str) -> (u16, serde_json::Value) {
    let parsed: serde_json::Value = if body.trim().is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::from_str(body).unwrap_or(serde_json::Value::Null)
    };
    let selected: Vec<&'static ProviderSpec> = if let Some(arr) =
        parsed.get("providers").and_then(|x| x.as_array())
    {
        let mut out: Vec<&'static ProviderSpec> = Vec::new();
        for item in arr {
            if let Some(raw) = item.as_str() {
                match models::resolve_spec(raw) {
                    Ok(spec) => {
                        if !out.iter().any(|x| x.id == spec.id) {
                            out.push(spec);
                        }
                    }
                    Err(e) => return (400, json!({"ok": false, "error": e})),
                }
            }
        }
        if out.is_empty() {
            return (
                400,
                json!({"ok": false, "error": "providers must contain at least one provider id"}),
            );
        }
        out
    } else {
        models::PROVIDERS.iter().collect()
    };
    let results: Vec<serde_json::Value> = playbook::parallel_map(&selected, 3, |spec| {
        let spec = *spec;
        let (model, _) = models::effective_model(cfg, spec);
        if models::resolve_key(cfg, spec).is_none() {
            json!({
                "provider": spec.id,
                "name": spec.name,
                "model": model,
                "configured": false,
                "ok": false,
                "error": format!("No API key configured for {}. Paste one in the {} row and save it.", spec.name, spec.name),
            })
        } else {
            match models::test_provider(cfg, spec.id) {
                Ok(v) => {
                    let mut v = v;
                    v["configured"] = json!(true);
                    v
                }
                Err(e) => json!({
                    "provider": spec.id,
                    "name": spec.name,
                    "model": model,
                    "configured": true,
                    "ok": false,
                    "error": e,
                }),
            }
        }
    });
    let any_configured = results
        .iter()
        .any(|r| r["configured"].as_bool().unwrap_or(false));
    let all_configured_ok = any_configured
        && results
            .iter()
            .filter(|r| r["configured"].as_bool().unwrap_or(false))
            .all(|r| r["ok"].as_bool().unwrap_or(false));
    (
        200,
        json!({
            "ok": true,
            "any_configured": any_configured,
            "all_configured_ok": all_configured_ok,
            "results": results,
            "models": models::status(cfg),
        }),
    )
}

fn bundle_json(b: &playbook::PlaybookBundle) -> serde_json::Value {
    json!({
        "ok": true,
        "generated_now": b.generated,
        "session_date": b.session_date,
        "playbook": b.playbook,
        "review": b.review,
        "research": b.research,
        "paths": {
            "json": b.json_path.display().to_string(),
            "html": b.html_path.display().to_string(),
        },
    })
}

fn strategy_page_html(
    cfg: &Config,
    http: &HttpClient,
    id: &str,
    now: f64,
) -> Result<String, String> {
    let b = strategies::load_or_generate(cfg, http, id, false, now)?;
    let meta = strategies::meta(&b.strategy_id)
        .ok_or_else(|| format!("unknown strategy {}", b.strategy_id))?;
    let mut header = crate::playbook_html::HeaderStatus::base(&b.slate, &b.review);
    let rv = crate::sites::robinhood_view(cfg);
    let signed = rv["signed_in"].as_bool().unwrap_or(false);
    let tools = rv["tools_count"].as_i64().unwrap_or(0);
    let waiting = rv["login"]["status"].as_str() == Some("waiting");
    let auth = rv["auth_status"].as_str().unwrap_or("");
    header = header.robinhood(signed, tools, waiting, auth);
    let ms = models::status(cfg);
    let configured = ms["configured"].as_array().map(|a| a.len()).unwrap_or(0);
    let total = ms["providers"].as_array().map(|a| a.len()).unwrap_or(3);
    header = header.models(configured, total);
    Ok(strategies::render_dashboard_strategy(
        meta,
        &b.slate,
        &b.review,
        b.research.as_ref(),
        Some(&b.performance),
        Some(&header),
    ))
}

fn strategy_bundle_json(
    cfg: &Config,
    http: &HttpClient,
    id: &str,
    now: f64,
) -> Result<serde_json::Value, String> {
    let b = strategies::load_or_generate(cfg, http, id, false, now)?;
    Ok(json!({
        "ok": true,
        "generated_now": b.generated,
        "strategy_id": b.strategy_id,
        "strategy_name": b.name,
        "session_date": b.session_date,
        "slate": b.slate,
        "review": b.review,
        "performance": b.performance,
        "research": b.research,
        "paths": {
            "json": b.json_path.display().to_string(),
            "html": b.html_path.display().to_string(),
        },
    }))
}

/// Everything the dashboard's Robinhood panel needs: public-data status, a
/// live read-only probe of Robinhood's official Trading MCP endpoint, and
/// copyable client setup commands. Never signs in, reads an account or places
/// orders; OAuth tokens stay in the user's own MCP client.
pub fn api_robinhood(cfg: &Config, http: &HttpClient) -> serde_json::Value {
    let url = cfg.robinhood_mcp_url.clone();
    let exe = std::env::current_exe()
        .ok()
        .and_then(|p| p.to_str().map(|x| x.to_string()))
        .unwrap_or_else(|| "investor-mcp".to_string());
    let probe = crate::robinhood::trading_status(http, &url);
    let (probe_ok, probe_val, probe_error) = match probe {
        Ok(v) => (true, v, serde_json::Value::Null),
        Err(e) => (false, serde_json::Value::Null, serde_json::json!(e)),
    };
    let reachable = probe_val["reachable"].as_bool().unwrap_or(false);
    let http_status = probe_val["http_status"].clone();
    let auth_required = probe_val["auth_required"].as_bool().unwrap_or(false);
    let claude_investor = format!("claude mcp add investor -- {exe}");
    let claude_robinhood = format!("claude mcp add robinhood-trading --transport http {url}");
    let mcp_config = serde_json::json!({
        "mcpServers": {
            "investor": { "command": exe, "args": [] },
            "robinhood-trading": { "type": "http", "url": url }
        }
    });
    let site_view = crate::sites::robinhood_view(cfg);
    serde_json::json!({
        "ok": true,
        "app_ready": true,
        "app_connection": site_view,
        "public_market_data": {
            "active": true,
            "login_required": false,
            "what": "Quotes, daily bars, movers and earnings dates used by 7 Plays, Daily Mover and Ride & Sell are public Robinhood endpoints — no login, no connection needed.",
            "note": "That is why the app works today without connecting a Robinhood account."
        },
        "official_trading_mcp": {
            "endpoint": url,
            "probe_ok": probe_ok,
            "probe_error": probe_error,
            "reachable": reachable,
            "http_status": http_status,
            "auth_required": auth_required,
            "signed_in_here": false,
            "oauth": probe_val["oauth"].clone(),
            "official_docs": probe_val["official_docs"].clone(),
            "probe_note": "The probe only checks that the endpoint and OAuth metadata respond. It cannot see whether your MCP client is signed in — OAuth tokens live in your client, never in investor-mcp."
        },
        "client_config": {
            "claude_code": {
                "add_investor": claude_investor,
                "add_robinhood": claude_robinhood
            },
            "claude_desktop": format!("Settings -> Connectors -> Add custom connector -> URL {url}. Then add investor-mcp as a local stdio MCP server ({exe})."),
            "codex_or_other_clients": format!("Add a remote (HTTP) MCP server at {url} and finish OAuth in the browser when prompted; add investor-mcp as a stdio server running {exe}."),
            "mcp_json_example": mcp_config
        },
        "steps": [
            "Public market data is already working — every strategy, quote, daily bar and earnings date in this app needs no Robinhood login.",
            "Sign in right here in the app: click Sign in with Robinhood. Your browser opens Robinhood's OAuth page and approves access; the app receives the callback on 127.0.0.1 and stores the tokens owner-only (0600) on this computer, auto-refreshing them when needed. No Claude Code or separate MCP client is required.",
            "Once signed in, this panel lists the Robinhood MCP tools and lets you run the read-only ones (accounts, positions, orders, quotes) directly from the app.",
            "Equity buys/sells can be submitted from the approval-gated trading panel on the Robinhood screen: the AI Stock Manager switch must be ON and you must explicitly approve; with Require my approval ON, Robinhood human trade approval must also be ON so orders wait for your approval in the Robinhood app. Turning Require my approval OFF is a separate opt-in to autonomous operation. Options/crypto orders, watchlist/alert/scan edits and all other write tools remain refused.",
            "Optional: to let an external AI agent (Claude Code, Claude Desktop, Codex, …) use the same server, add robinhood-trading as an HTTP MCP server in that client and complete OAuth there too."
        ],
        "safety": [
            "investor-mcp never asks for or sees your Robinhood username, password or MFA code — only the OAuth tokens returned to this computer.",
            "OAuth tokens are saved owner-only (0600) in ~/.investor-mcp/site_tokens.json and are never printed, logged or returned by any API, MCP tool or page.",
            "investor-mcp runs only read-only Robinhood tools. Order/account-changing tools are refused here; real orders go only through Robinhood's official MCP with your approval in the Robinhood flow. The paper_* tools are simulated at live public quotes.",
            "You can use the strategies, shadow performance and paper book for as long as you like before connecting real trading."
        ],
        "learn_more": "MCP resource investor://robinhood (investor-mcp resource investor://robinhood) or README section 'Pair with Robinhood's official Trading MCP'."
    })
}

fn api_rh_connect(cfg: &Config, http: &HttpClient) -> (u16, serde_json::Value) {
    let res = (|| -> Result<serde_json::Value, String> {
        // Reuse an in-flight sign-in instead of spawning another browser tab
        // every time Connect is clicked.
        if let Some(login) = crate::sites::login_state(crate::sites::ROBINHOOD_SITE) {
            if login.status == "waiting" && !login.auth_url.is_empty() {
                return Ok(json!({
                    "ok": true,
                    "auth_url": login.auth_url,
                    "browser_opened": false,
                    "already_waiting": true,
                    "site": crate::sites::robinhood_view(cfg),
                    "note": "A Robinhood sign-in is already waiting for browser approval."
                }));
            }
        }
        crate::sites::ensure_robinhood(cfg)?;
        let (auth_url, _handle) =
            crate::sites::begin_login(cfg, http, crate::sites::ROBINHOOD_SITE)?;
        let browser_opened = crate::sites::open_in_browser(&auth_url);
        Ok(json!({
            "ok": true,
            "auth_url": auth_url,
            "browser_opened": browser_opened,
            "site": crate::sites::robinhood_view(cfg),
            "note": "Complete Robinhood sign-in in your browser; this panel updates automatically when the callback arrives."
        }))
    })();
    match res {
        Ok(v) => (200, v),
        Err(e) => (400, json!({"ok": false, "error": e})),
    }
}

fn api_rh_logout(cfg: &Config) -> (u16, serde_json::Value) {
    match crate::sites::sign_out(cfg, crate::sites::ROBINHOOD_SITE) {
        Ok(removed) => (
            200,
            json!({
                "ok": true,
                "removed": removed,
                "site": crate::sites::robinhood_view(cfg)
            }),
        ),
        Err(e) => (400, json!({"ok": false, "error": e})),
    }
}

fn api_rh_refresh_tools(cfg: &Config, http: &HttpClient) -> (u16, serde_json::Value) {
    match crate::sites::refresh_tools(cfg, http, crate::sites::ROBINHOOD_SITE) {
        Ok(n) => (
            200,
            json!({
                "ok": true,
                "tools_count": n,
                "site": crate::sites::robinhood_view(cfg)
            }),
        ),
        Err(e) => (400, json!({"ok": false, "error": e})),
    }
}

fn api_rh_call(cfg: &Config, http: &HttpClient, body: &str) -> (u16, serde_json::Value) {
    let parsed: serde_json::Value = match serde_json::from_str(body) {
        Ok(v) => v,
        Err(_) => {
            return (
                400,
                json!({"ok": false, "error": "request body must be JSON"}),
            )
        }
    };
    let tool = parsed
        .get("tool")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if tool.is_empty() {
        return (400, json!({"ok": false, "error": "missing `tool`"}));
    }
    let args = parsed
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    if !args.is_object() {
        return (
            400,
            json!({"ok": false, "error": "`arguments` must be a JSON object"}),
        );
    }
    match crate::sites::call_read_only_tool(cfg, http, crate::sites::ROBINHOOD_SITE, &tool, &args) {
        Ok(text) => (200, json!({"ok": true, "tool": tool, "text": text})),
        Err(e) => (400, json!({"ok": false, "error": e})),
    }
}

/// Run one MCP tool for the page, so the app and MCP clients share one path.
fn api_tool(
    ctx: &crate::tools::Ctx,
    tool: &str,
    body: &str,
) -> (u16, &'static str, serde_json::Value) {
    let args = if body.trim().is_empty() {
        Ok(json!({}))
    } else {
        serde_json::from_str::<serde_json::Value>(body)
            .map_err(|_| "request body must be JSON".to_string())
    };
    match args.and_then(|a| ctx.call(tool, &a)) {
        Ok(v) => (200, "OK", v),
        Err(e) => (400, "Bad Request", json!({"ok": false, "error": e})),
    }
}

fn parse_json_body(body: &str) -> Result<serde_json::Value, String> {
    if body.trim().is_empty() {
        return Ok(json!({}));
    }
    serde_json::from_str::<serde_json::Value>(body)
        .map_err(|_| "request body must be JSON".to_string())
}

fn api_play_ai_check(cfg: &Config, body: &str) -> (u16, serde_json::Value) {
    let parsed = match parse_json_body(body) {
        Ok(v) => v,
        Err(e) => return (400, json!({"ok": false, "error": e})),
    };
    let raw_sym = parsed["symbol"].as_str().unwrap_or("").trim();
    let symbol = if raw_sym.is_empty() {
        String::new()
    } else {
        match crate::robinhood::normalize_symbol(raw_sym) {
            Ok(s) => s,
            Err(e) => return (400, json!({"ok": false, "error": e})),
        }
    };
    let play_id = parsed["play_id"].as_str().unwrap_or("").trim();
    let strategy_raw = parsed["strategy_id"].as_str().unwrap_or("").trim();
    let session = parsed["session_date"].as_str().unwrap_or("").trim();
    let mut play = serde_json::Value::Null;
    if session.len() == 10 {
        if let Ok(sid) = crate::strategies::normalize_strategy(strategy_raw) {
            let (path, _) = crate::strategies::session_slate_paths(cfg, sid, session);
            if let Ok(text) = std::fs::read_to_string(&path) {
                if let Ok(slate) = serde_json::from_str::<serde_json::Value>(&text) {
                    if let Some(found) = slate["plays"]
                        .as_array()
                        .and_then(|a| a.iter().find(|p| p["id"].as_str() == Some(play_id)))
                        .cloned()
                    {
                        play = found;
                        if let Some(obj) = play.as_object_mut() {
                            obj.insert("strategy_id".into(), json!(sid));
                        }
                    }
                }
            }
        }
    }
    if play.is_null() {
        play = json!({"id": play_id, "symbol": symbol, "strategy_id": strategy_raw});
    }
    if play["symbol"].as_str().unwrap_or("").trim().is_empty() && !symbol.is_empty() {
        play["symbol"] = json!(symbol);
    }
    if play["symbol"].as_str().unwrap_or("").trim().is_empty() {
        return (400, json!({"ok": false, "error": "symbol is required"}));
    }
    match crate::research::play_ai_check(cfg, &play, &symbol, now_unix()) {
        Ok(v) => (200, v),
        Err(e) => (400, json!({"ok": false, "error": e})),
    }
}

fn api_trading_toggle(cfg: &Config, http: &HttpClient, body: &str) -> (u16, serde_json::Value) {
    let parsed = match parse_json_body(body) {
        Ok(v) => v,
        Err(e) => return (400, json!({"ok": false, "error": e})),
    };
    let Some(active) = parsed.get("active").and_then(|v| v.as_bool()) else {
        return (
            400,
            json!({"ok": false, "error": "missing boolean `active`"}),
        );
    };
    if active
        && !crate::trading::require_approval(cfg)
        && parsed.get("confirm").and_then(|v| v.as_str()) != Some("ALLOW_UNATTENDED")
    {
        return (
            400,
            json!({"ok": false, "error": "Require my approval is OFF. Send confirm=ALLOW_UNATTENDED to turn the AI Stock Manager ON without approval."}),
        );
    }
    match crate::trading::set_active(cfg, active) {
        Ok(v) => {
            let cancelled = if active {
                serde_json::Value::Null
            } else {
                crate::trading::cancel_managed_open_orders(cfg, http)
            };
            (
                200,
                json!({"ok": true, "active": active, "state": v, "cancelled_orders": cancelled, "status": crate::trading::status(cfg, http)}),
            )
        }
        Err(e) => (400, json!({"ok": false, "error": e})),
    }
}

fn api_trading_approval(cfg: &Config, body: &str) -> (u16, serde_json::Value) {
    let parsed = match parse_json_body(body) {
        Ok(v) => v,
        Err(e) => return (400, json!({"ok": false, "error": e})),
    };
    let Some(require) = parsed.get("require_approval").and_then(|v| v.as_bool()) else {
        return (
            400,
            json!({"ok": false, "error": "missing boolean `require_approval`"}),
        );
    };
    if !require && parsed.get("confirm").and_then(|v| v.as_str()) != Some("ALLOW_UNATTENDED") {
        return (
            400,
            json!({"ok": false, "error": "Turning approval OFF requires confirm=ALLOW_UNATTENDED."}),
        );
    }
    if !require && crate::trading::is_active(cfg) {
        // Turning approval off while the manager is armed could submit on the
        // next tick; require the manager to be switched off first so every
        // autonomous step is deliberate.
        return (
            400,
            json!({"ok": false, "error": "Turn the AI Stock Manager OFF before turning Require my approval OFF, then switch the manager ON again with the same confirmation."}),
        );
    }
    match crate::trading::set_require_approval(cfg, require) {
        Ok(v) => (
            200,
            json!({"ok": true, "require_approval": require, "state": v, "status": crate::trading::status(cfg, &HttpClient::new(cfg.http_timeout_secs))}),
        ),
        Err(e) => (400, json!({"ok": false, "error": e})),
    }
}

fn api_trading_preview(cfg: &Config, http: &HttpClient, body: &str) -> (u16, serde_json::Value) {
    let parsed = match parse_json_body(body) {
        Ok(v) => v,
        Err(e) => return (400, json!({"ok": false, "error": e})),
    };
    match crate::trading::preview(cfg, http, &parsed) {
        Ok(v) => (200, v),
        Err(e) => (400, json!({"ok": false, "error": e})),
    }
}

fn api_trading_place(cfg: &Config, http: &HttpClient, body: &str) -> (u16, serde_json::Value) {
    let parsed = match parse_json_body(body) {
        Ok(v) => v,
        Err(e) => return (400, json!({"ok": false, "error": e})),
    };
    let confirm = parsed.get("confirm").and_then(|v| v.as_str()).unwrap_or("");
    match crate::trading::place(cfg, http, &parsed, confirm) {
        Ok(v) => (200, v),
        Err(e) => (400, json!({"ok": false, "error": e})),
    }
}

fn api_trading_cancel(cfg: &Config, http: &HttpClient, body: &str) -> (u16, serde_json::Value) {
    let parsed = match parse_json_body(body) {
        Ok(v) => v,
        Err(e) => return (400, json!({"ok": false, "error": e})),
    };
    let confirm = parsed.get("confirm").and_then(|v| v.as_str()).unwrap_or("");
    match crate::trading::cancel(cfg, http, &parsed, confirm) {
        Ok(v) => (200, v),
        Err(e) => (400, json!({"ok": false, "error": e})),
    }
}

fn api_trading_proposal(
    cfg: &Config,
    http: &HttpClient,
    body: &str,
    approve: bool,
) -> (u16, serde_json::Value) {
    let parsed = match parse_json_body(body) {
        Ok(v) => v,
        Err(e) => return (400, json!({"ok": false, "error": e})),
    };
    let id = parsed
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if id.is_empty() {
        return (400, json!({"ok": false, "error": "missing proposal `id`"}));
    }
    let confirm = parsed.get("confirm").and_then(|v| v.as_str()).unwrap_or("");
    let res = if approve {
        crate::trading::approve_proposal(cfg, http, id, confirm)
    } else {
        crate::trading::decline_proposal(cfg, id, confirm)
    };
    match res {
        Ok(v) => (200, v),
        Err(e) => (400, json!({"ok": false, "error": e})),
    }
}

/// Serve the local dashboard until the process is killed (Ctrl-C).
pub fn serve_dashboard(
    cfg: &Config,
    http: &HttpClient,
    port: u16,
    open: bool,
    refresh: bool,
) -> Result<(), String> {
    let listener = TcpListener::bind(("127.0.0.1", port)).map_err(|e| {
        format!(
            "could not bind 127.0.0.1:{port}: {e}. Is another dashboard running? Try --port {}.",
            port.saturating_add(1)
        )
    })?;
    let actual_port = listener
        .local_addr()
        .map_err(|e| format!("could not read listener address: {e}"))?
        .port();
    let url = format!("http://127.0.0.1:{actual_port}/");
    // One write: a launcher that stops reading after the URL must not kill the
    // server with a broken pipe on a second line.
    println!("7 Plays dashboard: {url}\n  Local only (127.0.0.1) · Ctrl-C to stop");
    if refresh {
        let now = now_unix();
        for id in [
            strategies::SEVEN_PLAYS,
            strategies::DAILY_MOVER,
            strategies::RIDE_SELL,
        ] {
            match strategies::load_or_generate(cfg, http, id, true, now) {
                Ok(b) => println!(
                    "  Fresh {} slate for {} ready ({} plays)",
                    b.name,
                    b.session_date,
                    b.slate["plays"].as_array().map(|a| a.len()).unwrap_or(0)
                ),
                Err(e) => println!("  warning: initial refresh of {id} failed: {e}"),
            }
        }
    }
    let _ = std::io::stdout().flush();
    if open {
        if open_url(&url) {
            println!("  Opened in your default browser.");
        } else {
            println!("  Could not launch a browser automatically; open the URL above manually.");
        }
        let _ = std::io::stdout().flush();
    }

    // AI Stock Manager background loop: only acts while the dashboard is open
    // and the manager switch is ON. Default OFF; ticks every 20 seconds.
    {
        let mgr_cfg = cfg.clone();
        let loop_disabled = std::env::var("INVESTOR_NO_MANAGER_LOOP")
            .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
            .unwrap_or(false);
        if !loop_disabled {
            std::thread::spawn(move || loop {
                std::thread::sleep(Duration::from_secs(20));
                if crate::trading::is_active(&mgr_cfg) {
                    let h = HttpClient::new(mgr_cfg.http_timeout_secs);
                    let _ = crate::trading::manager_tick(&mgr_cfg, &h, crate::trading::clock_now());
                }
            });
        }
    }
    for incoming in listener.incoming() {
        let Ok(mut stream) = incoming else {
            continue;
        };
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(120)));
        let conn_cfg = cfg.clone();
        std::thread::spawn(move || {
            let ctx = crate::tools::Ctx::new(conn_cfg);
            let cfg = &ctx.cfg;
            let http = &ctx.http;
            let Some(req) = read_request(&stream) else {
                return;
            };
            if let Err((status, reason, msg)) = validate_request(&req) {
                let body = json!({"ok": false, "error": msg}).to_string();
                let _ = respond(&mut stream, status, reason, "application/json", &body);
                return;
            }
            let method = req.method;
            let path = req.path;
            let body = req.body;
            let _ = match (method.as_str(), path.as_str()) {
                ("GET", "/") | ("GET", "/index.html") | ("GET", "/seven-plays") => {
                    match strategy_page_html(cfg, http, strategies::SEVEN_PLAYS, now_unix()) {
                        Ok(html) => {
                            respond(&mut stream, 200, "OK", "text/html; charset=utf-8", &html)
                        }
                        Err(e) => respond(
                            &mut stream,
                            503,
                            "Service Unavailable",
                            "text/plain; charset=utf-8",
                            &format!(
                                "7 Plays is temporarily unavailable: {e}\n\nCheck connectivity and reload this page."
                            ),
                        ),
                    }
                }
                ("GET", "/daily-mover") => {
                    match strategy_page_html(cfg, http, strategies::DAILY_MOVER, now_unix()) {
                        Ok(html) => {
                            respond(&mut stream, 200, "OK", "text/html; charset=utf-8", &html)
                        }
                        Err(e) => respond(
                            &mut stream,
                            503,
                            "Service Unavailable",
                            "text/plain; charset=utf-8",
                            &format!(
                                "Daily Mover is temporarily unavailable: {e}\n\nCheck connectivity and reload this page."
                            ),
                        ),
                    }
                }
                ("GET", "/ride-sell") => {
                    match strategy_page_html(cfg, http, strategies::RIDE_SELL, now_unix()) {
                        Ok(html) => {
                            respond(&mut stream, 200, "OK", "text/html; charset=utf-8", &html)
                        }
                        Err(e) => respond(
                            &mut stream,
                            503,
                            "Service Unavailable",
                            "text/plain; charset=utf-8",
                            &format!(
                                "Ride & Sell is temporarily unavailable: {e}\n\nCheck connectivity and reload this page."
                            ),
                        ),
                    }
                }
                ("GET", "/smalls") => {
                    match strategy_page_html(cfg, http, strategies::SMALLS, now_unix()) {
                        Ok(html) => {
                            respond(&mut stream, 200, "OK", "text/html; charset=utf-8", &html)
                        }
                        Err(e) => respond(
                            &mut stream,
                            503,
                            "Service Unavailable",
                            "text/plain; charset=utf-8",
                            &format!(
                                "Smalls is temporarily unavailable: {e}\n\nCheck connectivity and reload this page."
                            ),
                        ),
                    }
                }
                ("GET", "/mind-move") => {
                    match strategy_page_html(cfg, http, strategies::MIND_MOVE, now_unix()) {
                        Ok(html) => {
                            respond(&mut stream, 200, "OK", "text/html; charset=utf-8", &html)
                        }
                        Err(e) => respond(
                            &mut stream,
                            503,
                            "Service Unavailable",
                            "text/plain; charset=utf-8",
                            &format!(
                                "Mind Move is temporarily unavailable: {e}\n\nCheck connectivity and reload this page."
                            ),
                        ),
                    }
                }
                ("GET", "/intelligence") => {
                    let html = crate::intelligence_html::render(&crate::knowledge::load(cfg), true);
                    respond(&mut stream, 200, "OK", "text/html; charset=utf-8", &html)
                }
                ("GET", "/dividends") => {
                    let html = crate::dividend_html::render(true);
                    respond(&mut stream, 200, "OK", "text/html; charset=utf-8", &html)
                }
                ("GET", "/api/dividends") => {
                    let v = crate::dividends::bank_json(cfg, http, now_unix());
                    respond(&mut stream, 200, "OK", "application/json", &v.to_string())
                }
                ("POST", "/api/dividends/holdings") => {
                    match crate::dividends::set_holding(cfg, http, &body, now_unix()) {
                        Ok(v) => respond(&mut stream, 200, "OK", "application/json", &v.to_string()),
                        Err(e) => respond(
                            &mut stream,
                            400,
                            "Bad Request",
                            "application/json",
                            &json!({"ok": false, "error": e}).to_string(),
                        ),
                    }
                }
                ("POST", "/api/dividends/settings") => {
                    match crate::dividends::set_settings(cfg, http, &body, now_unix()) {
                        Ok(v) => respond(&mut stream, 200, "OK", "application/json", &v.to_string()),
                        Err(e) => respond(
                            &mut stream,
                            400,
                            "Bad Request",
                            "application/json",
                            &json!({"ok": false, "error": e}).to_string(),
                        ),
                    }
                }
                ("POST", "/api/dividends/simulate") => {
                    match crate::dividends::simulate_bank(cfg, http, &body, now_unix()) {
                        Ok(v) => respond(&mut stream, 200, "OK", "application/json", &v.to_string()),
                        Err(e) => respond(
                            &mut stream,
                            400,
                            "Bad Request",
                            "application/json",
                            &json!({"ok": false, "error": e}).to_string(),
                        ),
                    }
                }
                ("GET", "/api/knowledge") => {
                    let (status, reason, v) = api_tool(&ctx, "trading_knowledge", "");
                    respond(&mut stream, status, reason, "application/json", &v.to_string())
                }
                ("POST", "/api/play-ai-check") => {
                    let (status, v) = api_play_ai_check(cfg, &body);
                    let reason = if status == 200 { "OK" } else { "Bad Request" };
                    respond(&mut stream, status, reason, "application/json", &v.to_string())
                }
                ("POST", "/api/trade-check") => {
                    let (status, reason, v) = api_tool(&ctx, "trade_check", &body);
                    respond(&mut stream, status, reason, "application/json", &v.to_string())
                }
                ("GET", "/api/trade-check/history") => {
                    let v = crate::history::list_checks(cfg);
                    respond(&mut stream, 200, "OK", "application/json", &v.to_string())
                }
                ("POST", "/api/trade-check/history/get") => {
                    let res = parse_json_body(&body).and_then(|v| {
                        let id = v.get("id").and_then(|x| x.as_str()).unwrap_or("");
                        crate::history::get_check(cfg, id)
                    });
                    match res {
                        Ok(v) => respond(&mut stream, 200, "OK", "application/json", &v.to_string()),
                        Err(e) => respond(
                            &mut stream,
                            400,
                            "Bad Request",
                            "application/json",
                            &json!({"ok": false, "error": e}).to_string(),
                        ),
                    }
                }
                ("POST", "/api/trade-ideas") => {
                    let (status, reason, v) = api_tool(&ctx, "trade_ideas", &body);
                    respond(&mut stream, status, reason, "application/json", &v.to_string())
                }
                ("GET", "/robinhood") => {
                    let html = crate::playbook_html::render_robinhood_page(true);
                    respond(&mut stream, 200, "OK", "text/html; charset=utf-8", &html)
                }
                ("GET", "/api/robinhood/overview") => {
                    let v = crate::sites::robinhood_overview(cfg, http);
                    respond(
                        &mut stream,
                        200,
                        "OK",
                        "application/json",
                        &v.to_string(),
                    )
                }
                ("GET", "/core") => {
                    let v = crate::core::build_cached(cfg, http, now_unix());
                    let html = crate::core_html::render(&v, true, Some(&dashboard_links()));
                    respond(&mut stream, 200, "OK", "text/html; charset=utf-8", &html)
                }
                ("GET", "/api/core") => {
                    let v = crate::core::build_cached(cfg, http, now_unix());
                    respond(&mut stream, 200, "OK", "application/json", &v.to_string())
                }
                ("GET", "/summary") => {
                    match strategies::strategy_summary(cfg, http, now_unix()) {
                        Ok(summary) => {
                            let html = render_summary_page(&summary, true, &dashboard_links());
                            respond(&mut stream, 200, "OK", "text/html; charset=utf-8", &html)
                        }
                        Err(e) => respond(
                            &mut stream,
                            503,
                            "Service Unavailable",
                            "text/plain; charset=utf-8",
                            &format!("Strategy summary is temporarily unavailable: {e}"),
                        ),
                    }
                }
                ("GET", "/api/playbook") => match load_or_generate(cfg, http, false, now_unix()) {
                    Ok(b) => respond(
                        &mut stream,
                        200,
                        "OK",
                        "application/json",
                        &bundle_json(&b).to_string(),
                    ),
                    Err(e) => respond(
                        &mut stream,
                        503,
                        "Service Unavailable",
                        "application/json",
                        &json!({"ok": false, "error": e}).to_string(),
                    ),
                },
                ("GET", "/api/summary") => match strategies::strategy_summary(cfg, http, now_unix()) {
                    Ok(summary) => respond(
                        &mut stream,
                        200,
                        "OK",
                        "application/json",
                        &summary.to_string(),
                    ),
                    Err(e) => respond(
                        &mut stream,
                        503,
                        "Service Unavailable",
                        "application/json",
                        &json!({"ok": false, "error": e}).to_string(),
                    ),
                },
                ("GET", "/api/daily-mover") => {
                    match strategy_bundle_json(cfg, http, strategies::DAILY_MOVER, now_unix()) {
                        Ok(v) => respond(&mut stream, 200, "OK", "application/json", &v.to_string()),
                        Err(e) => respond(
                            &mut stream,
                            503,
                            "Service Unavailable",
                            "application/json",
                            &json!({"ok": false, "error": e}).to_string(),
                        ),
                    }
                }
                ("GET", "/api/ride-sell") => {
                    match strategy_bundle_json(cfg, http, strategies::RIDE_SELL, now_unix()) {
                        Ok(v) => respond(&mut stream, 200, "OK", "application/json", &v.to_string()),
                        Err(e) => respond(
                            &mut stream,
                            503,
                            "Service Unavailable",
                            "application/json",
                            &json!({"ok": false, "error": e}).to_string(),
                        ),
                    }
                }
                ("GET", "/api/smalls") => {
                    match strategy_bundle_json(cfg, http, strategies::SMALLS, now_unix()) {
                        Ok(v) => respond(&mut stream, 200, "OK", "application/json", &v.to_string()),
                        Err(e) => respond(
                            &mut stream,
                            503,
                            "Service Unavailable",
                            "application/json",
                            &json!({"ok": false, "error": e}).to_string(),
                        ),
                    }
                }
                ("GET", "/api/mind-move") => {
                    match strategy_bundle_json(cfg, http, strategies::MIND_MOVE, now_unix()) {
                        Ok(v) => respond(&mut stream, 200, "OK", "application/json", &v.to_string()),
                        Err(e) => respond(
                            &mut stream,
                            503,
                            "Service Unavailable",
                            "application/json",
                            &json!({"ok": false, "error": e}).to_string(),
                        ),
                    }
                }
                ("POST", "/refresh") => {
                    let now = now_unix();
                    match strategies::load_or_generate(
                        cfg,
                        http,
                        strategies::SEVEN_PLAYS,
                        true,
                        now,
                    ) {
                        Ok(b7) => {
                            let mut errors: Vec<String> = Vec::new();
                            let dm_plays = match strategies::load_or_generate(
                                cfg,
                                http,
                                strategies::DAILY_MOVER,
                                true,
                                now,
                            ) {
                                Ok(b) => b.slate["plays"].as_array().map(|a| a.len()).unwrap_or(0),
                                Err(e) => {
                                    errors.push(format!("daily_mover: {e}"));
                                    0
                                }
                            };
                            let rs_plays = match strategies::load_or_generate(
                                cfg,
                                http,
                                strategies::RIDE_SELL,
                                true,
                                now,
                            ) {
                                Ok(b) => b.slate["plays"].as_array().map(|a| a.len()).unwrap_or(0),
                                Err(e) => {
                                    errors.push(format!("ride_sell: {e}"));
                                    0
                                }
                            };
                            let sm_plays = match strategies::load_or_generate(
                                cfg,
                                http,
                                strategies::SMALLS,
                                true,
                                now,
                            ) {
                                Ok(b) => b.slate["plays"].as_array().map(|a| a.len()).unwrap_or(0),
                                Err(e) => {
                                    errors.push(format!("smalls: {e}"));
                                    0
                                }
                            };
                            let mm_plays = match strategies::load_or_generate(
                                cfg,
                                http,
                                strategies::MIND_MOVE,
                                true,
                                now,
                            ) {
                                Ok(b) => b.slate["plays"].as_array().map(|a| a.len()).unwrap_or(0),
                                Err(e) => {
                                    errors.push(format!("mind_move: {e}"));
                                    0
                                }
                            };
                            let body = json!({
                                "ok": true,
                                "session_date": b7.session_date,
                                "generated_at": b7.slate["generated_at"],
                                "plays": b7.slate["plays"].as_array().map(|a| a.len()).unwrap_or(0),
                                "strategies": {
                                    "seven_plays": b7.slate["plays"].as_array().map(|a| a.len()).unwrap_or(0),
                                    "daily_mover": dm_plays,
                                    "ride_sell": rs_plays,
                                    "smalls": sm_plays,
                                    "mind_move": mm_plays,
                                },
                                "errors": errors,
                            });
                            respond(&mut stream, 200, "OK", "application/json", &body.to_string())
                        }
                        Err(e) => respond(
                            &mut stream,
                            503,
                            "Service Unavailable",
                            "application/json",
                            &json!({"ok": false, "error": e}).to_string(),
                        ),
                    }
                }
                ("POST", "/research") => {
                    // Ensure a slate exists (generating it if needed), then ask every
                    // configured AI provider for fresh research on the seven plays.
                    match load_or_generate(cfg, http, false, now_unix()) {
                        Ok(b) => {
                            let now = now_unix();
                            match crate::research::ensure_research(
                                cfg,
                                &b.playbook,
                                None,
                                true,
                                true,
                                now,
                            ) {
                                Ok(research) => {
                                    let status = crate::playbook::save_html(
                                        cfg,
                                        &b.playbook,
                                        &b.review,
                                        Some(&research),
                                    );
                                    let models = research["models"]
                                        .as_array()
                                        .cloned()
                                        .unwrap_or_default();
                                    let ok_count = models
                                        .iter()
                                        .filter(|m| m["ok"].as_bool().unwrap_or(false))
                                        .count();
                                    let body = json!({
                                        "ok": true,
                                        "session_date": b.session_date,
                                        "generated_at": research["generated_at"],
                                        "generated_at_et": research["generated_at_et"],
                                        "models_total": models.len(),
                                        "models_ok": ok_count,
                                        "errors": research["errors"],
                                        "html_saved": status.is_ok(),
                                    });
                                    respond(
                                        &mut stream,
                                        200,
                                        "OK",
                                        "application/json",
                                        &body.to_string(),
                                    )
                                }
                                Err(e) => respond(
                                    &mut stream,
                                    400,
                                    "Bad Request",
                                    "application/json",
                                    &json!({"ok": false, "error": e}).to_string(),
                                ),
                            }
                        }
                        Err(e) => respond(
                            &mut stream,
                            503,
                            "Service Unavailable",
                            "application/json",
                            &json!({"ok": false, "error": e}).to_string(),
                        ),
                    }
                }
                ("GET", "/api/models") => respond(
                    &mut stream,
                    200,
                    "OK",
                    "application/json",
                    &models::status(cfg).to_string(),
                ),
                ("POST", "/api/keys") => {
                    let (status, val) = api_save_key(cfg, &body);
                    let reason = if status == 200 { "OK" } else { "Bad Request" };
                    respond(&mut stream, status, reason, "application/json", &val.to_string())
                }
                ("POST", "/api/keys/remove") => {
                    let (status, val) = api_remove_key(cfg, &body);
                    let reason = if status == 200 { "OK" } else { "Bad Request" };
                    respond(&mut stream, status, reason, "application/json", &val.to_string())
                }
                ("POST", "/api/models/test") => {
                    let (status, val) = api_test_models(cfg, &body);
                    let reason = if status == 200 { "OK" } else { "Bad Request" };
                    respond(&mut stream, status, reason, "application/json", &val.to_string())
                }
                ("GET", "/api/robinhood") | ("POST", "/api/robinhood/check") => {
                    let v = api_robinhood(cfg, http);
                    respond(
                        &mut stream,
                        200,
                        "OK",
                        "application/json",
                        &v.to_string(),
                    )
                }
                ("POST", "/api/robinhood/connect") => {
                    let (status, v) = api_rh_connect(cfg, http);
                    let reason = if status == 200 { "OK" } else { "Bad Request" };
                    respond(&mut stream, status, reason, "application/json", &v.to_string())
                }
                ("POST", "/api/robinhood/logout") => {
                    let (status, v) = api_rh_logout(cfg);
                    let reason = if status == 200 { "OK" } else { "Bad Request" };
                    respond(&mut stream, status, reason, "application/json", &v.to_string())
                }
                ("POST", "/api/robinhood/refresh-tools") => {
                    let (status, v) = api_rh_refresh_tools(cfg, http);
                    let reason = if status == 200 { "OK" } else { "Bad Request" };
                    respond(&mut stream, status, reason, "application/json", &v.to_string())
                }
                ("POST", "/api/robinhood/call") => {
                    let (status, v) = api_rh_call(cfg, http, &body);
                    let reason = if status == 200 { "OK" } else { "Bad Request" };
                    respond(&mut stream, status, reason, "application/json", &v.to_string())
                }
                ("GET", "/api/trading/status") => {
                    let v = crate::trading::status(cfg, http);
                    respond(&mut stream, 200, "OK", "application/json", &v.to_string())
                }
                ("POST", "/api/trading/toggle") => {
                    let (status, v) = api_trading_toggle(cfg, http, &body);
                    let reason = if status == 200 { "OK" } else { "Bad Request" };
                    respond(&mut stream, status, reason, "application/json", &v.to_string())
                }
                ("POST", "/api/trading/approval") => {
                    let (status, v) = api_trading_approval(cfg, &body);
                    let reason = if status == 200 { "OK" } else { "Bad Request" };
                    respond(&mut stream, status, reason, "application/json", &v.to_string())
                }
                ("POST", "/api/trading/preview") => {
                    let (status, v) = api_trading_preview(cfg, http, &body);
                    let reason = if status == 200 { "OK" } else { "Bad Request" };
                    respond(&mut stream, status, reason, "application/json", &v.to_string())
                }
                ("POST", "/api/trading/place") => {
                    let (status, v) = api_trading_place(cfg, http, &body);
                    let reason = if status == 200 { "OK" } else { "Bad Request" };
                    respond(&mut stream, status, reason, "application/json", &v.to_string())
                }
                ("POST", "/api/trading/cancel") => {
                    let (status, v) = api_trading_cancel(cfg, http, &body);
                    let reason = if status == 200 { "OK" } else { "Bad Request" };
                    respond(&mut stream, status, reason, "application/json", &v.to_string())
                }
                ("POST", "/api/trading/manager/tick") => {
                    let v = match crate::trading::manager_tick(cfg, http, crate::trading::clock_now()) {
                        Ok(v) => v,
                        Err(e) => json!({"ok": false, "error": e}),
                    };
                    let status = if v["ok"] == true { 200 } else { 400 };
                    let reason = if status == 200 { "OK" } else { "Bad Request" };
                    respond(&mut stream, status, reason, "application/json", &v.to_string())
                }
                ("POST", "/api/trading/proposals/approve") => {
                    let (status, v) = api_trading_proposal(cfg, http, &body, true);
                    let reason = if status == 200 { "OK" } else { "Bad Request" };
                    respond(&mut stream, status, reason, "application/json", &v.to_string())
                }
                ("POST", "/api/trading/proposals/decline") => {
                    let (status, v) = api_trading_proposal(cfg, http, &body, false);
                    let reason = if status == 200 { "OK" } else { "Bad Request" };
                    respond(&mut stream, status, reason, "application/json", &v.to_string())
                }
                ("GET", "/health") => respond(&mut stream, 200, "OK", "text/plain", "ok"),
                ("GET", "/favicon.ico") => respond(&mut stream, 204, "No Content", "image/x-icon", ""),
                _ => respond(
                    &mut stream,
                    404,
                    "Not Found",
                    "application/json",
                    &json!({"ok": false, "error": "not found; try GET /, /api/playbook or POST /refresh"}).to_string(),
                ),
            };
        });
    }
    Ok(())
}
