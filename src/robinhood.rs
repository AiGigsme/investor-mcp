//! Public Robinhood market-data endpoints (no login, no account access).
//!
//! These are read-only quotes, instruments, fundamentals, movers, historicals and
//! option-expiration metadata. Order placement is intentionally out of scope; use
//! Robinhood's official Trading MCP with human approval for real execution.

use crate::http::HttpClient;
use crate::indicators::Bar;
use crate::util::{truncate_chars, urlencode, vf, vs};
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::time::Duration;

const QUOTE_TTL: Duration = Duration::from_secs(8);
const HISTORY_TTL: Duration = Duration::from_secs(60);
const SLOW_TTL: Duration = Duration::from_secs(900);

#[derive(Clone, Debug)]
pub struct Quote {
    pub symbol: String,
    pub price: f64,
    pub bid: f64,
    pub ask: f64,
    pub previous_close: f64,
    pub extended_hours_price: Option<f64>,
    pub updated_at: String,
    pub venue_trade_time: Option<String>,
    pub trading_halted: bool,
    pub has_traded: bool,
}

impl Quote {
    pub fn change(&self) -> f64 {
        if self.previous_close > 0.0 {
            self.price - self.previous_close
        } else {
            0.0
        }
    }

    pub fn change_pct(&self) -> f64 {
        if self.previous_close > 0.0 {
            (self.price / self.previous_close - 1.0) * 100.0
        } else {
            0.0
        }
    }

    pub fn to_json(&self) -> Value {
        let mut o = Map::new();
        o.insert("symbol".into(), json!(self.symbol));
        o.insert("price".into(), json!(crate::util::clean(self.price)));
        o.insert("bid".into(), json!(crate::util::clean(self.bid)));
        o.insert("ask".into(), json!(crate::util::clean(self.ask)));
        o.insert(
            "previous_close".into(),
            json!(crate::util::clean(self.previous_close)),
        );
        o.insert(
            "change".into(),
            json!(crate::util::round_to(self.change(), 4)),
        );
        o.insert(
            "change_pct".into(),
            json!(crate::util::round_to(self.change_pct(), 3)),
        );
        if let Some(x) = self.extended_hours_price {
            o.insert("extended_hours_price".into(), json!(crate::util::clean(x)));
        }
        o.insert("updated_at".into(), json!(self.updated_at));
        if let Some(t) = &self.venue_trade_time {
            o.insert("last_trade_time".into(), json!(t));
        }
        o.insert("trading_halted".into(), json!(self.trading_halted));
        o.insert("has_traded".into(), json!(self.has_traded));
        Value::Object(o)
    }
}

pub fn normalize_symbol(raw: &str) -> Result<String, String> {
    let s = raw.trim().to_ascii_uppercase();
    if s.is_empty() {
        return Err("symbol must not be empty".into());
    }
    if s.len() > 15
        || !s
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '.' || c == '-')
    {
        return Err(format!(
            "invalid symbol '{raw}': use a US-listed ticker like AAPL, BRK.B or SPY"
        ));
    }
    Ok(s)
}

fn parse_quote(v: &Value) -> Option<Quote> {
    let symbol = vs(v, "symbol")?.to_ascii_uppercase();
    let last = vf(v, "last_trade_price").unwrap_or(0.0);
    let ext = vf(v, "last_extended_hours_trade_price");
    let price = if last > 0.0 {
        last
    } else {
        ext.filter(|x| *x > 0.0)?
    };
    Some(Quote {
        symbol,
        price,
        bid: vf(v, "bid_price").unwrap_or(0.0),
        ask: vf(v, "ask_price").unwrap_or(0.0),
        previous_close: vf(v, "previous_close").unwrap_or(0.0),
        extended_hours_price: ext.filter(|x| *x > 0.0),
        updated_at: vs(v, "updated_at").unwrap_or_default(),
        venue_trade_time: vs(v, "venue_last_trade_time"),
        trading_halted: v
            .get("trading_halted")
            .and_then(|x| x.as_bool())
            .unwrap_or(false),
        has_traded: v
            .get("has_traded")
            .and_then(|x| x.as_bool())
            .unwrap_or(true),
    })
}

/// Batch quotes. Returns quotes in the requested order plus any missing symbols.
pub fn quotes(
    http: &HttpClient,
    base: &str,
    symbols: &[String],
) -> Result<(Vec<Quote>, Vec<String>), String> {
    if symbols.is_empty() {
        return Err("at least one symbol is required".into());
    }
    if symbols.len() > 25 {
        return Err("at most 25 symbols can be quoted at once".into());
    }
    let mut normalized = Vec::new();
    for s in symbols {
        let sym = normalize_symbol(s)?;
        if !normalized.contains(&sym) {
            normalized.push(sym);
        }
    }
    let joined = normalized
        .iter()
        .map(|s| urlencode(s))
        .collect::<Vec<_>>()
        .join(",");
    let url = format!("{base}/quotes/?symbols={joined}");
    let data = http.get_json(&url, QUOTE_TTL)?;
    let results = data
        .get("results")
        .and_then(|x| x.as_array())
        .cloned()
        .unwrap_or_default();
    let mut order: Vec<Quote> = Vec::new();
    for item in &results {
        if let Some(q) = parse_quote(item) {
            order.push(q);
        }
    }
    let found: HashSet<&str> = order.iter().map(|q| q.symbol.as_str()).collect();
    let missing: Vec<String> = normalized
        .iter()
        .filter(|s| !found.contains(s.as_str()))
        .cloned()
        .collect();
    if order.is_empty() {
        return Err(format!(
            "Robinhood returned no quote for: {}. Check the ticker (US-listed stocks/ETFs only).",
            missing.join(", ")
        ));
    }
    order.sort_by_key(|q| {
        normalized
            .iter()
            .position(|s| s == &q.symbol)
            .unwrap_or(usize::MAX)
    });
    Ok((order, missing))
}

pub fn quote(http: &HttpClient, base: &str, symbol: &str) -> Result<Quote, String> {
    let sym = normalize_symbol(symbol)?;
    let (mut qs, missing) = quotes(http, base, &[sym])?;
    if !missing.is_empty() || qs.is_empty() {
        return Err(format!(
            "Robinhood returned no quote for {}",
            missing.join(", ")
        ));
    }
    Ok(qs.remove(0))
}

/// Search Robinhood's instrument directory by symbol or company name.
pub fn instrument_search(
    http: &HttpClient,
    base: &str,
    query: &str,
    limit: usize,
) -> Result<Vec<Value>, String> {
    let q = query.trim();
    if q.is_empty() {
        return Err("query must not be empty".into());
    }
    let url = format!("{base}/instruments/?query={}", urlencode(q));
    let data = http.get_json(&url, SLOW_TTL)?;
    let results = data
        .get("results")
        .and_then(|x| x.as_array())
        .cloned()
        .unwrap_or_default();
    let mut out = Vec::new();
    for item in results.iter().take(limit) {
        let mut o = Map::new();
        for key in [
            "symbol",
            "name",
            "simple_name",
            "type",
            "state",
            "country",
            "list_date",
        ] {
            if let Some(s) = vs(item, key) {
                o.insert(key.into(), json!(s));
            }
        }
        if let Some(m) = item.get("market").and_then(|x| x.as_str()) {
            if let Some(ex) = m.trim_end_matches('/').rsplit('/').next() {
                o.insert("exchange".into(), json!(ex));
            }
        }
        for key in ["tradeable", "is_spac", "is_test"] {
            if let Some(b) = item.get(key).and_then(|x| x.as_bool()) {
                o.insert(key.into(), json!(b));
            }
        }
        for key in [
            "tradability",
            "fractional_tradability",
            "short_selling_tradability",
            "tradable_chain_id",
            "id",
        ] {
            if let Some(s) = vs(item, key) {
                o.insert(key.into(), json!(s));
            }
        }
        if !o.is_empty() {
            out.push(Value::Object(o));
        }
    }
    Ok(out)
}

/// S&P 500 top movers from Robinhood's public endpoints.
pub fn movers(
    http: &HttpClient,
    base: &str,
    direction: &str,
    limit: usize,
) -> Result<Vec<Value>, String> {
    let dir = match direction {
        "up" | "down" => direction,
        _ => return Err("direction must be 'up' or 'down'".into()),
    };
    let url = format!("{base}/midlands/movers/sp500/?direction={dir}");
    let data = http.get_json(&url, Duration::from_secs(20))?;
    let results = data
        .get("results")
        .and_then(|x| x.as_array())
        .cloned()
        .unwrap_or_default();
    let mut out = Vec::new();
    for item in results.iter().take(limit) {
        let movement = item.get("price_movement").cloned().unwrap_or(Value::Null);
        let mut o = Map::new();
        if let Some(s) = vs(item, "symbol") {
            o.insert("symbol".into(), json!(s));
        }
        for (key, vkey) in [
            ("price", "market_hours_last_price"),
            ("percent_change", "market_hours_last_movement_pct"),
        ] {
            if let Some(x) = vf(&movement, vkey) {
                o.insert(key.into(), json!(crate::util::round_to(x, 4)));
            }
        }
        if let Some(d) = vs(item, "description") {
            o.insert("description".into(), json!(truncate_chars(&d, 180)));
        }
        if let Some(s) = vs(item, "updated_at") {
            o.insert("updated_at".into(), json!(s));
        }
        if o.contains_key("symbol") {
            out.push(Value::Object(o));
        }
    }
    Ok(out)
}

/// Validate a Robinhood historicals interval/span pair.
pub fn validate_interval_span(interval: &str, span: &str) -> Result<(), String> {
    match interval {
        "day" | "week" | "month" => {}
        _ => return Err("interval must be one of: day, week, month".into()),
    }
    match span {
        "month" | "3month" | "year" | "5year" => {}
        _ => return Err("span must be one of: month, 3month, year, 5year".into()),
    }
    Ok(())
}

/// Daily/weekly/monthly OHLCV bars. `bounds=regular` excludes extended hours.
pub fn history(
    http: &HttpClient,
    base: &str,
    symbol: &str,
    interval: &str,
    span: &str,
) -> Result<Vec<Bar>, String> {
    validate_interval_span(interval, span)?;
    let sym = normalize_symbol(symbol)?;
    let url = format!(
        "{base}/marketdata/historicals/{sym}/?interval={interval}&span={span}&bounds=regular"
    );
    let data = http.get_json(&url, HISTORY_TTL)?;
    let rows = data
        .get("historicals")
        .and_then(|x| x.as_array())
        .cloned()
        .unwrap_or_default();
    let mut bars = Vec::new();
    for row in &rows {
        let (Some(open), Some(high), Some(low), Some(close)) = (
            vf(row, "open_price"),
            vf(row, "high_price"),
            vf(row, "low_price"),
            vf(row, "close_price"),
        ) else {
            continue;
        };
        let date = vs(row, "begins_at")
            .map(|s| s.chars().take(10).collect::<String>())
            .unwrap_or_default();
        if date.len() != 10 || close <= 0.0 {
            continue;
        }
        bars.push(Bar {
            date,
            open,
            high,
            low,
            close,
            volume: vf(row, "volume").unwrap_or(0.0),
        });
    }
    bars.sort_by(|a, b| a.date.cmp(&b.date));
    bars.dedup_by(|a, b| a.date == b.date);
    if bars.is_empty() {
        return Err(format!(
            "Robinhood returned no historical bars for {sym} ({interval}/{span}); the symbol may be delisted or unsupported"
        ));
    }
    Ok(bars)
}

/// Key fundamentals as published by Robinhood's public fundamentals endpoint.
pub fn fundamentals(http: &HttpClient, base: &str, symbol: &str) -> Result<Value, String> {
    let sym = normalize_symbol(symbol)?;
    let url = format!("{base}/fundamentals/{sym}/");
    let data = http.get_json(&url, SLOW_TTL)?;
    let mut o = Map::new();
    for key in [
        "market_date",
        "sector",
        "industry",
        "ceo",
        "headquarters_city",
        "headquarters_state",
        "year_founded",
    ] {
        if let Some(v) = data.get(key).and_then(|x| x.as_str()) {
            o.insert(key.into(), json!(v));
        }
    }
    for key in [
        "pe_ratio",
        "pb_ratio",
        "dividend_yield",
        "market_cap",
        "high_52_weeks",
        "low_52_weeks",
        "average_volume",
        "average_volume_30_days",
        "shares_outstanding",
        "float",
    ] {
        if let Some(v) = vf(&data, key) {
            o.insert(key.into(), json!(crate::util::clean(v)));
        }
    }
    if let Some(d) = vs(&data, "description") {
        o.insert("description".into(), json!(truncate_chars(&d, 300)));
    }
    Ok(Value::Object(o))
}

/// Expiration dates and metadata for a symbol's option chain.
pub fn option_expirations(http: &HttpClient, base: &str, symbol: &str) -> Result<Value, String> {
    let sym = normalize_symbol(symbol)?;
    let url = format!("{base}/options/chains/?underlying_symbol={sym}");
    let data = http.get_json(&url, SLOW_TTL)?;
    let chain = data
        .get("results")
        .and_then(|x| x.as_array())
        .and_then(|a| a.first())
        .cloned()
        .ok_or_else(|| format!("Robinhood returned no options chain for {sym}"))?;
    let dates = chain
        .get("expiration_dates")
        .and_then(|x| x.as_array())
        .cloned()
        .unwrap_or_default();
    Ok(json!({
        "symbol": vs(&chain, "symbol").unwrap_or(sym),
        "chain_id": vs(&chain, "id"),
        "expiration_dates": dates,
        "trade_value_multiplier": vf(&chain, "trade_value_multiplier"),
        "can_open_position": chain.get("can_open_position").and_then(|x| x.as_bool()),
        "note": "Expiration metadata only. Robinhood does not expose option quotes or Greeks on this public endpoint; use options_calculator for theoretical values and the official Robinhood Trading MCP for live quotes/orders."
    }))
}

fn origin_of(url: &str) -> String {
    match url.split_once("://") {
        Some((scheme, rest)) => format!("{scheme}://{}", rest.split('/').next().unwrap_or("")),
        None => url.to_string(),
    }
}

fn parse_resource_metadata_url(www_auth: &str, mcp_url: &str) -> String {
    const KEY: &str = "resource_metadata=\"";
    if let Some(start) = www_auth.find(KEY) {
        let rest = &www_auth[start + KEY.len()..];
        if let Some(end) = rest.find('"') {
            return rest[..end].to_string();
        }
    }
    let origin = origin_of(mcp_url);
    let path = mcp_url
        .strip_prefix(&origin)
        .unwrap_or("/mcp/trading")
        .trim_end_matches('/');
    format!("{origin}/.well-known/oauth-protected-resource{path}")
}

fn try_json_body(body: &str) -> Option<Value> {
    let trimmed = body.trim();
    if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
        return Some(v);
    }
    // Streamable HTTP MCP servers may answer with SSE frames: pick the JSON in `data:`.
    for line in trimmed.lines() {
        if let Some(data) = line.strip_prefix("data:") {
            if let Ok(v) = serde_json::from_str::<Value>(data.trim()) {
                return Some(v);
            }
        }
    }
    None
}

/// Probe the official Robinhood Trading MCP endpoint (OAuth metadata + auth
/// challenge). Never sends credentials and never places orders.
pub fn trading_status(http: &HttpClient, mcp_url: &str) -> Result<Value, String> {
    let initialize = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {"name": "investor-mcp", "version": env!("CARGO_PKG_VERSION")}
        }
    })
    .to_string();
    let resp = http.request(
        "POST",
        mcp_url,
        "application/json, text/event-stream",
        Some(&initialize),
        Some("application/json"),
    )?;
    let www = resp.headers.get("www-authenticate").cloned();
    let auth_required = resp.status == 401 || resp.status == 403;
    let mut warnings: Vec<String> = Vec::new();
    let mut protected_resource: Option<Value> = None;
    let mut resource_meta_url: Option<String> = None;
    let mut auth_meta_url: Option<String> = None;
    let mut auth_server: Option<Value> = None;

    if auth_required {
        let meta_url = parse_resource_metadata_url(www.as_deref().unwrap_or(""), mcp_url);
        resource_meta_url = Some(meta_url.clone());
        match http.request("GET", &meta_url, "application/json", None, None) {
            Ok(r) if (200..300).contains(&r.status) => {
                if let Some(v) = try_json_body(&r.body) {
                    protected_resource = Some(v.clone());
                } else {
                    warnings.push(format!(
                        "protected resource metadata at {meta_url} was not JSON"
                    ));
                }
            }
            Ok(r) => warnings.push(format!(
                "protected resource metadata request returned HTTP {}",
                r.status
            )),
            Err(e) => warnings.push(format!("protected resource metadata lookup failed: {e}")),
        }
        let servers = protected_resource
            .as_ref()
            .and_then(|m| m.get("authorization_servers"))
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default();
        if let Some(issuer) = servers.first().and_then(|x| x.as_str()) {
            let issuer_origin = origin_of(issuer);
            let issuer_path = issuer
                .strip_prefix(&issuer_origin)
                .unwrap_or("")
                .trim_end_matches('/');
            let candidates = vec![
                format!("{issuer_origin}/.well-known/oauth-authorization-server"),
                format!("{issuer_origin}/.well-known/oauth-authorization-server{issuer_path}"),
            ];
            for url in candidates {
                match http.request("GET", &url, "application/json", None, None) {
                    Ok(r) if (200..300).contains(&r.status) => {
                        if let Some(v) = try_json_body(&r.body) {
                            auth_meta_url = Some(url);
                            auth_server = Some(v);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            if auth_server.is_none() {
                warnings.push(format!(
                    "could not fetch authorization-server metadata for issuer {issuer}"
                ));
            }
        }
    }
    let initialize_result = if !auth_required {
        try_json_body(&resp.body)
            .and_then(|v| v.get("result").cloned())
            .unwrap_or(Value::Null)
    } else {
        Value::Null
    };
    let mut out = serde_json::Map::new();
    out.insert("endpoint".into(), json!(mcp_url));
    out.insert("reachable".into(), json!(true));
    out.insert("http_status".into(), json!(resp.status));
    out.insert("auth_required".into(), json!(auth_required));
    out.insert("www_authenticate".into(), json!(www));
    out.insert(
        "oauth".into(),
        json!({
            "protected_resource_metadata_url": resource_meta_url,
            "protected_resource": protected_resource,
            "authorization_server_metadata_url": auth_meta_url,
            "authorization_server": auth_server,
            "configured_flow": "OAuth 2.0 authorization code + PKCE (S256) with dynamic client registration; your MCP client handles the browser sign-in and tokens, never investor-mcp",
        }),
    );
    if !initialize_result.is_null() {
        out.insert("initialize_result".into(), initialize_result);
    }
    out.insert(
        "official_docs".into(),
        json!([
            "https://robinhood.com/us/en/support/articles/onboarding-an-external-agent/",
            "https://robinhood.com/us/en/support/articles/trading-with-your-agent/"
        ]),
    );
    out.insert(
        "connect_examples".into(),
        json!({
            "claude_code": format!("claude mcp add robinhood-trading --transport http {mcp_url}"),
            "claude_desktop": format!("Settings -> Connectors -> Add custom connector -> URL {mcp_url}"),
            "codex_or_other_clients": format!("Add a remote (HTTP) MCP server at {mcp_url} and finish OAuth in the browser when prompted."),
        }),
    );
    out.insert(
        "token_env_present".into(),
        json!(std::env::var("ROBINHOOD_MCP_TOKEN")
            .map(|v| !v.trim().is_empty())
            .unwrap_or(false)),
    );
    out.insert(
        "safety".into(),
        json!("Official Robinhood Trading MCP uses OAuth, and agents can only trade in the separately funded Agentic/MCP account. Keep human trade approvals enabled. This status probe is read-only; the dashboard trading panel can submit approval-gated equity orders through this endpoint when the AI Stock Manager switch is ON (see the Robinhood screen)."),
    );
    out.insert(
        "note".into(),
        json!("Use the official Robinhood Trading MCP in the same MCP client alongside investor-mcp: research and paper-trade here, then place any real order through Robinhood with explicit approval."),
    );
    if !warnings.is_empty() {
        out.insert("warnings".into(), json!(warnings));
    }
    Ok(Value::Object(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resource_metadata_url_comes_from_header_or_derived() {
        let h = r#"Bearer resource_metadata="https://agent.robinhood.com/.well-known/oauth-protected-resource/mcp/trading""#;
        assert_eq!(
            parse_resource_metadata_url(h, "https://agent.robinhood.com/mcp/trading"),
            "https://agent.robinhood.com/.well-known/oauth-protected-resource/mcp/trading"
        );
        assert_eq!(
            parse_resource_metadata_url("", "https://agent.robinhood.com/mcp/trading"),
            "https://agent.robinhood.com/.well-known/oauth-protected-resource/mcp/trading"
        );
        assert_eq!(
            parse_resource_metadata_url("", "https://example.com/custom/path/"),
            "https://example.com/.well-known/oauth-protected-resource/custom/path"
        );
    }

    #[test]
    fn parses_json_and_sse_initialize_bodies() {
        assert!(try_json_body(r#"{"jsonrpc":"2.0","id":1,"result":{}}"#).is_some());
        let sse =
            "event: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"ok\":true}}\n\n";
        assert_eq!(try_json_body(sse).unwrap()["result"]["ok"], true);
        assert!(try_json_body("<html>not json</html>").is_none());
    }

    #[test]
    fn symbol_normalization() {
        assert_eq!(normalize_symbol(" aapl ").unwrap(), "AAPL");
        assert_eq!(normalize_symbol("brk.b").unwrap(), "BRK.B");
        assert!(normalize_symbol("").is_err());
        assert!(normalize_symbol("AAPL; DROP").is_err());
    }

    #[test]
    fn parses_quote_with_fallbacks() {
        let v = json!({
            "symbol": "aapl",
            "last_trade_price": "0.0000",
            "last_extended_hours_trade_price": "123.45",
            "bid_price": "123.40", "ask_price": "123.50",
            "previous_close": "120.00", "updated_at": "2026-12-26T21:00:00Z"
        });
        let q = parse_quote(&v).unwrap();
        assert_eq!(q.symbol, "AAPL");
        assert_eq!(q.price, 123.45);
        assert!((q.change_pct() - 2.875).abs() < 1e-9);
    }

    #[test]
    fn rejects_bad_interval_span() {
        assert!(validate_interval_span("day", "year").is_ok());
        assert!(validate_interval_span("minute", "year").is_err());
        assert!(validate_interval_span("day", "10year").is_err());
    }
}
