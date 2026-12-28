//! Prediction-market clients (Polymarket Gamma/CLOB, Kalshi) and heuristic
//! edge scoring adapted from the publicly readable scoring logic of
//! polyedgescanner.com.
//!
//! IMPORTANT: these scores are momentum/liquidity/uncertainty heuristics in
//! [0, 100]. They are not estimated probabilities and do not establish that a
//! market is mispriced.

use crate::http::HttpClient;
use crate::util::{as_f64, clamp, format_iso, round_to, truncate_chars, urlencode, vf, vs};
use serde_json::{json, Map, Value};
use std::time::Duration;

fn parse_price_array(v: Option<&Value>) -> Option<Vec<f64>> {
    let v = v?;
    let parsed: Value = match v {
        Value::String(s) => serde_json::from_str(s).ok()?,
        Value::Array(_) => v.clone(),
        _ => return None,
    };
    let arr = parsed.as_array()?;
    let mut out = Vec::with_capacity(arr.len());
    for x in arr {
        out.push(as_f64(x)?);
    }
    Some(out)
}

fn parse_string_array(v: Option<&Value>) -> Option<Vec<String>> {
    let v = v?;
    let parsed: Value = match v {
        Value::String(s) => serde_json::from_str(s).ok()?,
        Value::Array(_) => v.clone(),
        _ => return None,
    };
    Some(
        parsed
            .as_array()?
            .iter()
            .map(|x| x.as_str().unwrap_or_default().to_string())
            .collect(),
    )
}

fn uncertainty(h: f64) -> f64 {
    if !(0.05..=0.95).contains(&h) {
        0.0
    } else if h < 0.15 {
        (h - 0.05) / 0.10 * 0.5
    } else if h > 0.85 {
        (0.95 - h) / 0.10 * 0.5
    } else {
        1.0 - (h - 0.5).abs() * 1.4
    }
}

fn hours_until(ts: Option<f64>, now: f64) -> Option<f64> {
    ts.map(|t| (t - now) / 3600.0)
}

fn time_factor_poly(hours: Option<f64>, w: f64) -> f64 {
    match hours {
        None => 1.0,
        Some(h) if h < 24.0 && w < 0.5 => 0.2,
        Some(h) if h < 24.0 => 0.7,
        Some(h) if h < 72.0 => 0.85,
        _ => 1.0,
    }
}

fn time_factor_kalshi(hours: Option<f64>, w: f64) -> f64 {
    match hours {
        None => 1.0,
        Some(h) if h < 24.0 && w < 0.5 => 0.1,
        Some(h) if h < 24.0 => 0.7,
        Some(h) if h < 72.0 && w > 0.5 => 0.9,
        Some(h) if h < 72.0 => 0.5,
        _ => 1.0,
    }
}

fn score_sort(v: &Value) -> f64 {
    let edge = v["edge_score"].as_f64().unwrap_or(0.0);
    let liq = v["breakdown"]["liquidity_score"].as_f64().unwrap_or(0.0);
    edge * (1.0 + liq * 0.3)
}

/// Score one Polymarket Gamma market using a faithful port of `gb` from the
/// polyedgescanner.com front-end bundle.
pub fn score_polymarket(market: &Value, now: f64) -> Option<Value> {
    let prices = parse_price_array(market.get("outcomePrices"))?;
    if prices.len() < 2 {
        return None;
    }
    let yes = prices[0];
    let no = prices[1];
    if !(yes.is_finite() && no.is_finite()) || yes <= 0.0 || no <= 0.0 {
        return None;
    }
    let yes = clamp(yes, 0.0, 1.0);
    let no = clamp(no, 0.0, 1.0);
    let vol24 = vf(market, "volume24hr").unwrap_or(0.0).max(0.0);
    let liq = vf(market, "liquidity").unwrap_or(0.0).max(0.0);
    let total_vol = vf(market, "volumeNum")
        .or_else(|| vf(market, "volume"))
        .unwrap_or(0.0)
        .max(0.0);
    let end_ts = vs(market, "endDate")
        .or_else(|| vs(market, "endDateIso"))
        .and_then(|s| crate::util::parse_iso_unix(&s));
    let hours = hours_until(end_ts, now);
    let h = yes.min(no);
    let (best_side, best_price) = if yes <= no { ("YES", yes) } else { ("NO", no) };
    let upside = if best_price > 0.0 {
        (1.0 - best_price) / best_price
    } else {
        0.0
    };
    let w = uncertainty(h);
    let k = time_factor_poly(hours, w);
    let vol_momentum = if total_vol > 0.0 {
        vol24 / total_vol
    } else {
        0.0
    };
    let liq_score = if liq > 50_000.0 {
        1.0
    } else if liq > 10_000.0 {
        0.7
    } else if liq > 1_000.0 {
        0.4
    } else {
        0.1
    };
    let vol_score = if vol24 > 50_000.0 {
        1.0
    } else if vol24 > 10_000.0 {
        0.7
    } else if vol24 > 1_000.0 {
        0.4
    } else {
        0.1
    };
    let raw = w * 35.0
        + clamp(upside, 0.0, 4.0) * 8.0
        + clamp(vol_momentum * 100.0, 0.0, 15.0)
        + liq_score * 12.0
        + vol_score * 10.0
        + if w > 0.5 && vol_momentum > 0.05 {
            10.0
        } else {
            0.0
        }
        + if liq > 100_000.0 && vol24 > 20_000.0 {
            10.0
        } else {
            0.0
        };
    let edge = round_to(clamp((raw * k).round(), 0.0, 100.0), 1);
    let signal = if edge >= 70.0 {
        "STRONG"
    } else if edge >= 50.0 {
        "MODERATE"
    } else if edge >= 30.0 {
        "WEAK"
    } else {
        "NOISE"
    };
    let risk = if liq > 50_000.0 && vol24 > 5_000.0 {
        "LOW"
    } else if liq > 10_000.0 && vol24 > 1_000.0 {
        "MED"
    } else {
        "HIGH"
    };
    let slug = vs(market, "slug").unwrap_or_default();
    let question = vs(market, "question").unwrap_or_else(|| "(untitled market)".into());
    let mut o = Map::new();
    o.insert("question".into(), json!(question));
    o.insert("slug".into(), json!(slug));
    o.insert(
        "url".into(),
        json!(format!("https://polymarket.com/event/{slug}")),
    );
    o.insert("market_id".into(), json!(vs(market, "id")));
    o.insert("condition_id".into(), json!(vs(market, "conditionId")));
    o.insert("yes_price".into(), json!(round_to(yes, 4)));
    o.insert("no_price".into(), json!(round_to(no, 4)));
    o.insert("best_side".into(), json!(best_side));
    o.insert("best_price".into(), json!(round_to(best_price, 4)));
    o.insert("max_return_pct".into(), json!(round_to(upside * 100.0, 1)));
    o.insert("edge_score".into(), json!(edge));
    o.insert("signal".into(), json!(signal));
    o.insert("risk".into(), json!(risk));
    o.insert("liquidity_usd".into(), json!(round_to(liq, 2)));
    o.insert("volume_24h_usd".into(), json!(round_to(vol24, 2)));
    o.insert("total_volume_usd".into(), json!(round_to(total_vol, 2)));
    o.insert(
        "hours_to_end".into(),
        hours.map(|h| json!(round_to(h, 1))).unwrap_or(Value::Null),
    );
    o.insert("end_date".into(), json!(vs(market, "endDate")));
    o.insert(
        "breakdown".into(),
        json!({
            "uncertainty": round_to(w, 3),
            "upside_multiple": round_to(upside, 3),
            "volume_momentum": round_to(vol_momentum, 4),
            "liquidity_score": liq_score,
            "volume_score": vol_score,
            "time_factor": k,
        }),
    );
    Some(Value::Object(o))
}

fn kalshi_money(market: &Value, dollars_key: &str, cents_key: &str) -> f64 {
    if let Some(x) = vf(market, dollars_key) {
        x
    } else {
        vf(market, cents_key).map(|c| c / 100.0).unwrap_or(0.0)
    }
}

fn kalshi_fp(market: &Value, fp_key: &str, legacy_key: &str) -> f64 {
    vf(market, fp_key)
        .or_else(|| vf(market, legacy_key))
        .unwrap_or(0.0)
}

/// Score one Kalshi market using a port of `yb` from the
/// polyedgescanner.com front-end bundle, supporting both the newer
/// `*_dollars`/`*_fp` fields and the older cent-based fields.
pub fn score_kalshi(market: &Value, event: Option<&Value>, now: f64) -> Option<Value> {
    let status = vs(market, "status").unwrap_or_else(|| "active".into());
    if status != "active" && status != "open" {
        return None;
    }
    let yes_bid = kalshi_money(market, "yes_bid_dollars", "yes_bid");
    let yes_ask = kalshi_money(market, "yes_ask_dollars", "yes_ask");
    let vol24 = kalshi_fp(market, "volume_24h_fp", "volume_24h").max(0.0);
    let open_interest = kalshi_fp(market, "open_interest_fp", "open_interest").max(0.0);
    let total_vol = kalshi_fp(market, "volume_fp", "volume").max(0.0);
    let last_price = kalshi_money(market, "last_price_dollars", "last_price");
    let previous_price = kalshi_money(market, "previous_price_dollars", "previous_price");
    if vol24 <= 0.0 && open_interest <= 0.0 {
        return None;
    }
    let has_quote = yes_bid > 0.0 && yes_ask > 0.0 && yes_ask >= yes_bid;
    let spread = if has_quote { yes_ask - yes_bid } else { 0.0 };
    let mid = if has_quote {
        (yes_bid + yes_ask) / 2.0
    } else {
        last_price
    };
    if !(0.03..=0.97).contains(&mid) {
        return None;
    }
    let h = mid.min(1.0 - mid);
    let (best_side, best_price) = if mid <= 0.5 { ("YES", h) } else { ("NO", h) };
    let upside = if best_price > 0.0 {
        (1.0 - best_price) / best_price
    } else {
        0.0
    };
    let w = uncertainty(h);
    let vol_score = if vol24 > 5_000.0 {
        1.0
    } else if vol24 > 1_000.0 {
        0.7
    } else if vol24 > 200.0 {
        0.45
    } else if vol24 > 0.0 {
        0.2
    } else {
        0.0
    };
    let liq_score = if open_interest > 5_000.0 {
        1.0
    } else if open_interest > 1_000.0 {
        0.7
    } else if open_interest > 200.0 {
        0.45
    } else {
        0.15
    };
    let spread_penalty = clamp(spread / 0.1, 0.0, 1.0) * 8.0;
    let quote_bonus = if has_quote { 5.0 } else { 0.0 };
    let move_ratio = if previous_price > 0.0 {
        ((last_price - previous_price) / previous_price).abs()
    } else {
        0.0
    };
    let move_score = clamp(move_ratio / 0.1, 0.0, 1.0) * 10.0;
    let close_ts = vs(market, "close_time").and_then(|s| crate::util::parse_iso_unix(&s));
    let hours = hours_until(close_ts, now);
    let k = time_factor_kalshi(hours, w);
    let raw = w * 30.0
        + clamp(upside, 0.0, 4.0) * 8.0
        + vol_score * 15.0
        + liq_score * 12.0
        + quote_bonus
        + move_score
        - spread_penalty;
    let edge = round_to(clamp((raw * k).round(), 0.0, 100.0), 1);
    let signal = if edge >= 65.0 {
        "STRONG"
    } else if edge >= 45.0 {
        "MODERATE"
    } else if edge >= 25.0 {
        "WEAK"
    } else {
        "NOISE"
    };
    let risk = if vol24 > 500.0 && open_interest > 500.0 {
        "LOW"
    } else if vol24 > 50.0 {
        "MED"
    } else {
        "HIGH"
    };
    let ticker = vs(market, "ticker").unwrap_or_default();
    let event_ticker = vs(market, "event_ticker").unwrap_or_default();
    let title = vs(market, "title")
        .or_else(|| event.and_then(|e| vs(e, "title")))
        .unwrap_or_else(|| ticker.clone());
    let event_title = event.and_then(|e| vs(e, "title"));
    let category = event.and_then(|e| vs(e, "category"));
    let mut o = Map::new();
    o.insert("ticker".into(), json!(ticker));
    o.insert("event_ticker".into(), json!(event_ticker));
    o.insert("title".into(), json!(truncate_chars(&title, 240)));
    o.insert(
        "event_title".into(),
        event_title
            .map(|t| json!(truncate_chars(&t, 200)))
            .unwrap_or(Value::Null),
    );
    o.insert(
        "category".into(),
        category.map(|c| json!(c)).unwrap_or(Value::Null),
    );
    o.insert(
        "url".into(),
        json!(format!("https://kalshi.com/markets/{ticker}")),
    );
    o.insert("yes_price".into(), json!(round_to(mid, 4)));
    o.insert("no_price".into(), json!(round_to(1.0 - mid, 4)));
    o.insert(
        "yes_bid".into(),
        if has_quote {
            json!(round_to(yes_bid, 4))
        } else {
            Value::Null
        },
    );
    o.insert(
        "yes_ask".into(),
        if has_quote {
            json!(round_to(yes_ask, 4))
        } else {
            Value::Null
        },
    );
    o.insert("best_side".into(), json!(best_side));
    o.insert("best_price".into(), json!(round_to(best_price, 4)));
    o.insert("max_return_pct".into(), json!(round_to(upside * 100.0, 1)));
    o.insert("edge_score".into(), json!(edge));
    o.insert("signal".into(), json!(signal));
    o.insert("risk".into(), json!(risk));
    o.insert("volume_24h".into(), json!(round_to(vol24, 2)));
    o.insert("open_interest".into(), json!(round_to(open_interest, 2)));
    o.insert("total_volume".into(), json!(round_to(total_vol, 2)));
    o.insert(
        "hours_to_close".into(),
        hours.map(|h| json!(round_to(h, 1))).unwrap_or(Value::Null),
    );
    o.insert("close_time".into(), json!(vs(market, "close_time")));
    o.insert(
        "breakdown".into(),
        json!({
            "uncertainty": round_to(w, 3),
            "upside_multiple": round_to(upside, 3),
            "vol_score": vol_score,
            "liquidity_score": liq_score,
            "spread_penalty": round_to(spread_penalty, 5),
            "quote_bonus": quote_bonus,
            "move_score": round_to(move_score, 5),
            "time_factor": k,
            "spread": round_to(spread, 4),
        }),
    );
    Some(Value::Object(o))
}

/// Fetch active Polymarket markets and rank them by the heuristic edge score.
pub fn polymarket_scan(
    http: &HttpClient,
    gamma_base: &str,
    fetch_limit: usize,
    top: usize,
    min_edge: f64,
    query: Option<&str>,
    now: f64,
) -> Result<Value, String> {
    // Gamma caps `limit` at 100, so page through offsets up to `fetch_limit`.
    let mut markets: Vec<Value> = Vec::new();
    let mut offset = 0usize;
    let mut pages = 0usize;
    while markets.len() < fetch_limit && pages < 6 {
        let page_size = (fetch_limit - markets.len()).min(100);
        let url = format!(
            "{gamma_base}/markets?limit={page_size}&offset={offset}&active=true&closed=false&archived=false&order=volume24hr&ascending=false"
        );
        let data = http.get_json(&url, Duration::from_secs(30))?;
        let page = data
            .as_array()
            .ok_or_else(|| "Polymarket Gamma API returned an unexpected payload".to_string())?;
        if page.is_empty() {
            break;
        }
        let got = page.len();
        markets.extend(page.iter().cloned());
        offset += got;
        pages += 1;
        if got < page_size {
            break;
        }
    }
    let q = query.map(|s| s.to_lowercase());
    let mut picks: Vec<Value> = Vec::new();
    for m in &markets {
        let Some(score) = score_polymarket(m, now) else {
            continue;
        };
        if score["edge_score"].as_f64().unwrap_or(0.0) < min_edge {
            continue;
        }
        if let Some(q) = &q {
            let hay = format!(
                "{} {}",
                score["question"].as_str().unwrap_or(""),
                score["slug"].as_str().unwrap_or("")
            )
            .to_lowercase();
            if !hay.contains(q.as_str()) {
                continue;
            }
        }
        picks.push(score);
    }
    picks.sort_by(|a, b| {
        score_sort(b)
            .partial_cmp(&score_sort(a))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let qualifying = picks.len();
    picks.truncate(top);
    Ok(json!({
        "source": "Polymarket Gamma API",
        "as_of": format_iso(now),
        "markets_fetched": markets.len(),
        "pages_fetched": pages,
        "qualifying_markets": qualifying,
        "returned": picks.len(),
        "min_edge": min_edge,
        "query": query,
        "picks": picks,
        "scoring": "Heuristic edge score (0-100) combining uncertainty, payout multiple, volume momentum, liquidity, volume tiers and time-to-resolution. Ported from polyedgescanner.com's public scoring heuristic.",
        "note": "A high edge score means the market is liquid and active with a wide potential payout relative to its price - it is NOT a probability estimate that the market is mispriced. Verify the resolution rules and news yourself. Not investment advice.",
    }))
}

/// Fetch Kalshi open events with nested markets and rank them by the heuristic.
pub fn kalshi_scan(
    http: &HttpClient,
    base: &str,
    pages: usize,
    top: usize,
    min_edge: f64,
    query: Option<&str>,
    now: f64,
) -> Result<Value, String> {
    let q = query.map(|s| s.to_lowercase());
    let mut picks: Vec<Value> = Vec::new();
    let mut markets_seen = 0usize;
    let mut events_seen = 0usize;
    let mut cursor: Option<String> = None;
    for _ in 0..pages.max(1) {
        let url = match &cursor {
            Some(c) => format!(
                "{base}/trade-api/v2/events?status=open&with_nested_markets=true&limit=200&cursor={}",
                urlencode(c)
            ),
            None => format!("{base}/trade-api/v2/events?status=open&with_nested_markets=true&limit=200"),
        };
        let data = http.get_json(&url, Duration::from_secs(30))?;
        let events = data
            .get("events")
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default();
        if events.is_empty() {
            break;
        }
        events_seen += events.len();
        for e in &events {
            let markets = e
                .get("markets")
                .and_then(|x| x.as_array())
                .cloned()
                .unwrap_or_default();
            for m in &markets {
                markets_seen += 1;
                let Some(score) = score_kalshi(m, Some(e), now) else {
                    continue;
                };
                if score["edge_score"].as_f64().unwrap_or(0.0) < min_edge {
                    continue;
                }
                if let Some(q) = &q {
                    let hay = format!(
                        "{} {} {} {}",
                        score["title"].as_str().unwrap_or(""),
                        score["event_title"].as_str().unwrap_or(""),
                        score["ticker"].as_str().unwrap_or(""),
                        score["category"].as_str().unwrap_or("")
                    )
                    .to_lowercase();
                    if !hay.contains(q.as_str()) {
                        continue;
                    }
                }
                picks.push(score);
            }
        }
        cursor = vs(&data, "cursor").filter(|c| !c.is_empty());
        if cursor.is_none() {
            break;
        }
    }
    picks.sort_by(|a, b| {
        score_sort(b)
            .partial_cmp(&score_sort(a))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let qualifying = picks.len();
    picks.truncate(top);
    Ok(json!({
        "source": "Kalshi public trade API",
        "as_of": format_iso(now),
        "events_fetched": events_seen,
        "markets_fetched": markets_seen,
        "qualifying_markets": qualifying,
        "returned": picks.len(),
        "min_edge": min_edge,
        "query": query,
        "picks": picks,
        "scoring": "Heuristic edge score (0-100) combining uncertainty, payout multiple, volume tier, open-interest tier, quoted spread, recent price move and time-to-close. Ported from polyedgescanner.com's public scoring heuristic.",
        "note": "A high edge score is a momentum/liquidity screen, NOT a probability edge or proof of mispricing. Sports parlays and long-dated markets can dominate results; check resolution rules and fees. Not investment advice.",
    }))
}

/// Polymarket CLOB order book for a token id or a market slug/outcome.
pub fn polymarket_orderbook(
    http: &HttpClient,
    gamma_base: &str,
    clob_base: &str,
    token_id: Option<&str>,
    slug: Option<&str>,
    outcome: Option<&str>,
) -> Result<Value, String> {
    let (token, resolved_question, resolved_slug, resolved_outcome) = match (token_id, slug) {
        (Some(t), _) if !t.trim().is_empty() => (
            t.trim().to_string(),
            None,
            None,
            outcome.map(|o| o.to_string()),
        ),
        (_, Some(s)) if !s.trim().is_empty() => {
            let url = format!("{gamma_base}/markets?slug={}", urlencode(s.trim()));
            let data = http.get_json(&url, Duration::from_secs(20))?;
            let market = data
                .as_array()
                .and_then(|a| a.first())
                .cloned()
                .or_else(|| {
                    data.get("markets")
                        .and_then(|a| a.as_array())
                        .and_then(|a| a.first())
                        .cloned()
                })
                .ok_or_else(|| format!("no Polymarket market found for slug '{s}'"))?;
            let tokens = parse_string_array(market.get("clobTokenIds"))
                .ok_or_else(|| "market has no clobTokenIds".to_string())?;
            let outcomes = parse_string_array(market.get("outcomes")).unwrap_or_default();
            let wanted = outcome.unwrap_or("YES").to_ascii_uppercase();
            let idx = outcomes
                .iter()
                .position(|o| o.eq_ignore_ascii_case(&wanted))
                .or_else(|| {
                    if wanted == "YES" {
                        Some(0)
                    } else if wanted == "NO" {
                        Some(1)
                    } else {
                        None
                    }
                })
                .ok_or_else(|| {
                    "outcome must be YES or NO (or match one of the market outcomes)".to_string()
                })?;
            let token = tokens
                .get(idx)
                .cloned()
                .ok_or_else(|| "outcome index missing from clobTokenIds".to_string())?;
            (
                token,
                vs(&market, "question"),
                vs(&market, "slug"),
                outcomes.get(idx).cloned().or(Some(wanted)),
            )
        }
        _ => return Err("provide either token_id or slug".into()),
    };

    let url = format!("{clob_base}/book?token_id={}", urlencode(&token));
    let book = http.get_json(&url, Duration::from_secs(10))?;

    let parse_levels = |key: &str, descending: bool| -> Vec<(f64, f64)> {
        let mut levels: Vec<(f64, f64)> = book
            .get(key)
            .and_then(|x| x.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|lvl| {
                        let price = vf(lvl, "price")?;
                        let size = vf(lvl, "size")?;
                        if price > 0.0 && size > 0.0 {
                            Some((price, size))
                        } else {
                            None
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        levels.sort_by(|a, b| {
            if descending {
                b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal)
            } else {
                a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal)
            }
        });
        levels
    };
    let bids = parse_levels("bids", true);
    let asks = parse_levels("asks", false);
    let best_bid = bids.first().map(|x| x.0);
    let best_ask = asks.first().map(|x| x.0);
    let spread = match (best_bid, best_ask) {
        (Some(b), Some(a)) => Some(a - b),
        _ => None,
    };
    let midpoint = match (best_bid, best_ask) {
        (Some(b), Some(a)) => Some((a + b) / 2.0),
        _ => None,
    };
    let bid_depth: f64 = bids.iter().take(10).map(|x| x.1).sum();
    let ask_depth: f64 = asks.iter().take(10).map(|x| x.1).sum();
    let total_depth = bid_depth + ask_depth;
    let imbalance = if total_depth > 0.0 {
        Some(bid_depth / total_depth)
    } else {
        None
    };
    let level_json = |levels: &[(f64, f64)]| -> Vec<Value> {
        levels
            .iter()
            .take(10)
            .map(|(p, s)| json!({"price": round_to(*p, 4), "size": round_to(*s, 2)}))
            .collect()
    };
    let mut o = Map::new();
    o.insert("token_id".into(), json!(token));
    if let Some(q) = resolved_question {
        o.insert("question".into(), json!(q));
    }
    if let Some(s) = resolved_slug {
        o.insert("slug".into(), json!(s));
        o.insert(
            "url".into(),
            json!(format!("https://polymarket.com/event/{s}")),
        );
    }
    if let Some(oc) = resolved_outcome {
        o.insert("outcome".into(), json!(oc));
    }
    o.insert(
        "best_bid".into(),
        best_bid
            .map(|x| json!(round_to(x, 4)))
            .unwrap_or(Value::Null),
    );
    o.insert(
        "best_ask".into(),
        best_ask
            .map(|x| json!(round_to(x, 4)))
            .unwrap_or(Value::Null),
    );
    o.insert(
        "spread".into(),
        spread.map(|x| json!(round_to(x, 4))).unwrap_or(Value::Null),
    );
    o.insert(
        "midpoint".into(),
        midpoint
            .map(|x| json!(round_to(x, 4)))
            .unwrap_or(Value::Null),
    );
    o.insert("top10_bid_depth".into(), json!(round_to(bid_depth, 2)));
    o.insert("top10_ask_depth".into(), json!(round_to(ask_depth, 2)));
    o.insert(
        "book_imbalance_bid_share".into(),
        imbalance
            .map(|x| json!(round_to(x, 3)))
            .unwrap_or(Value::Null),
    );
    o.insert("bids".into(), json!(level_json(&bids)));
    o.insert("asks".into(), json!(level_json(&asks)));
    o.insert(
        "last_trade_price".into(),
        vf(&book, "last_trade_price")
            .map(|x| json!(round_to(x, 4)))
            .unwrap_or(Value::Null),
    );
    o.insert("tick_size".into(), json!(vf(&book, "tick_size")));
    o.insert("min_order_size".into(), json!(vf(&book, "min_order_size")));
    o.insert("source".into(), json!("Polymarket CLOB"));
    o.insert(
        "note".into(),
        json!("Order-book snapshot; sizes are shares. Imbalance is top-10 bid depth / (bid + ask depth)."),
    );
    Ok(Value::Object(o))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: f64 = 1_800_000_000.0;

    #[test]
    fn parses_string_encoded_arrays() {
        let a = json!("[\"0.45\", \"0.55\"]");
        assert_eq!(parse_price_array(Some(&a)).unwrap(), vec![0.45, 0.55]);
        let b = json!("[\"123\", \"456\"]");
        assert_eq!(parse_string_array(Some(&b)).unwrap(), vec!["123", "456"]);
        assert!(parse_price_array(Some(&json!("oops"))).is_none());
    }

    #[test]
    fn polymarket_score_matches_hand_calculation() {
        let m = json!({
            "id": "1", "question": "Test market?", "slug": "test-market",
            "conditionId": "0xabc",
            "outcomePrices": "[\"0.45\", \"0.55\"]",
            "volume24hr": 50000, "liquidity": "60000", "volumeNum": 100000,
            "endDate": "2030-01-01T00:00:00Z"
        });
        let s = score_polymarket(&m, NOW).unwrap();
        assert_eq!(s["best_side"], "YES");
        assert_eq!(s["signal"], "STRONG");
        assert_eq!(s["risk"], "LOW");
        let edge = s["edge_score"].as_f64().unwrap();
        // w=.93 -> 32.55; b=1.2222 -> 9.7778; S=0.5 -> 15; liqScore=1 -> 12; volScore=0.7 (50k is not >50k) -> 7;
        // momentum bonus +10; extra liquidity bonus 0 => 86.33 -> 86.
        assert!((edge - 86.3).abs() < 0.6, "edge={edge}");
        assert_eq!(s["breakdown"]["liquidity_score"], 1.0);
        assert_eq!(s["breakdown"]["volume_score"], 0.7);
        assert!((s["max_return_pct"].as_f64().unwrap() - 122.2).abs() < 0.1);
        assert_eq!(s["url"], "https://polymarket.com/event/test-market");
    }

    #[test]
    fn polymarket_time_decay_and_degenerate_markets() {
        let mut m = json!({
            "question": "Ends soon", "slug": "soon",
            "outcomePrices": "[\"0.45\", \"0.55\"]",
            "volume24hr": 50000, "liquidity": "60000", "volumeNum": 100000,
            "endDate": "2027-01-15T02:00:00Z"
        });
        let now = crate::util::parse_iso_unix("2027-01-15T00:00:00Z").unwrap();
        let fast = score_polymarket(&m, now).unwrap();
        assert_eq!(fast["breakdown"]["time_factor"], 0.7);
        m["outcomePrices"] = json!("[\"0.0\", \"1.0\"]");
        assert!(score_polymarket(&m, NOW).is_none());
    }

    #[test]
    fn kalshi_score_dollars_fields_and_legacy_fields() {
        let m = json!({
            "ticker": "TEST-1", "event_ticker": "TEST", "title": "Will it happen?",
            "status": "active",
            "yes_bid_dollars": "0.4000", "yes_ask_dollars": "0.4400",
            "last_price_dollars": "0.4200", "previous_price_dollars": "0.4000",
            "volume_24h_fp": "6000.00", "open_interest_fp": "7000.00", "volume_fp": "50000.00",
            "close_time": "2030-01-01T00:00:00Z"
        });
        let ev = json!({"title": "Test event", "category": "Economics"});
        let s = score_kalshi(&m, Some(&ev), NOW).unwrap();
        let edge = s["edge_score"].as_f64().unwrap();
        assert!((edge - 71.0).abs() < 0.6, "edge={edge}");
        assert_eq!(s["signal"], "STRONG");
        assert_eq!(s["risk"], "LOW");
        assert_eq!(s["yes_price"], 0.42);
        assert_eq!(s["category"], "Economics");
        // Legacy cents-based payload produces the same score.
        let legacy = json!({
            "ticker": "TEST-1", "title": "Will it happen?", "status": "open",
            "yes_bid": 40, "yes_ask": 44, "last_price": 42, "previous_price": 40,
            "volume_24h": 6000, "open_interest": 7000, "volume": 50000,
            "close_time": "2030-01-01T00:00:00Z"
        });
        let s2 = score_kalshi(&legacy, None, NOW).unwrap();
        assert!((s2["edge_score"].as_f64().unwrap() - edge).abs() < 1e-9);
        // Dead markets are skipped.
        let dead = json!({"status": "active", "yes_bid_dollars": "0.4", "yes_ask_dollars": "0.44", "volume_24h_fp": "0", "open_interest_fp": "0"});
        assert!(score_kalshi(&dead, None, NOW).is_none());
    }

    #[test]
    fn kalshi_time_factor_differs_for_late_resolution() {
        let m = json!({
            "ticker": "T", "status": "active",
            "yes_bid_dollars": "0.4000", "yes_ask_dollars": "0.4400",
            "last_price_dollars": "0.4200", "previous_price_dollars": "0.40",
            "volume_24h_fp": "6000", "open_interest_fp": "7000",
            "close_time": "2027-01-15T12:00:00Z"
        });
        // 36 hours to close with w > 0.5 -> time factor 0.9
        let now = crate::util::parse_iso_unix("2027-01-14T00:00:00Z").unwrap();
        let s = score_kalshi(&m, None, now).unwrap();
        assert_eq!(s["breakdown"]["time_factor"], 0.9);
        let _ = truncate_chars("abcdef", 3);
    }
}
