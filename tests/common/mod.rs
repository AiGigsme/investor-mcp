//! Shared integration-test helpers: a tiny blocking HTTP server plus a router
//! that mimics every public API used by investor-mcp (no real network needed).

#![allow(dead_code)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

pub struct FakeReply {
    pub status: u16,
    pub content_type: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl FakeReply {
    pub fn json(status: u16, body: String) -> Self {
        FakeReply {
            status,
            content_type: "application/json".into(),
            headers: Vec::new(),
            body,
        }
    }
    pub fn text(status: u16, content_type: &str, body: String) -> Self {
        FakeReply {
            status,
            content_type: content_type.into(),
            headers: Vec::new(),
            body,
        }
    }
    pub fn header(mut self, key: &str, value: &str) -> Self {
        self.headers.push((key.into(), value.into()));
        self
    }
}

type Handler = Arc<
    dyn Fn(&str, &str, &str, &str, &std::collections::HashMap<String, String>) -> FakeReply
        + Send
        + Sync,
>;

pub struct FakeServer {
    pub base: String,
    pub requests: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl FakeServer {
    pub fn start<F>(handler: F) -> Self
    where
        F: Fn(&str, &str, &str, &str, &std::collections::HashMap<String, String>) -> FakeReply
            + Send
            + Sync
            + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind fake server");
        listener.set_nonblocking(true).expect("nonblocking");
        let addr = listener.local_addr().unwrap();
        let base = format!("http://{addr}");
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = stop.clone();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let requests_thread = requests.clone();
        let handler: Handler = Arc::new(handler);
        let base_thread = base.clone();
        let join = thread::spawn(move || {
            while !stop_thread.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        handle_conn(stream, &handler, &requests_thread, &base_thread)
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(2))
                    }
                    Err(_) => break,
                }
            }
        });
        FakeServer {
            base,
            requests,
            stop,
            join: Some(join),
        }
    }

    pub fn env(&self, home: &std::path::Path) -> Vec<(String, String)> {
        vec![
            ("INVESTOR_MCP_HOME".into(), home.display().to_string()),
            ("INVESTOR_ROBINHOOD_BASE".into(), self.base.clone()),
            (
                "INVESTOR_ROBINHOOD_MCP_URL".into(),
                format!("{}/mcp/trading", self.base),
            ),
            ("INVESTOR_GAMMA_BASE".into(), self.base.clone()),
            ("INVESTOR_CLOB_BASE".into(), self.base.clone()),
            ("INVESTOR_KALSHI_BASE".into(), self.base.clone()),
            ("INVESTOR_STOCKTWITS_BASE".into(), self.base.clone()),
            ("INVESTOR_GOOGLE_NEWS_BASE".into(), self.base.clone()),
            ("INVESTOR_YAHOO_BASE".into(), self.base.clone()),
            // Off by default here: these fixtures cannot fill a reviewed slate,
            // and tests of the review switch it on.
            ("INVESTOR_TRADE_MIND".into(), "off".into()),
            ("INVESTOR_XAI_BASE".into(), format!("{}/v1", self.base)),
            ("INVESTOR_PERPLEXITY_BASE".into(), self.base.clone()),
            ("INVESTOR_MUSE_BASE".into(), format!("{}/v1", self.base)),
            ("INVESTOR_CACHE_TTL".into(), "0".into()),
            ("INVESTOR_HTTP_TIMEOUT".into(), "10".into()),
            // Tests must never launch the user's real browser (the fake OAuth
            // endpoint used to open stray tabs on the desktop).
            ("INVESTOR_NO_BROWSER".into(), "1".into()),
        ]
    }
}

/// Environment for tests that call the AI providers: points every provider
/// base at the fake server and supplies fake keys (never real secrets).
pub fn model_env(fake: &FakeServer, home: &std::path::Path) -> Vec<(String, String)> {
    let mut env = fake.env(home);
    env.extend([
        ("INVESTOR_XAI_BASE".into(), format!("{}/v1", fake.base)),
        ("INVESTOR_PERPLEXITY_BASE".into(), fake.base.clone()),
        ("INVESTOR_MUSE_BASE".into(), format!("{}/v1", fake.base)),
        ("XAI_API_KEY".into(), "sk-test-xai-secret-0001".into()),
        ("PERPLEXITY_API_KEY".into(), "pplx-test-secret-0002".into()),
        ("MODEL_API_KEY".into(), "muse-test-secret-0003".into()),
        ("INVESTOR_LLM_TIMEOUT".into(), "30".into()),
        // Keep automatic Trade Intelligence AI review out of research tests
        // that assert exact provider call counts; dedicated tests override it.
        ("INVESTOR_TRADE_MIND_AI".into(), "0".into()),
    ]);
    env
}

impl Drop for FakeServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

fn handle_conn(
    stream: TcpStream,
    handler: &Handler,
    requests: &Arc<Mutex<Vec<String>>>,
    base: &str,
) {
    // On macOS an accepted socket can inherit the listener's non-blocking flag.
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));
    let Ok(mut write_stream) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(stream);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).unwrap_or(0) == 0 {
        return;
    }
    let parts: Vec<&str> = request_line.split_whitespace().collect();
    if parts.len() < 2 {
        return;
    }
    let method = parts[0].to_string();
    let path = parts[1].to_string();
    let mut content_length = 0usize;
    let mut headers: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            break;
        }
        if line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                content_length = v.trim().parse().unwrap_or(0);
            }
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    let mut body = vec![0u8; content_length];
    if content_length > 0 {
        let _ = reader.read_exact(&mut body);
    }
    let body = String::from_utf8_lossy(&body).to_string();
    if let Ok(mut log) = requests.lock() {
        log.push(format!("{method} {path}"));
    }
    let reply = handler(&method, &path, &body, base, &headers);
    let reason = match reply.status {
        200 => "OK",
        401 => "Unauthorized",
        404 => "Not Found",
        405 => "Method Not Allowed",
        _ => "Status",
    };
    let mut head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n",
        reply.status,
        reason,
        reply.content_type,
        reply.body.len()
    );
    for (k, v) in &reply.headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    let _ = write_stream.write_all(head.as_bytes());
    let _ = write_stream.write_all(reply.body.as_bytes());
    let _ = write_stream.flush();
}

// ---------- deterministic fixtures ----------

pub const FIXTURE_SYMBOLS: &[&str] = &[
    "AAPL", "MSFT", "SPY", "NVDA", "QQQ", "IWM", "XLK", "XLF", "XLE", "XLV", "XLY", "XLP", "XLI",
    "XLU", "GLD", "TLT", "SH", "PSQ", "AMZN", "GOOGL", "META", "TSLA", "AVGO", "NFLX", "AMD",
    "JPM", "COST", "DIA", "F", "SOFI", "AAL", "BAC", "INTC", "PFE", "CMCSA", "HBAN", "SNDL",
    "PLUG", "SOUN", "RIG", "TLRY", "SCHD", "JEPI", "JEPQ", "QYLD",
];

pub const SMALL_PRICE_FIXTURES: &[&str] = &["SNDL", "PLUG", "SOUN", "RIG", "TLRY"];

pub fn bar_close(symbol: &str, i: usize) -> f64 {
    let (base, slope) = match symbol {
        // Low-share-price fixtures for small-account / volume-concept tests.
        "F" => (22.0, 0.02),
        "SOFI" => (35.0, 0.03),
        "AAL" => (48.0, 0.02),
        "BAC" => (60.0, 0.04),
        "INTC" => (72.0, 0.02),
        "PFE" => (82.0, 0.01),
        "CMCSA" => (30.0, 0.01),
        "HBAN" => (25.0, 0.02),
        // $1–$5 fixtures for the Smalls strategy.
        "SNDL" => (2.10, 0.0012),
        "PLUG" => (3.10, 0.0015),
        "SOUN" => (1.70, 0.0010),
        "RIG" => (4.20, 0.0011),
        "TLRY" => (1.40, 0.0008),
        "AAPL" => (100.0, 0.12),
        "MSFT" => (150.0, 0.10),
        "SPY" => (400.0, 0.08),
        "NVDA" => (80.0, 0.20),
        other => {
            let idx = FIXTURE_SYMBOLS
                .iter()
                .position(|s| *s == other)
                .unwrap_or(3) as f64;
            (50.0 + idx * 6.0, 0.08 + (idx % 4.0) * 0.025)
        }
    };
    let amp = if matches!(symbol, "AAPL" | "MSFT" | "SPY" | "NVDA") {
        2.0
    } else {
        let idx = FIXTURE_SYMBOLS
            .iter()
            .position(|s| *s == symbol)
            .unwrap_or(0) as f64;
        1.6 + (idx % 3.0) * 0.8
    };
    let phase = if matches!(symbol, "AAPL" | "MSFT" | "SPY" | "NVDA") {
        0.0
    } else {
        let idx = FIXTURE_SYMBOLS
            .iter()
            .position(|s| *s == symbol)
            .unwrap_or(0) as f64;
        idx * 0.37
    };
    base + i as f64 * slope + (i as f64 * 0.5 + phase).sin() * amp
}

pub fn last_close(symbol: &str, n: usize) -> f64 {
    bar_close(symbol, n - 1)
}

pub fn bars_json(symbol: &str, n: usize) -> String {
    let mut rows = Vec::with_capacity(n);
    for i in 0..n {
        let c = bar_close(symbol, i);
        let day = 20_000 + i as i64;
        let (y, m, d) = investor_mcp::util::civil_from_days(day);
        rows.push(serde_json::json!({
            "begins_at": format!("{y:04}-{m:02}-{d:02}T00:00:00Z"),
            "open_price": format!("{:.4}", c - 0.3),
            "close_price": format!("{:.4}", c),
            "high_price": format!("{:.4}", c + 1.0),
            "low_price": format!("{:.4}", c - 1.0),
            "volume": if i == n - 1 { 2_500_000 } else { 1_000_000 },
            "session": "reg",
            "interpolated": false
        }));
    }
    serde_json::json!({"symbol": symbol, "historicals": rows}).to_string()
}

/// 260 proportional daily bars for the $1–$5 Smalls fixtures: a gentle climb
/// with a regular pullback wave so dip/breakout/range screens all see setups.
fn smalls_bars_json(symbol: &str) -> String {
    let n = 260usize;
    let end = last_close(symbol, 260);
    let start = end * 0.82;
    let phase = SMALL_PRICE_FIXTURES
        .iter()
        .position(|x| *x == symbol)
        .unwrap_or(0) as f64
        * 0.6;
    let close = |i: usize| {
        let trend = start + (end - start) * (i as f64 / (n - 1) as f64);
        let wave = (i as f64 * 0.55 + phase).sin() * end * 0.045;
        (trend + wave).max(0.5)
    };
    let rows: Vec<serde_json::Value> = (0..n)
        .map(|i| {
            let c = close(i);
            let o = if i == 0 { c } else { close(i - 1) };
            let (y, m, d) = investor_mcp::util::civil_from_days(20_000 + i as i64 - 259);
            serde_json::json!({
                "begins_at": format!("{y:04}-{m:02}-{d:02}T00:00:00Z"),
                "open_price": format!("{o:.4}"),
                "close_price": format!("{c:.4}"),
                "high_price": format!("{:.4}", c * 1.035),
                "low_price": format!("{:.4}", c * 0.965),
                "volume": 6_000_000
            })
        })
        .collect();
    serde_json::json!({"symbol": symbol, "historicals": rows}).to_string()
}

/// 900 daily bars ending at the symbol's quoted price: a steady rise with a
/// regular two-day dip and recovery, on enough volume to be tradeable.
fn dip_bars_json(symbol: &str) -> String {
    let n = 900usize;
    let end = last_close(symbol, 260);
    let close = |i: usize| {
        let wave = [0.0, 0.7, 1.4, 0.2, -1.0, 0.3][(i + 6 - (n - 1) % 6 + 4) % 6];
        end + 1.0 - (n - 1 - i) as f64 * 0.05 + wave
    };
    let rows: Vec<serde_json::Value> = (0..n)
        .map(|i| {
            let c = close(i);
            let o = if i == 0 { c } else { close(i - 1) };
            let (y, m, d) = investor_mcp::util::civil_from_days(19_400 + i as i64);
            serde_json::json!({
                "begins_at": format!("{y:04}-{m:02}-{d:02}T00:00:00Z"),
                "open_price": format!("{o:.4}"), "close_price": format!("{c:.4}"),
                "high_price": format!("{:.4}", o.max(c) + 0.4),
                "low_price": format!("{:.4}", o.min(c) - 0.4),
                "volume": 5_000_000
            })
        })
        .collect();
    serde_json::json!({"symbol": symbol, "historicals": rows}).to_string()
}

fn known_symbol(symbol: &str) -> bool {
    FIXTURE_SYMBOLS.contains(&symbol)
}

fn query_param<'a>(query: &'a str, key: &str) -> Option<&'a str> {
    query.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        if k == key {
            Some(v)
        } else {
            None
        }
    })
}

/// Router covering every endpoint used by the tools.
pub fn market_router(
) -> impl Fn(&str, &str, &str, &str, &std::collections::HashMap<String, String>) -> FakeReply
       + Send
       + Sync
       + 'static {
    |method, path, body, base, headers| {
        let (path_only, query) = match path.split_once('?') {
            Some((p, q)) => (p, q),
            None => (path, ""),
        };
        // --- Robinhood public quotes ---
        if path_only == "/quotes/" {
            let symbols = query_param(query, "symbols").unwrap_or("");
            let mut results = Vec::new();
            for raw in symbols.split(',') {
                let s = raw.to_ascii_uppercase();
                if known_symbol(&s) {
                    let n = 260;
                    let p = last_close(&s, n);
                    results.push(serde_json::json!({
                        "symbol": s,
                        "last_trade_price": format!("{p:.4}"),
                        "bid_price": format!("{:.4}", p - 0.07),
                        "ask_price": format!("{:.4}", p + 0.05),
                        "previous_close": format!("{:.4}", p * 0.99),
                        "last_extended_hours_trade_price": format!("{:.4}", p + 0.01),
                        "updated_at": "2026-12-26T21:00:00Z",
                        "venue_last_trade_time": "2026-12-26T20:00:00Z",
                        "trading_halted": false,
                        "has_traded": true
                    }));
                }
            }
            return FakeReply::json(200, serde_json::json!({"results": results}).to_string());
        }
        // --- Robinhood history ---
        if let Some(rest) = path_only.strip_prefix("/marketdata/historicals/") {
            let sym = rest.trim_end_matches('/').to_ascii_uppercase();
            if known_symbol(&sym) {
                if SMALL_PRICE_FIXTURES.contains(&sym.as_str()) {
                    return FakeReply::json(200, smalls_bars_json(&sym));
                }
                if sym == "COST" && query.contains("5year") {
                    // Long, choppy uptrend whose dips reliably bounce.
                    return FakeReply::json(200, dip_bars_json(&sym));
                }
                return FakeReply::json(200, bars_json(&sym, 260));
            }
            return FakeReply::json(404, r#"{"detail":"Not found."}"#.into());
        }
        // --- Robinhood instruments ---
        if path_only == "/instruments/" {
            let q = query_param(query, "query")
                .unwrap_or("")
                .to_ascii_lowercase();
            if q.contains("apple") || q.contains("aapl") {
                return FakeReply::json(
                    200,
                    serde_json::json!({"results": [{
                        "id": "inst-aapl", "symbol": "AAPL", "name": "Apple Inc. Common Stock",
                        "simple_name": "Apple", "type": "stock", "state": "active", "country": "US",
                        "list_date": "1990-01-02", "tradeable": true, "tradability": "tradable",
                        "fractional_tradability": "tradable", "short_selling_tradability": "tradable",
                        "tradable_chain_id": "chain-aapl", "is_spac": false, "is_test": false,
                        "market": "https://api.robinhood.com/markets/XNAS/"
                    }]})
                    .to_string(),
                );
            }
            return FakeReply::json(200, r#"{"results":[]}"#.into());
        }
        if let Some(rest) = path_only.strip_prefix("/fundamentals/") {
            let sym = rest.trim_end_matches('/').to_ascii_uppercase();
            if !known_symbol(&sym) {
                return FakeReply::json(404, r#"{"detail":"Not found."}"#.into());
            }
            return FakeReply::json(
                200,
                serde_json::json!({
                    "market_date": "2026-12-24", "sector": "Technology", "industry": "Consumer Electronics",
                    "pe_ratio": "30.5", "pb_ratio": "40.1", "dividend_yield": "0.5",
                    "market_cap": "3000000000000", "high_52_weeks": "260.0", "low_52_weeks": "120.0",
                    "average_volume": "50000000", "description": "Fixture company for tests."
                })
                .to_string(),
            );
        }
        // --- Robinhood movers ---
        if path_only == "/midlands/movers/sp500/" {
            let dir = query_param(query, "direction").unwrap_or("up");
            let sym = if dir == "down" { "MSFT" } else { "AAPL" };
            let p = last_close(sym, 260);
            return FakeReply::json(
                200,
                serde_json::json!({"results": [{
                    "symbol": sym,
                    "updated_at": "2026-12-26T20:00:00Z",
                    "price_movement": {
                        "market_hours_last_movement_pct": if dir == "down" { "-2.50" } else { "3.25" },
                        "market_hours_last_price": format!("{p:.4}")
                    },
                    "description": "Fixture mover description"
                }]})
                .to_string(),
            );
        }
        // --- Robinhood option expirations ---
        if path_only == "/options/chains/" {
            return FakeReply::json(
                200,
                serde_json::json!({"results": [{
                    "id": "chain-aapl", "symbol": "AAPL",
                    "expiration_dates": ["2027-01-15", "2027-02-19"],
                    "trade_value_multiplier": "100.0000", "can_open_position": true
                }]})
                .to_string(),
            );
        }
        // --- Official Robinhood Trading MCP (OAuth probe + authenticated fake tools) ---
        if path_only == "/mcp/trading" {
            if method != "POST" {
                return FakeReply::text(405, "text/plain", "method not allowed".into());
            }
            let bearer = headers
                .get("authorization")
                .map(|v| v == "Bearer test-access-token" || v == "Bearer refreshed-access-token")
                .unwrap_or(false);
            if !bearer {
                let challenge = format!(
                    r#"Bearer resource_metadata="{base}/.well-known/oauth-protected-resource/mcp/trading""#
                );
                return FakeReply::text(401, "text/plain", "authentication required".into())
                    .header("WWW-Authenticate", &challenge);
            }
            let req: serde_json::Value =
                serde_json::from_str(body).unwrap_or(serde_json::Value::Null);
            let id = req.get("id").cloned().unwrap_or(serde_json::Value::Null);
            let method_name = req.get("method").and_then(|m| m.as_str()).unwrap_or("");
            match method_name {
                "initialize" => {
                    return FakeReply::json(
                        200,
                        serde_json::json!({"jsonrpc": "2.0", "id": id, "result": {
                            "protocolVersion": "2025-06-18",
                            "capabilities": {"tools": {}},
                            "serverInfo": {"name": "fake-robinhood", "version": "1"}
                        }})
                        .to_string(),
                    )
                    .header("Mcp-Session-Id", "fake-session-1");
                }
                "notifications/initialized" => {
                    return FakeReply::text(202, "application/json", String::new());
                }
                "tools/list" => {
                    let tools = serde_json::json!({"tools": [
                        {"name": "get_accounts", "description": "List Robinhood accounts (read-only).", "inputSchema": {"type": "object", "properties": {}}, "annotations": {"readOnlyHint": true}},
                        {"name": "get_equity_positions", "description": "List equity positions for an account (read-only).", "inputSchema": {"type": "object", "properties": {"account_number": {"type": "string"}}}, "annotations": {"readOnlyHint": true}},
                        {"name": "get_portfolio", "description": "Get the account portfolio value breakdown and buying power (read-only).", "inputSchema": {"type": "object", "properties": {"account_number": {"type": "string"}}, "required": ["account_number"]}, "annotations": {"readOnlyHint": true}},
                        {"name": "get_trade_approval_setting", "description": "Read whether trades need human approval (read-only).", "inputSchema": {"type": "object", "properties": {"account_number": {"type": "string"}}, "required": ["account_number"]}, "annotations": {"readOnlyHint": true}},
                        {"name": "get_trade_approvals", "description": "List pending trade approvals (read-only).", "inputSchema": {"type": "object", "properties": {"account_number": {"type": "string"}}, "required": ["account_number"]}, "annotations": {"readOnlyHint": true}},
                        {"name": "get_equity_quotes", "description": "Get real-time equity quotes (read-only).", "inputSchema": {"type": "object", "properties": {"symbols": {"type": "array", "items": {"type": "string"}}}, "required": ["symbols"]}, "annotations": {"readOnlyHint": true}},
                        {"name": "place_equity_order", "description": "Place an equity order (requires approval).", "inputSchema": {"type": "object", "properties": {"symbol": {"type": "string"}, "side": {"type": "string"}, "quantity": {"type": "string"}}}, "annotations": {"readOnlyHint": false, "destructiveHint": true}},
                        {"name": "cancel_equity_order", "description": "Cancel an open equity order (write).", "inputSchema": {"type": "object", "properties": {"account_number": {"type": "string"}, "order_id": {"type": "string"}}}, "annotations": {"readOnlyHint": false, "destructiveHint": true}}
                    ]});
                    return FakeReply::json(
                        200,
                        serde_json::json!({"jsonrpc": "2.0", "id": id, "result": tools})
                            .to_string(),
                    );
                }
                "tools/call" => {
                    let name = req["params"]["name"].as_str().unwrap_or("");
                    let args = req["params"]["arguments"].clone();
                    let acct = args
                        .get("account_number")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let acct_ok = acct == "TEST123456";
                    let (text, is_error) = match name {
                        "get_accounts" => (
                            serde_json::json!({"data": {"accounts": [
                                {"account_number": "TEST123456", "type": "limited_margin", "brokerage_account_type": "individual", "nickname": "MCP", "is_default": false, "agentic_allowed": true, "state": "active", "option_level": "option_level_2"},
                                {"account_number": "TEST999888", "type": "margin", "brokerage_account_type": "individual", "is_default": true, "agentic_allowed": false, "state": "active"}
                            ]}})
                            .to_string(),
                            false,
                        ),
                        "get_portfolio" => (
                            if acct_ok {
                                r#"{"data":{"total_value":"150.00","equity_value":"100.00","options_value":"0","crypto_value":"0","cash":"50.00","currency":"USD","buying_power":{"buying_power":"50.0000","unleveraged_buying_power":"50.0000","display_currency":"USD"}}}"#
                            } else {
                                r#"{"data":{"total_value":"300.00","equity_value":"0","options_value":"0","crypto_value":"0","cash":"300.00","currency":"USD","buying_power":{"buying_power":"300.0000","display_currency":"USD"}}}"#
                            }
                            .to_string(),
                            false,
                        ),
                        "get_equity_positions" => (
                            if acct_ok {
                                r#"{"data":{"positions":[{"symbol":"AAPL","quantity":"2","average_buy_price":"100.00","shares_available_for_sells":"2"},{"symbol":"QYLD","quantity":"184.021071","average_buy_price":"17.09","shares_available_for_sells":"184.021071"}]}}"#
                            } else {
                                r#"{"data":{"positions":[]}}"#
                            }
                            .to_string(),
                            false,
                        ),
                        "get_trade_approval_setting" => (
                            serde_json::json!({"data": {"setting": {"account_number": acct, "human_must_approve_trades": acct_ok, "updated_at": "2026-12-27T14:20:33Z"}}}).to_string(),
                            false,
                        ),
                        "get_trade_approvals" => (
                            if acct_ok {
                                r#"{"data":{"approvals":[{"title":"Buy 1 AAPL","summary_lines":["Review in Robinhood"]}]}}"#
                            } else {
                                r#"{"data":{"approvals":[]}}"#
                            }
                            .to_string(),
                            false,
                        ),
                        "get_equity_quotes" => {
                            let syms = args
                                .get("symbols")
                                .and_then(|v| v.as_array())
                                .cloned()
                                .unwrap_or_default();
                            let results: Vec<serde_json::Value> = syms
                                .iter()
                                .filter_map(|s| s.as_str())
                                .map(|s| {
                                    let last = if s == "QYLD" { "17.085" } else { "125.00" };
                                    serde_json::json!({
                                        "symbol": s,
                                        "quote": {"last_trade_price": last},
                                        "close": {"price": last}
                                    })
                                })
                                .collect();
                            (serde_json::json!({"data": {"results": results}}).to_string(), false)
                        }
                        "review_equity_order" => {
                            let order = serde_json::json!({
                                "data": {
                                    "symbol": args.get("symbol").cloned().unwrap_or(serde_json::json!("")),
                                    "side": args.get("side").cloned().unwrap_or(serde_json::json!("")),
                                    "type": args.get("type").cloned().unwrap_or(serde_json::json!("")),
                                    "quantity": args.get("quantity").cloned().unwrap_or(serde_json::json!("")),
                                    "limit_price": args.get("limit_price").cloned().unwrap_or(serde_json::Value::Null),
                                    "quote": {"last_trade_price": "125.00"},
                                    "alerts": [],
                                    "preview": true
                                }
                            });
                            (order.to_string(), false)
                        }
                        "place_equity_order" => {
                            let order = serde_json::json!({
                                "data": {
                                    "id": "order-test-1",
                                    "state": "pending_approval",
                                    "symbol": args.get("symbol").cloned().unwrap_or(serde_json::json!("")),
                                    "side": args.get("side").cloned().unwrap_or(serde_json::json!("")),
                                    "type": args.get("type").cloned().unwrap_or(serde_json::json!("")),
                                    "quantity": args.get("quantity").cloned().unwrap_or(serde_json::json!("")),
                                    "limit_price": args.get("limit_price").cloned().unwrap_or(serde_json::Value::Null),
                                    "time_in_force": args.get("time_in_force").cloned().unwrap_or(serde_json::json!("gfd")),
                                    "ref_id": args.get("ref_id").cloned().unwrap_or(serde_json::Value::Null)
                                }
                            });
                            (order.to_string(), false)
                        }
                        "cancel_equity_order" => {
                            let order = serde_json::json!({
                                "data": {
                                    "id": args.get("order_id").cloned().unwrap_or(serde_json::json!("")),
                                    "state": "cancelled"
                                }
                            });
                            (order.to_string(), false)
                        }
                        _ => (format!("unknown tool {name}"), false),
                    };
                    return FakeReply::json(
                        200,
                        serde_json::json!({"jsonrpc": "2.0", "id": id, "result": {
                            "content": [{"type": "text", "text": text}],
                            "isError": is_error
                        }})
                        .to_string(),
                    );
                }
                _ => {
                    return FakeReply::json(
                        200,
                        serde_json::json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "method not found"}}).to_string(),
                    );
                }
            }
        }
        // --- Fake OAuth 2.1 endpoints for the in-app Sites flow ---
        if path_only == "/oauth/register" && method == "POST" {
            let body_v: serde_json::Value =
                serde_json::from_str(body).unwrap_or(serde_json::Value::Null);
            let redirects = body_v
                .get("redirect_uris")
                .cloned()
                .unwrap_or_else(|| serde_json::json!([]));
            return FakeReply::json(
                200,
                serde_json::json!({"client_id": "test-client-id", "redirect_uris": redirects})
                    .to_string(),
            );
        }
        if path_only == "/oauth2/token" && method == "POST" {
            if body.contains("grant_type=refresh_token") {
                return FakeReply::json(
                    200,
                    serde_json::json!({
                        "access_token": "refreshed-access-token",
                        "token_type": "Bearer",
                        "expires_in": 3600
                    })
                    .to_string(),
                );
            }
            if body.contains("grant_type=authorization_code") {
                if body.contains("code=fake-code") {
                    return FakeReply::json(
                        200,
                        serde_json::json!({
                            "access_token": "test-access-token",
                            "refresh_token": "test-refresh-token",
                            "token_type": "Bearer",
                            "expires_in": 3600
                        })
                        .to_string(),
                    );
                }
                return FakeReply::json(400, r#"{"error":"invalid_grant"}"#.into());
            }
            return FakeReply::json(400, r#"{"error":"unsupported_grant_type"}"#.into());
        }
        if path_only == "/oauth" {
            return FakeReply::text(
                200,
                "text/html; charset=utf-8",
                "<html>fake Robinhood OAuth</html>".into(),
            );
        }
        if path_only == "/.well-known/oauth-protected-resource/mcp/trading" {
            return FakeReply::json(
                200,
                serde_json::json!({
                    "authorization_servers": [format!("{base}/mcp/trading")],
                    "bearer_methods_supported": ["header"],
                    "resource": format!("{base}/mcp/trading"),
                    "scopes_supported": ["internal"]
                })
                .to_string(),
            );
        }
        if path_only == "/.well-known/oauth-authorization-server" {
            return FakeReply::json(
                200,
                serde_json::json!({
                    "issuer": format!("{base}/mcp/trading"),
                    "authorization_endpoint": format!("{base}/oauth"),
                    "token_endpoint": format!("{base}/oauth2/token"),
                    "registration_endpoint": format!("{base}/oauth/register"),
                    "code_challenge_methods_supported": ["S256"],
                    "grant_types_supported": ["authorization_code", "refresh_token"]
                })
                .to_string(),
            );
        }
        // --- Polymarket Gamma ---
        if path_only == "/markets" {
            if let Some(slug) = query_param(query, "slug") {
                if slug == "test-slug" {
                    return FakeReply::json(
                        200,
                        serde_json::json!([{
                            "question": "Will the test event happen?",
                            "slug": "test-slug",
                            "outcomes": "[\"Yes\", \"No\"]",
                            "clobTokenIds": "[\"tok-yes\", \"tok-no\"]"
                        }])
                        .to_string(),
                    );
                }
                return FakeReply::json(200, "[]".into());
            }
            return FakeReply::json(
                200,
                serde_json::json!([
                    {
                        "id": "m1", "question": "Will the test event happen?", "slug": "test-event",
                        "conditionId": "0xabc", "outcomePrices": "[\"0.45\", \"0.55\"]",
                        "volume24hr": 60000, "liquidity": "120000", "volumeNum": 200000,
                        "endDate": "2099-01-01T00:00:00Z"
                    },
                    {
                        "id": "m2", "question": "Dead market?", "slug": "dead-market",
                        "conditionId": "0xdef", "outcomePrices": "[\"0.02\", \"0.98\"]",
                        "volume24hr": 0, "liquidity": "10", "volumeNum": 100,
                        "endDate": "2099-01-01T00:00:00Z"
                    }
                ])
                .to_string(),
            );
        }
        // --- Polymarket CLOB book ---
        if path_only == "/book" {
            if query_param(query, "token_id") == Some("tok-yes") {
                return FakeReply::json(
                    200,
                    serde_json::json!({
                        "asset_id": "tok-yes", "timestamp": "1798000000000",
                        "bids": [{"price": "0.44", "size": "500"}, {"price": "0.43", "size": "1000"}],
                        "asks": [{"price": "0.46", "size": "600"}, {"price": "0.47", "size": "900"}],
                        "last_trade_price": "0.45", "tick_size": "0.01", "min_order_size": "5"
                    })
                    .to_string(),
                );
            }
            return FakeReply::json(
                404,
                r#"{"error":"No orderbook exists for the requested token id"}"#.into(),
            );
        }
        // --- Kalshi ---
        if path_only == "/trade-api/v2/events" {
            return FakeReply::json(
                200,
                serde_json::json!({
                    "events": [{
                        "event_ticker": "TESTEVENT", "title": "Will the Kalshi test pass?", "category": "Science and Technology",
                        "markets": [{
                            "ticker": "TESTEVENT-YES", "event_ticker": "TESTEVENT",
                            "title": "Will the Kalshi test pass?", "status": "active",
                            "yes_bid_dollars": "0.4000", "yes_ask_dollars": "0.4400",
                            "last_price_dollars": "0.4200", "previous_price_dollars": "0.4000",
                            "volume_24h_fp": "6000.00", "open_interest_fp": "7000.00", "volume_fp": "50000.00",
                            "close_time": "2099-01-01T00:00:00Z"
                        }, {
                            "ticker": "TESTEVENT-DEAD", "event_ticker": "TESTEVENT",
                            "title": "Dead Kalshi market", "status": "active",
                            "yes_bid_dollars": "0.4000", "yes_ask_dollars": "0.4400",
                            "last_price_dollars": "0.4200", "previous_price_dollars": "0.4000",
                            "volume_24h_fp": "0.00", "open_interest_fp": "0.00", "volume_fp": "0.00",
                            "close_time": "2099-01-01T00:00:00Z"
                        }]
                    }],
                    "cursor": ""
                })
                .to_string(),
            );
        }
        // --- StockTwits ---
        if path_only == "/api/2/streams/symbol/AAPL.json" {
            return FakeReply::json(
                200,
                serde_json::json!({
                    "symbol": {"symbol": "AAPL", "title": "Apple Inc", "exchange": "NASDAQ", "watchlist_count": 12345},
                    "messages": [
                        {"body": "Strong breakout, buying calls!", "created_at": "2026-12-26T10:00:00Z",
                         "entities": {"sentiment": {"basic": "Bullish"}}},
                        {"body": "Not bullish here, selling.", "created_at": "2026-12-26T10:01:00Z"},
                        {"body": "earnings next week", "created_at": "2026-12-26T10:02:00Z"}
                    ]
                })
                .to_string(),
            );
        }
        if path_only == "/api/2/trending/symbols.json" {
            return FakeReply::json(
                200,
                serde_json::json!({"symbols": [
                    {"symbol": "AAPL", "title": "Apple Inc", "exchange": "NASDAQ", "watchlist_count": 12345},
                    {"symbol": "TSLA.X", "title": "Tesla", "exchange": "CRYPTO", "watchlist_count": 999}
                ]})
                .to_string(),
            );
        }
        // --- Yahoo Finance chart dividend events (Dividend Bank tracker) ---
        if method == "GET" && path_only.starts_with("/v8/finance/chart/") {
            let sym = path_only
                .strip_prefix("/v8/finance/chart/")
                .unwrap_or("")
                .trim_matches('/')
                .to_ascii_uppercase();
            let spec: Option<(f64, f64, bool)> = match sym.as_str() {
                "SCHD" => Some((28.0, 0.25, false)),
                "VYM" => Some((130.0, 0.70, false)),
                "VIG" => Some((200.0, 0.95, false)),
                "DGRO" => Some((65.0, 0.32, false)),
                "NOBL" => Some((105.0, 0.70, false)),
                "JEPI" => Some((58.0, 0.48, true)),
                "JEPQ" => Some((55.0, 0.60, true)),
                "DIVO" => Some((40.0, 0.20, true)),
                "SPHD" => Some((48.0, 0.17, true)),
                "HDV" => Some((115.0, 1.05, false)),
                "SDY" => Some((140.0, 1.10, false)),
                "FDVV" => Some((55.0, 0.50, false)),
                "QYLD" => Some((17.0, 0.17, true)),
                "O" => Some((60.0, 0.27, true)),
                "MAIN" => Some((55.0, 0.25, true)),
                "STAG" => Some((36.0, 0.13, true)),
                "ABBV" => Some((200.0, 1.65, false)),
                "JNJ" => Some((160.0, 1.30, false)),
                "KO" => Some((65.0, 0.52, false)),
                "PG" => Some((165.0, 1.05, false)),
                _ => None,
            };
            if let Some((price, amount, monthly)) = spec {
                let now = investor_mcp::util::now_unix() as i64;
                let step_days: i64 = if monthly { 30 } else { 91 };
                let count: i64 = if monthly { 18 } else { 8 };
                let mut divs = serde_json::Map::new();
                for i in 0..count {
                    let ts = now - (i * step_days + 3) * 86_400;
                    divs.insert(
                        ts.to_string(),
                        serde_json::json!({"amount": amount, "date": ts}),
                    );
                }
                // 60 monthly closes ending at `price`; QYLD trends down so the
                // ROC/lifecycle health proxy has a caution case in fixtures.
                let trend: f64 = match sym.as_str() {
                    "QYLD" => -0.25,
                    "JEPQ" => 0.18,
                    "MAIN" => 0.05,
                    "O" => 0.06,
                    _ => 0.10,
                };
                let n = 60i64;
                let start = price / (1.0 + trend);
                let mut stamps = Vec::new();
                let mut closes = Vec::new();
                for i in 0..n {
                    let frac = i as f64 / (n - 1) as f64;
                    let ts = now - (n - 1 - i) * 30 * 86_400;
                    let close = start * (1.0 + trend * frac);
                    stamps.push(ts);
                    closes.push(serde_json::json!((close * 10000.0).round() / 10000.0));
                }
                return FakeReply::json(
                    200,
                    serde_json::json!({"chart": {"result": [{
                        "meta": {"symbol": sym, "regularMarketPrice": price, "currency": "USD"},
                        "timestamp": stamps,
                        "indicators": {"quote": [{"close": closes}]},
                        "events": {"dividends": divs}
                    }], "error": null}})
                    .to_string(),
                );
            }
            return FakeReply::json(
                404,
                r#"{"chart":{"result":null,"error":{"code":"Not Found"}}}"#.into(),
            );
        }
        // --- Google News RSS ---
        if path_only == "/rss/search" {
            let xml = r#"<?xml version="1.0"?><rss><channel>
                <item><title>META_TITLE_QUOTE - Yahoo Finance</title><link>http://news/junk</link><pubDate>Sat, 26 Dec 2026 10:00:00 GMT</pubDate><source url="http://y">Yahoo Finance</source></item>
                <item><title>Apple beats earnings, raises guidance and announces buyback - Reuters</title><link>http://news/1</link><pubDate>Fri, 25 Dec 2026 10:00:00 GMT</pubDate><source url="http://r">Reuters</source></item>
                <item><title>Regulator opens probe into Apple, shares plunge - Example News</title><link>http://news/2</link><pubDate>Fri, 25 Dec 2026 09:00:00 GMT</pubDate><source url="http://e">Example News</source></item>
                <item><title>Apple launches new product - The Verge</title><link>http://news/3</link><pubDate>Thu, 24 Dec 2026 09:00:00 GMT</pubDate><source url="http://v">The Verge</source></item>
            </channel></rss>"#;
            return FakeReply::text(200, "application/rss+xml", xml.into());
        }
        // --- Robinhood public earnings metadata ---
        if path_only == "/marketdata/earnings/" {
            let sym = query_param(query, "symbol")
                .unwrap_or("")
                .to_ascii_uppercase();
            let candidates = [
                "AAPL", "MSFT", "NVDA", "AMZN", "GOOGL", "META", "TSLA", "AVGO", "NFLX", "AMD",
                "JPM", "COST",
            ];
            if let Some(idx) = candidates.iter().position(|x| *x == sym) {
                let session =
                    investor_mcp::util::next_session_date(investor_mcp::util::now_unix()).0;
                let days = 3 + (idx as i64 % 6);
                let edate = investor_mcp::util::date_add_days(&session, days).unwrap();
                let timing = if idx % 2 == 0 { "am" } else { "pm" };
                return FakeReply::json(
                    200,
                    serde_json::json!({"results": [
                        {"quarter": 4, "year": 2026, "eps": {"estimate": "1.50", "actual": "1.60"},
                         "report": {"date": "2026-01-15", "timing": "am", "verified": true}},
                        {"quarter": 1, "year": 2027, "eps": {"estimate": "1.80", "actual": null},
                         "report": {"date": edate, "timing": timing, "verified": idx % 3 != 0}}
                    ]})
                    .to_string(),
                );
            }
            return FakeReply::json(200, r#"{"results":[]}"#.into());
        }
        // --- OpenAI-compatible AI providers (Muse, xAI, Perplexity) ---
        let agent_api = path_only == "/v1/agent";
        if (agent_api || path_only.ends_with("/chat/completions")) && method == "POST" {
            let req: serde_json::Value =
                serde_json::from_str(body).unwrap_or(serde_json::Value::Null);
            if agent_api
                && (req.get("messages").is_some() || req["tools"][0]["type"] != "web_search")
            {
                return FakeReply::json(400, r#"{"error":{"message":"unknown field"}}"#.into());
            }
            let model = req["model"]
                .as_str()
                .or(req["effort"].as_str())
                .unwrap_or("")
                .to_string();
            let lower = model.to_lowercase();
            let provider = if agent_api {
                "perplexity"
            } else if lower.contains("grok") {
                "xai"
            } else if lower.contains("muse") {
                "muse"
            } else if lower.contains("deepseek") {
                "opencode"
            } else {
                "other"
            };
            if provider == "opencode"
                && headers
                    .get("x-opencode-session")
                    .map(|v| v.trim().is_empty())
                    .unwrap_or(true)
            {
                return FakeReply::json(
                    400,
                    r#"{"type":"error","error":{"type":"MissingSessionID","message":"Request is missing x-opencode-session"}}"#.into(),
                );
            }
            let user_text = req["messages"]
                .as_array()
                .and_then(|arr| arr.iter().rev().find(|m| m["role"] == "user"))
                .and_then(|m| m["content"].as_str())
                .or(req["input"].as_str())
                .unwrap_or("")
                .to_string();
            if lower.contains("fail") {
                return FakeReply::json(
                    401,
                    serde_json::json!({"error": {"message": "Incorrect API key provided", "type": "invalid_request_error"}}).to_string(),
                );
            }
            let content = if user_text.contains("task=research_7_plays") {
                let ids: Vec<String> = user_text
                    .lines()
                    .filter_map(|line| {
                        line.trim()
                            .strip_prefix("PLAY_ID=")
                            .map(|s| s.trim().to_string())
                    })
                    .collect();
                let mut plays = Vec::new();
                for (i, id) in ids.iter().enumerate() {
                    let last = i + 1 == ids.len();
                    let (verdict, conf) = match provider {
                        "xai" => ("CONFIRM", 70 + i as u32),
                        "perplexity" => (
                            if i == 0 || last { "CAUTION" } else { "CONFIRM" },
                            68 + i as u32,
                        ),
                        "muse" => (if last { "AVOID" } else { "CAUTION" }, 60 + i as u32),
                        _ => ("CONFIRM", 50),
                    };
                    plays.push(serde_json::json!({
                        "id": id,
                        "verdict": verdict,
                        "confidence": conf,
                        "summary": format!("{provider} summary for {id}: technical setup {} with event risk to verify.", if verdict == "AVOID" { "looks stretched" } else if verdict == "CAUTION" { "looks extended" } else { "looks constructive" }),
                        "risks": [format!("{provider} risk: earnings or news gap for {id}")],
                        "catalysts_or_news": [format!("{provider} catalyst: verify latest headlines for {id}")]
                    }));
                }
                serde_json::json!({
                    "overall": format!("{provider} overall: regime is mixed; size carefully and honor stops."),
                    "strategy_idea": format!("{provider}-STRATEGY-IDEA: buy first pullback to the 20-day SMA in relative-strength leaders during the midday window; stop 1.5 ATR; exit within 5 days."),
                    "plays": plays
                })
                .to_string()
            } else if user_text.contains("task=mind_move") {
                serde_json::json!({
                    "picks": [
                        {"symbol": "F", "why": "fixture AI pick: steady industrial bounce", "hold_sessions": 2},
                        {"symbol": "SOFI", "why": "fixture AI pick: momentum continuation", "hold_sessions": 2}
                    ]
                })
                .to_string()
            } else if user_text.contains("task=blind_review") {
                assert!(
                    !FIXTURE_SYMBOLS.iter().any(|s| user_text
                        .split(|c: char| !c.is_alphanumeric())
                        .any(|w| w == *s)),
                    "ticker leaked: {user_text}"
                );
                format!(
                    r#"{{"verdict":"CONFIRM","summary":"{provider} blind view","risks":["small sample"]}}"#
                )
            } else if user_text.contains("task=check_trade") {
                // MSFT draws a veto; everything else an enthusiastic yes that
                // also tries to rewrite the plan.
                let verdict = if user_text.contains("SYMBOL=MSFT") {
                    "AVOID"
                } else {
                    "CONFIRM"
                };
                serde_json::json!({
                    "verdict": verdict, "confidence": 90,
                    "summary": format!("{provider} trade check <script>alert(1)</script>"),
                    "events": [{"date": "2026-12-30", "event": "Fed minutes", "impact": "could move the market"}],
                    "risks": ["fixture risk"], "supports": ["fixture support"],
                    "watch": "fixture watch", "target": 9999, "shares": 9999
                })
                .to_string()
            } else if user_text.contains("task=propose_new_strategy") {
                format!("{provider}-STRATEGY-PROPOSAL: Rule 1 — rank S&P 500 stocks by 1-month relative strength. Rule 2 — enter a midday pullback to SMA20. Rule 3 — stop 1.5 ATR, sell 50% at 1.5R, exit by day 7.")
            } else {
                format!("{provider} ANSWER: Check earnings/news risk and whether entries trigger inside their windows. Question: {}", user_text.chars().take(80).collect::<String>())
            };
            let mut resp = serde_json::json!({
                "id": "chatcmpl-fake",
                "object": "chat.completion",
                "model": model,
                "choices": [{"index": 0, "message": {"role": "assistant", "content": content}, "finish_reason": "stop"}],
                "usage": {"prompt_tokens": 120, "completion_tokens": 80, "total_tokens": 200}
            });
            if agent_api {
                resp = serde_json::json!({
                    "id": "resp_fake", "object": "response", "status": "completed",
                    "model": "vendor/fake", "error": null,
                    "output": [
                        {"type": "search_results", "queries": ["q"], "results": [
                            {"id": 1, "title": "Fake news", "url": "https://example.com/news/aapl"},
                            {"id": 2, "title": "Market", "url": "https://example.com/news/market"}
                        ]},
                        {"type": "message", "role": "assistant", "status": "completed",
                         "content": [{"type": "output_text", "text": content, "annotations": []}]}
                    ],
                    "usage": {"input_tokens": 120, "output_tokens": 80, "total_tokens": 200}
                });
            }
            if provider == "xai" && req.get("search_parameters").is_some() {
                resp["citations"] = serde_json::json!(["https://example.com/xai/live"]);
            }
            return FakeReply::json(200, resp.to_string());
        }
        FakeReply::json(
            404,
            serde_json::json!({"error": "not found in fake server", "path": path}).to_string(),
        )
    }
}

// ---------- binary runner ----------

/// Build a Command for the binary with clean INVESTOR_* env vars plus overrides.
pub fn bin_command(env: &[(String, String)]) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_investor-mcp"));
    for key in [
        "INVESTOR_MCP_HOME",
        "INVESTOR_ROBINHOOD_BASE",
        "INVESTOR_ROBINHOOD_MCP_URL",
        "INVESTOR_GAMMA_BASE",
        "INVESTOR_CLOB_BASE",
        "INVESTOR_KALSHI_BASE",
        "INVESTOR_STOCKTWITS_BASE",
        "INVESTOR_GOOGLE_NEWS_BASE",
        "INVESTOR_YAHOO_BASE",
        "INVESTOR_CACHE_TTL",
        "INVESTOR_HTTP_TIMEOUT",
        "INVESTOR_LLM_TIMEOUT",
        "INVESTOR_XAI_MODEL",
        "INVESTOR_PERPLEXITY_MODEL",
        "INVESTOR_MUSE_MODEL",
        "INVESTOR_XAI_BASE",
        "INVESTOR_PERPLEXITY_BASE",
        "INVESTOR_MUSE_BASE",
        "ROBINHOOD_MCP_TOKEN",
        "XAI_API_KEY",
        "GROK_API_KEY",
        "PERPLEXITY_API_KEY",
        "MODEL_API_KEY",
        "MUSE_API_KEY",
        "META_API_KEY",
    ] {
        cmd.env_remove(key);
    }
    for (k, v) in env {
        cmd.env(k, v);
    }
    cmd
}

pub fn run_bin(
    args: &[&str],
    env: &[(String, String)],
    stdin_data: Option<&str>,
) -> (i32, String, String) {
    let mut cmd = bin_command(env);
    cmd.args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().expect("spawn investor-mcp");
    if let Some(data) = stdin_data {
        use std::io::Write as _;
        let mut stdin = child.stdin.take().expect("stdin");
        // A command may reject its arguments and exit before reading stdin.
        let _ = stdin.write_all(data.as_bytes());
    } else {
        drop(child.stdin.take());
    }
    let output = child.wait_with_output().expect("wait for investor-mcp");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).to_string(),
        String::from_utf8_lossy(&output.stderr).to_string(),
    )
}

pub fn run_json(
    args: &[&str],
    env: &[(String, String)],
    stdin_data: Option<&str>,
) -> serde_json::Value {
    let (code, out, err) = run_bin(args, env, stdin_data);
    assert_eq!(code, 0, "exit={code}\nstdout:\n{out}\nstderr:\n{err}");
    serde_json::from_str(&out).unwrap_or_else(|e| panic!("invalid JSON output: {e}\n{out}"))
}
