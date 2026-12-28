//! MCP JSON-RPC 2.0 stdio transport (newline-delimited JSON messages).

use crate::guide;
use crate::tools::{tool_definitions, Ctx};
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};

pub const SERVER_NAME: &str = "investor-mcp";
pub const SERVER_TITLE: &str = "Investor MCP";
pub const LATEST_PROTOCOL: &str = "2025-06-18";
const SUPPORTED_PROTOCOLS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

pub fn instructions() -> &'static str {
    "investor-mcp is a local-first, research-first investing toolkit. Start with daily_playbook: it builds up to seven reviewed, conditional stock/ETF trade plans for today's or the next US session; daily_mover_playbook adds up to seven same-session $1–4+ stock-swing plans (hard exit 15:50 ET, no overnight hold) and ride_sell_playbook adds up to seven pre-earnings run-up plans that must exit by 15:40 ET on the last safe session before the release (never through the announcement). smalls_playbook tests $1–$5 liquid common stocks with max $50 risk and $100 position per play over a 24-hour cycle; mind_move_playbook gives one to three daily ideas from configured LLMs grounded in the knowledge map (local mind-map fallback when no AI key answers) reviewed by Trade Intelligence for the 24-hour cycle. trade_check accepts a ticker alone (for example \"R\") to scan which knowledge-map strategies line up on it, with optional AI research/blind second opinions; completed checks are saved locally and can be reopened from the dashboard /intelligence History button without new AI calls, and results include colored visual guidance. Read strategy_summary for shadow-tracked performance of every generated play across all strategies, even if it was never taken (hypothetical daily-bar simulation at 1% risk per play). — 3 in the morning (09:30–11:00 ET), 2 midday (11:00–14:00 ET), 2 afternoon (14:00–15:45 ET) — each with entry rule, stop, two targets, 1%-risk sizing, day-by-day management and a hard exit within 7 calendar days. Use play_review for live status and IF FLAT / IF IN actions. Optional AI research: list_models shows Muse 1.1 (Meta) / xAI (Grok) / Perplexity / OpenCode Go (DeepSeek V4.1 Flash) key status (keys are added via the local dashboard's Models & keys panel or CLI `investor-mcp models set-key <provider>` (or environment variables) and are never shown). research_playbook asks those models to review the seven plays (per-play CONFIRM/CAUTION/AVOID verdicts, confidence, risks, catalysts/news, consensus, overall takes, one new strategy idea each, citations); ask_models answers questions with optional slate context; model_strategy proposes a new rules-based 1-7 day strategy. AI output can be wrong, stale or hallucinate — verify facts and citations. Public data comes from Robinhood, Polymarket, Kalshi, StockTwits and Google News RSS; analytics are deterministic and heuristic. It NEVER places real trades: paper_* tools edit only a local simulated ledger, and real execution should go through Robinhood's official Trading MCP (see robinhood_trading_status and resource investor://robinhood) with explicit human approval. Read investor://seven-plays, investor://strategies, investor://models and investor://guide for workflows; formulas are in investor://methodology."
}

fn ok_response(id: Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn err_response(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

fn tool_success(value: Value) -> Value {
    let text = serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string());
    json!({
        "content": [{"type": "text", "text": text}],
        "structuredContent": value,
        "isError": false
    })
}

fn tool_error(message: &str) -> Value {
    json!({
        "content": [{"type": "text", "text": message}],
        "isError": true
    })
}

fn handle_method(ctx: &Ctx, method: &str, params: &Value) -> Result<Value, (i64, String)> {
    match method {
        "initialize" => {
            let requested = params.get("protocolVersion").and_then(|v| v.as_str());
            let version = requested
                .filter(|v| SUPPORTED_PROTOCOLS.contains(v))
                .unwrap_or(LATEST_PROTOCOL);
            Ok(json!({
                "protocolVersion": version,
                "capabilities": {
                    "tools": {"listChanged": false},
                    "resources": {"subscribe": false, "listChanged": false}
                },
                "serverInfo": {
                    "name": SERVER_NAME,
                    "title": SERVER_TITLE,
                    "version": env!("CARGO_PKG_VERSION")
                },
                "instructions": instructions()
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => {
            let tools: Vec<Value> = tool_definitions().iter().map(|t| t.to_mcp_json()).collect();
            Ok(json!({"tools": tools}))
        }
        "tools/call" => {
            let name = params
                .get("name")
                .and_then(|v| v.as_str())
                .ok_or((-32602, "invalid params: missing tool `name`".to_string()))?;
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            if !args.is_object() {
                return Ok(tool_error("tool arguments must be a JSON object"));
            }
            if !tool_definitions().iter().any(|t| t.name == name) {
                return Err((-32602, format!("unknown tool '{name}'")));
            }
            let outcome = catch_unwind(AssertUnwindSafe(|| ctx.call(name, &args)));
            match outcome {
                Ok(Ok(value)) => Ok(tool_success(value)),
                Ok(Err(e)) => Ok(tool_error(&e)),
                Err(_) => Ok(tool_error("internal error while running tool")),
            }
        }
        "resources/list" => Ok(json!({"resources": guide::resource_list()})),
        "resources/templates/list" => Ok(json!({"resourceTemplates": []})),
        "resources/read" => {
            let uri = params
                .get("uri")
                .and_then(|v| v.as_str())
                .ok_or((-32602, "invalid params: missing resource `uri`".to_string()))?;
            match guide::resource_text(uri) {
                Some(text) => Ok(json!({
                    "contents": [{"uri": uri, "mimeType": "text/markdown", "text": text}]
                })),
                None => Err((-32002, format!("resource not found: {uri}"))),
            }
        }
        other => Err((-32601, format!("method not found: {other}"))),
    }
}

fn handle_single(ctx: &Ctx, req: &Value) -> Option<Value> {
    let Some(obj) = req.as_object() else {
        return Some(err_response(
            Value::Null,
            -32600,
            "invalid request: expected a JSON object",
        ));
    };
    // JSON-RPC notifications (no `id`) never receive a response.
    if !obj.contains_key("id") {
        return None;
    }
    let id = obj.get("id").cloned().unwrap_or(Value::Null);
    let Some(method) = obj.get("method").and_then(|m| m.as_str()) else {
        return Some(err_response(
            id,
            -32600,
            "invalid request: missing string `method`",
        ));
    };
    let params = obj.get("params").cloned().unwrap_or_else(|| json!({}));
    if !params.is_object() && !params.is_null() {
        return Some(err_response(
            id,
            -32602,
            "invalid params: expected an object",
        ));
    }
    match handle_method(ctx, method, &params) {
        Ok(result) => Some(ok_response(id, result)),
        Err((code, message)) => Some(err_response(id, code, &message)),
    }
}

/// Handle one decoded JSON-RPC message (or batch array). Returns None when
/// there is nothing to send back (all notifications).
pub fn handle_request(ctx: &Ctx, req: &Value) -> Option<Value> {
    if let Some(arr) = req.as_array() {
        if arr.is_empty() {
            return Some(err_response(
                Value::Null,
                -32600,
                "invalid request: empty batch",
            ));
        }
        let responses: Vec<Value> = arr.iter().filter_map(|r| handle_single(ctx, r)).collect();
        if responses.is_empty() {
            None
        } else {
            Some(Value::Array(responses))
        }
    } else {
        handle_single(ctx, req)
    }
}

/// Handle one newline-delimited JSON line from stdin.
pub fn handle_line(ctx: &Ctx, line: &str) -> Option<Value> {
    match serde_json::from_str::<Value>(line) {
        Ok(value) => handle_request(ctx, &value),
        Err(e) => Some(err_response(
            Value::Null,
            -32700,
            &format!("parse error: {e}"),
        )),
    }
}

/// Run the blocking stdio MCP loop until EOF.
pub fn serve_stdio(ctx: &Ctx, quiet: bool) -> i32 {
    if !quiet {
        eprintln!(
            "{} v{} — stdio MCP server ready (public research data + simulated paper trading; no real orders)",
            SERVER_NAME,
            env!("CARGO_PKG_VERSION")
        );
    }
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = io::BufWriter::new(stdout.lock());
    for line in stdin.lock().lines() {
        let line = match line {
            Ok(l) => l,
            Err(e) => {
                eprintln!("stdin read error: {e}");
                return 1;
            }
        };
        if line.trim().is_empty() {
            continue;
        }
        let Some(response) = handle_line(ctx, &line) else {
            continue;
        };
        if writeln!(out, "{response}").is_err() || out.flush().is_err() {
            return 0;
        }
    }
    0
}
