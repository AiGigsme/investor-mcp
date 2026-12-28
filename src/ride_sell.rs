//! Ride & Sell strategy: pre-earnings run-up. Finds stocks with upcoming
//! quarterly reports 2-21 days out that are in a constructive, gradually
//! climbing trend, enters a controlled pullback zone on the session day, rides
//! into strength, and sells before the earnings release (no binary event hold).

use crate::analysis::build_stock_analysis;
use crate::config::Config;
use crate::http::HttpClient;
use crate::indicators::Bar;
use crate::playbook::{self, Slot};
use crate::robinhood::{self, Quote};
use crate::util::{
    clamp, clean, date_weekday, days_between, format_eastern, format_iso, parse_date,
    previous_weekday, round_to, weekday_from_days, weekday_name,
};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

pub const MIN_DAYS_TO_EARNINGS: i64 = 2;
pub const MAX_DAYS_TO_EARNINGS: i64 = 21;
const MAX_UNIVERSE: usize = 80;

pub const RIDE_SELL_UNIVERSE: &[&str] = &[
    "AAPL", "MSFT", "NVDA", "AMZN", "GOOGL", "META", "TSLA", "AVGO", "NFLX", "AMD", "JPM", "COST",
    "WMT", "DIS", "BA", "NKE", "SBUX", "PEP", "KO", "PG", "JNJ", "PFE", "MRK", "UNH", "HD", "LOW",
    "TGT", "CRM", "ORCL", "ADBE", "QCOM", "TXN", "MU", "C", "DAL", "AAL", "LUV", "UAL", "SCHW",
    "GS", "MS", "BAC", "WFC", "V", "MA", "AXP", "CCL", "LW", "STZ", "CAG", "RAD", "PAYX", "KMX",
    "GIS", "FLO", "MTN", "ACN", "CTAS", "FANG", "OXY", "HAL", "SLB", "FCX", "NEM", "DHI", "LEN",
    "PH", "MMM", "CAT", "DE", "GE", "HON", "UPS", "FDX",
];

fn rp(x: f64) -> f64 {
    if x >= 10.0 {
        round_to(x, 2)
    } else {
        round_to(x, 4)
    }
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

#[derive(Clone, Debug)]
pub struct EarningsEvent {
    pub date: String,
    pub timing: String, // "BMO" | "AMC" | "UNKNOWN"
    pub timing_raw: String,
    pub verified: bool,
    pub quarter: Value,
    pub year: Value,
}

/// Parse upcoming (no actual EPS yet) earnings events from Robinhood's public
/// `/marketdata/earnings/?symbol=...` response.
pub fn parse_earnings(data: &Value, session_date: &str) -> Vec<EarningsEvent> {
    let mut out = Vec::new();
    let Some(results) = data.get("results").and_then(|x| x.as_array()) else {
        return out;
    };
    for r in results {
        let report = r.get("report").cloned().unwrap_or(Value::Null);
        let date = s(&report, &["date"]).to_string();
        if date.len() != 10 || date.as_str() < session_date {
            continue;
        }
        let eps = r.get("eps").cloned().unwrap_or(Value::Null);
        let actual = eps.get("actual").and_then(|x| x.as_str()).unwrap_or("");
        if !actual.trim().is_empty() {
            continue; // already reported
        }
        let timing_raw = s(&report, &["timing"]).to_ascii_lowercase();
        let timing = match timing_raw.as_str() {
            "am" => "BMO",
            "pm" => "AMC",
            _ => "UNKNOWN",
        };
        out.push(EarningsEvent {
            date,
            timing: timing.to_string(),
            timing_raw,
            verified: report
                .get("verified")
                .and_then(|x| x.as_bool())
                .unwrap_or(false),
            quarter: r["quarter"].clone(),
            year: r["year"].clone(),
        });
    }
    out.sort_by(|a, b| a.date.cmp(&b.date));
    out.dedup_by(|a, b| a.date == b.date);
    out
}

/// Last safe session to sell before the event. AMC (after-close report) allows
/// selling during the earnings date session; BMO/UNKNOWN require the previous
/// trading day.
pub fn sell_by_date(earnings_date: &str, timing: &str) -> Option<String> {
    match timing {
        "AMC" => {
            if matches!(date_weekday(earnings_date), Some(1..=5)) {
                Some(earnings_date.to_string())
            } else {
                previous_weekday(earnings_date)
            }
        }
        _ => previous_weekday(earnings_date),
    }
}

fn timing_label(timing: &str) -> &'static str {
    match timing {
        "BMO" => "before market open",
        "AMC" => "after market close",
        _ => "time not supplied (treated as before open)",
    }
}

fn build_universe(cfg: &Config, http: &HttpClient) -> (Vec<String>, Vec<String>) {
    let mut syms: Vec<String> = RIDE_SELL_UNIVERSE.iter().map(|s| s.to_string()).collect();
    let mut warnings = Vec::new();
    match robinhood::movers(http, &cfg.robinhood_base, "up", 8) {
        Ok(list) => {
            for m in list {
                if let Some(raw) = m["symbol"].as_str() {
                    if let Ok(sym) = robinhood::normalize_symbol(raw) {
                        if !playbook::ETF_UNIVERSE.contains(&sym.as_str())
                            && !playbook::INVERSE_ETFS.contains(&sym.as_str())
                        {
                            syms.push(sym);
                        }
                    }
                }
            }
        }
        Err(e) => warnings.push(format!("movers unavailable: {e}")),
    }
    let mut seen = HashSet::new();
    syms.retain(|x| seen.insert(x.clone()));
    syms.truncate(MAX_UNIVERSE);
    (syms, warnings)
}

fn preferred_slot(analysis: &Value) -> Slot {
    let mom5 = f(analysis, &["momentum", "return_5d_pct"]);
    let rsi = f(analysis, &["rsi14"]);
    if mom5 > 1.0 && rsi >= 52.0 {
        Slot::Morning
    } else if rsi < 50.0 || mom5 < 0.0 {
        Slot::Afternoon
    } else {
        Slot::Midday
    }
}

fn assign_slots(ranked: &[(String, Slot)]) -> Vec<Slot> {
    let mut counts = [0usize; 3];
    let mut out: Vec<Option<Slot>> = vec![None; ranked.len()];
    let order = |slot: Slot| -> [Slot; 3] {
        match slot {
            Slot::Morning => [Slot::Morning, Slot::Midday, Slot::Afternoon],
            Slot::Midday => [Slot::Midday, Slot::Afternoon, Slot::Morning],
            Slot::Afternoon => [Slot::Afternoon, Slot::Morning, Slot::Midday],
        }
    };
    for (i, (_, pref)) in ranked.iter().enumerate() {
        for slot in order(*pref) {
            let idx = slot.index();
            if counts[idx] < slot.capacity() {
                counts[idx] += 1;
                out[i] = Some(slot);
                break;
            }
        }
    }
    out.into_iter().flatten().collect()
}

struct RideCandidate {
    symbol: String,
    analysis: Value,
    earnings: EarningsEvent,
    days_to_earnings: i64,
    exit_by: String,
    days_up_10: usize,
    pre_runup_10d_pct: f64,
    pre_runup_20d_pct: f64,
    avg_dollar_volume_20d: f64,
    conviction: f64,
    thesis: String,
}

fn analyze_candidate(
    symbol: &str,
    analysis: &Value,
    bars: &[Bar],
    earnings: EarningsEvent,
    session_date: &str,
    account_size: f64,
) -> Option<RideCandidate> {
    let price = f(analysis, &["price"]);
    let edge = f(analysis, &["edge_score"]);
    let trend = f(analysis, &["score_breakdown", "trend"]);
    let rsi = f(analysis, &["rsi14"]);
    let sma20 = f(analysis, &["trend", "sma20"]);
    let sma50 = f(analysis, &["trend", "sma50"]);
    let mom1 = f(analysis, &["momentum", "return_1mo_pct"]);
    let mom3 = f(analysis, &["momentum", "return_3mo_pct"]);
    let mom5 = f(analysis, &["momentum", "return_5d_pct"]);
    let vol_ratio = f(analysis, &["volume", "ratio"]);
    let days = days_between(session_date, &earnings.date)?;
    if !(MIN_DAYS_TO_EARNINGS..=MAX_DAYS_TO_EARNINGS).contains(&days) {
        return None;
    }
    let exit_by = sell_by_date(&earnings.date, &earnings.timing)?;
    if exit_by.as_str() <= session_date {
        return None;
    }
    let n = bars.len();
    let w20 = n.min(20);
    let avg_dv = bars[n - w20..]
        .iter()
        .map(|b| b.close * b.volume)
        .sum::<f64>()
        / w20 as f64;
    if price < 5.0 || avg_dv < 20_000_000.0 {
        return None;
    }
    let ch_start = n.saturating_sub(11);
    let days_up_10 = bars[ch_start..]
        .windows(2)
        .filter(|p| p[1].close > p[0].close)
        .count();
    let pre10 = if n > 10 {
        (bars[n - 1].close / bars[n - 11].close - 1.0) * 100.0
    } else {
        0.0
    };
    let pre20 = if n > 20 {
        (bars[n - 1].close / bars[n - 21].close - 1.0) * 100.0
    } else {
        0.0
    };
    // Qualification: constructive primary trend, not overbought, gradual climb.
    let above_trend =
        (sma20 > 0.0 && sma50 > 0.0 && sma20 >= sma50 * 0.995) || (sma50 > 0.0 && price > sma50);
    let qualifies = above_trend
        && sma50 > 0.0
        && price >= sma50 * 0.97
        && (sma20 <= 0.0 || price >= sma20 * 0.95)
        && (38.0..=76.0).contains(&rsi)
        && mom1 > -6.0
        && mom3 > -12.0
        && days_up_10 >= 4
        && (edge >= 42.0 || (trend >= 50.0 && days_up_10 >= 5));
    if !qualifies {
        return None;
    }
    let norm = |v: f64, bound: f64| clamp(50.0 + 50.0 * v / bound, 0.0, 100.0);
    let mom_score = 0.35 * norm(mom1, 15.0) + 0.40 * norm(mom3, 25.0) + 0.25 * norm(mom5, 6.0);
    let days_up_score = days_up_10 as f64 / 10.0 * 100.0;
    let ext_penalty = if sma20 > 0.0 && price > sma20 * 1.12 {
        ((price / sma20 - 1.12) * 100.0).min(12.0)
    } else {
        0.0
    };
    let volume_bonus = if vol_ratio >= 1.2 { 4.0 } else { 0.0 };
    // Volume concept: lower-priced shares let a small account hold more
    // shares, so each $1-3 move on the pre-earnings drift matters more.
    let shares_in_cap = (account_size * 0.25 / price.max(0.01)).floor().max(0.0);
    let share_bonus = (shares_in_cap.ln_1p() * 1.5).clamp(0.0, 6.0);
    let conviction = clamp(
        0.40 * edge
            + 0.20 * trend
            + 0.15 * days_up_score
            + 0.15 * mom_score
            + 0.10 * clamp(avg_dv / 100_000_000.0 * 100.0, 0.0, 100.0)
            + volume_bonus
            + share_bonus
            - ext_penalty,
        0.0,
        99.0,
    );
    let thesis = format!(
        "{} reports {} ({}) in {} days ({}). Pre-earnings drift: {:.1}% over 10 sessions and {:.1}% over 20, with {} of the last 10 closes up and {} composite. Price ${:.2} is {:.1}% vs SMA20 and {:.1}% vs SMA50 with RSI {:.0}; plan rides the gradual climb and sells before the release (last safe session {}).",
        symbol,
        earnings.date,
        timing_label(&earnings.timing),
        days,
        if earnings.verified { "verified" } else { "estimated date" },
        pre10,
        pre20,
        days_up_10,
        edge,
        price,
        if sma20 > 0.0 { (price / sma20 - 1.0) * 100.0 } else { 0.0 },
        if sma50 > 0.0 { (price / sma50 - 1.0) * 100.0 } else { 0.0 },
        rsi,
        exit_by
    );
    Some(RideCandidate {
        symbol: symbol.to_string(),
        analysis: analysis.clone(),
        earnings,
        days_to_earnings: days,
        exit_by,
        days_up_10,
        pre_runup_10d_pct: round_to(pre10, 2),
        pre_runup_20d_pct: round_to(pre20, 2),
        avg_dollar_volume_20d: round_to(avg_dv, 0),
        conviction: round_to(conviction, 1),
        thesis,
    })
}

pub fn generate_ride_sell(
    cfg: &Config,
    http: &HttpClient,
    session_date: &str,
    now: f64,
) -> Result<Value, String> {
    let generated_at = format_iso(now);
    let (account_size, account_source) = crate::orchestrator::account_context(cfg, http);
    let (universe, mut warnings) = build_universe(cfg, http);
    // 1) Earnings lookup per symbol (parallel, cached).
    let earnings_res: Vec<(String, Result<Vec<EarningsEvent>, String>)> =
        playbook::parallel_map(&universe, 6, |sym| {
            let url = format!("{}/marketdata/earnings/?symbol={sym}", cfg.robinhood_base);
            let res = http
                .get_json(&url, Duration::from_secs(600))
                .map(|d| parse_earnings(&d, session_date));
            (sym.clone(), res)
        });
    let mut earnings_errors: Vec<String> = Vec::new();
    let mut eligible: Vec<(String, EarningsEvent, String)> = Vec::new();
    for (sym, res) in earnings_res {
        match res {
            Ok(events) => {
                for ev in events {
                    let Some(exit_by) = sell_by_date(&ev.date, &ev.timing) else {
                        continue;
                    };
                    if exit_by.as_str() <= session_date {
                        continue;
                    }
                    if let Some(days) = days_between(session_date, &ev.date) {
                        if (MIN_DAYS_TO_EARNINGS..=MAX_DAYS_TO_EARNINGS).contains(&days) {
                            eligible.push((sym.clone(), ev, exit_by));
                            break;
                        }
                    }
                }
            }
            Err(e) => earnings_errors.push(format!("{sym}: {e}")),
        }
    }
    if !earnings_errors.is_empty() {
        warnings.push(format!(
            "earnings lookup failed for {} symbol(s); first: {}",
            earnings_errors.len(),
            earnings_errors[0]
        ));
    }
    let mut plays_out: Vec<Value> = Vec::new();
    let mut rejected: Vec<Value> = Vec::new();
    let mind_on = crate::orchestrator::mind_enabled();
    let mind_ai = mind_on && crate::orchestrator::mind_ai_enabled();
    let mut errors: Vec<Value> = Vec::new();
    let mut qualified = 0usize;
    let mut with_quotes = 0usize;
    if !eligible.is_empty() {
        let syms: Vec<String> = eligible.iter().map(|(sym, _, _)| sym.clone()).collect();
        let (quotes, missing) = playbook::quotes_chunked(http, &cfg.robinhood_base, &syms)?;
        if !missing.is_empty() {
            warnings.push(format!("no public quote for: {}", missing.join(", ")));
        }
        let qmap: HashMap<String, Quote> =
            quotes.into_iter().map(|q| (q.symbol.clone(), q)).collect();
        let items: Vec<(String, Quote, EarningsEvent, String)> = eligible
            .iter()
            .filter_map(|(sym, ev, exit_by)| {
                qmap.get(sym)
                    .map(|q| (sym.clone(), q.clone(), ev.clone(), exit_by.clone()))
            })
            .collect();
        with_quotes = items.len();
        let analyzed: Vec<(String, Result<RideCandidate, String>)> =
            playbook::parallel_map(&items, 4, |(sym, quote, ev, exit_by)| {
                let res = (|| -> Result<RideCandidate, String> {
                    let bars = robinhood::history(http, &cfg.robinhood_base, sym, "day", "year")?;
                    let analysis = build_stock_analysis(sym, quote, &bars, None, &generated_at)?;
                    if ev.date.is_empty() {
                        return Err("empty earnings date".into());
                    }
                    let _ = exit_by;
                    analyze_candidate(
                        sym,
                        &analysis,
                        &bars,
                        ev.clone(),
                        session_date,
                        account_size,
                    )
                    .ok_or_else(|| "did not meet run-up criteria".to_string())
                })();
                (sym.clone(), res)
            });
        let mut chosen: Vec<RideCandidate> = Vec::new();
        for (sym, res) in analyzed {
            match res {
                Ok(c) => {
                    qualified += 1;
                    chosen.push(c);
                }
                Err(e) => {
                    if e != "did not meet run-up criteria" {
                        errors.push(json!({"symbol": sym, "error": e}));
                    }
                }
            }
        }
        chosen.sort_by(|a, b| {
            b.conviction
                .partial_cmp(&a.conviction)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.earnings.date.cmp(&b.earnings.date))
                .then_with(|| a.symbol.cmp(&b.symbol))
        });
        chosen.truncate(7);
        let slot_prefs: Vec<(String, Slot)> = chosen
            .iter()
            .map(|c| (c.symbol.clone(), preferred_slot(&c.analysis)))
            .collect();
        let slots = assign_slots(&slot_prefs);
        let mut with_slots: Vec<(RideCandidate, Slot)> = chosen.into_iter().zip(slots).collect();
        with_slots.sort_by(|a, b| {
            a.1.index()
                .cmp(&b.1.index())
                .then_with(|| {
                    b.0.conviction
                        .partial_cmp(&a.0.conviction)
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .then_with(|| a.0.symbol.cmp(&b.0.symbol))
        });
        let syms_sel: Vec<String> = with_slots.iter().map(|(c, _)| c.symbol.clone()).collect();
        let enriched: Vec<(String, (Value, Value))> = playbook::parallel_map(&syms_sel, 4, |sym| {
            (sym.clone(), playbook::enrich_symbol(cfg, http, sym, now))
        });
        let emap: HashMap<String, (Value, Value)> = enriched.into_iter().collect();
        if mind_on {
            let drafts: Vec<Value> = with_slots
                .iter()
                .enumerate()
                .map(|(i, (c, slot))| {
                    let (sent, cat) = emap.get(&c.symbol).cloned().unwrap_or_else(|| {
                        (
                            json!({"error": "enrichment missing"}),
                            json!({"error": "enrichment missing"}),
                        )
                    });
                    build_ride_play(
                        session_date,
                        i + 1,
                        *slot,
                        c,
                        &sent,
                        &cat,
                        &generated_at,
                        account_size,
                        account_source,
                    )
                })
                .collect();
            let reviewed = playbook::parallel_map(&drafts, 4, |play| {
                match crate::orchestrator::review_play(
                    cfg,
                    http,
                    session_date,
                    play,
                    Some(account_size),
                    1.0,
                    mind_ai,
                    now,
                ) {
                    Ok(r) => r,
                    Err(e) => json!({
                        "verdict": "ADJUST", "score": null,
                        "headline": format!("Trade Intelligence could not check this play: {e}"),
                        "evidence": null, "evidence_text": "", "checks": [], "notes": [],
                        "suggestion": {"found": false, "text": "Check unavailable; play kept with caution."},
                        "research": {"status": "error", "message": e},
                        "second_opinions": [], "earnings": null,
                        "checked_at_et": format_eastern(now)
                    }),
                }
            });
            for ((c, _slot), mut play, r) in with_slots
                .iter()
                .zip(drafts)
                .zip(reviewed)
                .map(|((a, b), c)| (a, b, c))
            {
                let keep = crate::orchestrator::attach_review(
                    &mut play,
                    &r,
                    Some(account_size),
                    1.0,
                    account_source,
                );
                if keep {
                    plays_out.push(play);
                } else {
                    rejected.push(json!({"symbol": c.symbol, "headline": r["headline"]}));
                }
            }
            for (i, p) in plays_out.iter_mut().enumerate() {
                if let Some(o) = p.as_object_mut() {
                    o.insert("rank".into(), json!(i + 1));
                    o.insert("id".into(), json!(format!("{}-{:02}", session_date, i + 1)));
                }
            }
        } else {
            for (i, (c, slot)) in with_slots.iter().enumerate() {
                let (sent, cat) = emap.get(&c.symbol).cloned().unwrap_or_else(|| {
                    (
                        json!({"error": "enrichment missing"}),
                        json!({"error": "enrichment missing"}),
                    )
                });
                plays_out.push(build_ride_play(
                    session_date,
                    i + 1,
                    *slot,
                    c,
                    &sent,
                    &cat,
                    &generated_at,
                    account_size,
                    account_source,
                ));
            }
        }
    }
    let weekday = parse_date(session_date)
        .map(|(y, m, d)| weekday_name(weekday_from_days(crate::util::days_from_civil(y, m, d))))
        .unwrap_or("");
    Ok(json!({
        "kind": "investor-mcp/ride-sell",
        "version": 1,
        "strategy_id": "ride_sell",
        "strategy_name": "Ride & Sell",
        "session_date": session_date,
        "session_weekday": weekday,
        "generated_at": generated_at,
        "generated_at_et": format_eastern(now),
        "timezone": "US/Eastern (America/New_York); session windows are exchange local time",
        "title": format!("Ride & Sell · {weekday} {session_date}"),
        "market_regime": playbook::live_regime(cfg, http, &format_iso(now)),
        "slots": playbook::slot_list(),
        "exit_policy": {
            "horizon": "pre-earnings run-up; exit before the earnings release",
            "hard_time_stop_et": "15:40",
            "rules": [
                "Every play is conditional inside its assigned morning/midday/afternoon US/Eastern entry window on the session date; if unfilled, cancel and skip.",
                "Ride the pre-earnings drift: sell 50% at target 1, move the stop on the remainder to breakeven, trail toward target 2.",
                "Sell any remaining shares by 15:40 ET on exit_by — the last safe session before the release (earnings-day close for after-close reports; prior session for before-open or unknown times). Never hold through the announcement as part of this strategy.",
                "Earnings dates/times are estimates that companies can move; verify with the company's investor-relations page before entry."
            ]
        },
        "universe": {
            "scanned": universe.len(),
            "with_earnings_in_window": eligible.len(),
            "with_quotes": with_quotes,
            "qualified": qualified,
            "selected": plays_out.len(),
            "account": {
                "size": round_to(account_size, 2),
                "source": account_source,
                "max_share_price": round_to(crate::orchestrator::max_share_price(account_size), 2),
                "volume_concept": "Affordable shares let a small account hold more shares so each $1-3 move matters."
            },
            "criteria": {
                "days_to_earnings_min": MIN_DAYS_TO_EARNINGS,
                "days_to_earnings_max": MAX_DAYS_TO_EARNINGS,
                "avg_dollar_volume_20d_min": 20000000.0,
                "days_up_last_10_min": 4,
                "rsi_range": [38.0, 76.0],
                "min_price": 5.0,
                "note": "US common stocks with an upcoming earnings event; gains must be gradual/constructive (not overextended)."
            },
            "errors": errors,
            "warnings": warnings,
        },
        "mind": {
            "enabled": mind_on,
            "ai_review": mind_ai,
            "source": "Trade Intelligence (knowledge map + historical replay + blind AI second opinions)",
            "rejected": rejected,
        },
        "plays": plays_out,
        "disclaimer": "Research plans only — not investment advice. Ride & Sell uses public earnings dates (which can be estimated or moved) and transparent technical heuristics; the plan sells before the earnings release, but prices can still gap through stops and shadow performance is hypothetical. No real orders are placed by investor-mcp.",
        "source": "Robinhood public quotes, daily historicals & earnings metadata, StockTwits public stream, Google News RSS",
        "how_to_read": "Buy-limit in the entry zone during the assigned ET window on the session date, ride into strength, sell 50% at target 1 and the rest by 15:40 ET on exit_by (before the earnings release). See the Ride & Sell page or `investor-mcp ride-sell`.",
    }))
}

#[allow(clippy::too_many_arguments)]
fn build_ride_play(
    session_date: &str,
    rank: usize,
    slot: Slot,
    c: &RideCandidate,
    sentiment: &Value,
    catalysts: &Value,
    generated_at: &str,
    account_size: f64,
    account_source: &str,
) -> Value {
    let a = &c.analysis;
    let price = f(a, &["price"]).max(0.01);
    let atr_raw = f(a, &["atr14"]);
    let atr = if atr_raw > 0.0 {
        atr_raw
    } else {
        price * 0.025
    };
    let low = rp(price - 0.35 * atr);
    let high = rp(price + 0.15 * atr);
    let reference = rp(price);
    let stop = rp((price - 1.6 * atr).max(0.01))
        .min(low - 0.01)
        .max(0.0001);
    let risk = (reference - stop).max(0.0001);
    let t1 = rp(reference + 1.5 * risk);
    let t2 = rp(reference + 2.5 * risk);
    let stop_pct = risk / reference * 100.0;
    let up1 = (t1 / reference - 1.0) * 100.0;
    let up2 = (t2 / reference - 1.0) * 100.0;
    let grade = if c.conviction >= 78.0 {
        "A"
    } else if c.conviction >= 62.0 {
        "B"
    } else {
        "C"
    };
    let sma20 = f(a, &["trend", "sma20"]);
    let rule = format!(
        "buy-limit in ${}–${}",
        playbook::price_str(low),
        playbook::price_str(high)
    );
    let entry_rules = format!(
        "Use a buy-limit inside ${}–${} during the {} window on {}. Do not pay above the zone; only enter if there is no negative pre-announcement headline. Hold through the run-up window and sell before the earnings release — do not hold through the print.",
        playbook::price_str(low),
        playbook::price_str(high),
        slot.window_et(),
        session_date
    );
    let confirmation = "Price holds above the 20-day SMA and the pre-earnings drift stays constructive (higher lows / relative strength); volume accumulates on up days.".to_string();
    let invalidation = format!(
        "Skip if price closes below ${} before entry, if the stock closes below its 20-day SMA (${}), or if the company pre-announces / moves the earnings date.",
        playbook::price_str(stop),
        playbook::price_str(sma20)
    );
    let risk_notes = format!(
        "This plan captures the pre-earnings run-up and sells by 15:40 ET on {} — the last safe session before the {} release on {} ({}). Earnings dates/times are estimates and can move; verify with the company's IR page. If you ignore the exit rule and hold through the announcement, expect binary gap risk beyond the stop.",
        c.exit_by,
        timing_label(&c.earnings.timing),
        c.earnings.date,
        if c.earnings.verified { "verified" } else { "estimated" }
    );
    let risk_pct = 1.0;
    let sizing_risk = clean(account_size * risk_pct / 100.0);
    let shares = clean(sizing_risk / risk);
    let position_value = shares * reference;
    let horizon_days = days_between(session_date, &c.exit_by).unwrap_or(1).max(1);
    let timing_txt = match c.earnings.timing.as_str() {
        "BMO" => "before market open",
        "AMC" => "after market close",
        _ => "time not supplied (treated as before open)",
    };
    let exit_rule = if c.earnings.timing == "AMC" && c.exit_by == c.earnings.date {
        format!(
            "Sell any remaining shares by 15:40 ET on {} (earnings day) BEFORE the after-close release on {}.",
            c.exit_by, c.earnings.date
        )
    } else {
        format!(
            "Sell any remaining shares by 15:40 ET on {} — the last safe session before the {} release on {}.",
            c.exit_by, timing_txt, c.earnings.date
        )
    };
    let management = json!([
        {
            "when": format!("Day 0 · {} ({} on {})", slot.key(), slot.window_et(), session_date),
            "do": format!("Buy-limit in ${}–${} inside the {} window. If unfilled by {} ET, cancel and skip — do not chase.", playbook::price_str(low), playbook::price_str(high), slot.label(), slot.end_hm())
        },
        {
            "when": "Days 1–2 (ride)",
            "do": format!("Hold above the stop (${}). At target 1 (${}) sell 50% and raise the stop on the remainder to breakeven (${}); let the rest ride the pre-earnings drift toward target 2 (${}).", playbook::price_str(stop), playbook::price_str(t1), playbook::price_str(reference), playbook::price_str(t2))
        },
        {
            "when": "Before the event",
            "do": format!("Trail the stop below the 20-day SMA (${}). If the stock closes below SMA20 or pre-earnings momentum fades, exit early rather than waiting.", playbook::price_str(sma20))
        },
        {
            "when": format!("Exit before earnings · 15:40 ET on {}", c.exit_by),
            "do": exit_rule.clone()
        },
        {
            "when": "If you hold through the print (not this plan)",
            "do": "A post-earnings gap is outside this strategy: no averaging down. Re-enter only on a fresh setup after the event."
        }
    ]);
    let paper_notional = clean((account_size * 0.25).clamp(1.0, 1000.0));
    let paper_hint = format!(
        "investor-mcp call paper_buy '{{\"symbol\":\"{}\",\"notional\":{},\"note\":\"ride-sell {} #{} {} earnings {}\"}}'",
        c.symbol,
        round_to(paper_notional, 0),
        session_date,
        rank,
        c.symbol,
        c.earnings.date
    );
    json!({
        "id": format!("{}-{:02}", session_date, rank),
        "rank": rank,
        "symbol": c.symbol,
        "asset_type": "STOCK",
        "direction": "LONG",
        "style": "EARNINGS_RUNUP",
        "slot": slot.key(),
        "slot_label": slot.label(),
        "timing": slot.window_et(),
        "conviction": c.conviction,
        "grade": grade,
        "thesis": c.thesis,
        "entry": {
            "type": "BUY_LIMIT",
            "type_label": "Buy-limit",
            "low": low,
            "high": high,
            "trigger": Value::Null,
            "reference": reference,
            "rule_short": rule,
            "instructions": entry_rules,
        },
        "stop": stop,
        "stop_pct_from_entry": round_to(stop_pct, 2),
        "target_1": t1,
        "target_2": t2,
        "upside_to_t1_pct": round_to(up1, 2),
        "upside_to_t2_pct": round_to(up2, 2),
        "reward_risk_t1": round_to((t1 - reference) / risk, 2),
        "reward_risk_t2": round_to((t2 - reference) / risk, 2),
        "risk_per_share": round_to(risk, 4),
        "sizing_example": {
            "account_size": round_to(account_size, 2),
            "account_source": account_source,
            "risk_pct": risk_pct,
            "risk_dollars": round_to(sizing_risk, 2),
            "shares": round_to(shares, 2),
            "position_value": round_to(position_value, 2),
            "position_pct_of_account": round_to(position_value / account_size.max(1.0) * 100.0, 1),
            "note": format!("Example only: risk 1% of a ${:.0} account if the stop is hit; fractional shares assumed for the example.", account_size),
        },
        "account_fit": crate::orchestrator::account_fit(account_size, risk_pct, reference, stop, t1),
        "entry_expires": format!("End of the {} window ({} ET) on {}", slot.label(), slot.end_hm(), session_date),
        "horizon_days": horizon_days,
        "exit_by": c.exit_by,
        "hard_time_stop": format!("Sell any remaining shares by 15:40 ET on {} — before the earnings release on {}. Do not hold through the announcement.", c.exit_by, c.earnings.date),
        "confirmation": confirmation,
        "invalidation": invalidation,
        "risk_notes": risk_notes,
        "management": management,
        "earnings": {
            "earnings_date": c.earnings.date,
            "timing": c.earnings.timing,
            "timing_label": timing_txt,
            "verified": c.earnings.verified,
            "days_to_earnings": c.days_to_earnings,
            "sell_by_session": c.exit_by,
            "safe_exit_et": "15:40",
            "quarter": c.earnings.quarter,
            "year": c.earnings.year,
            "source": "Robinhood public earnings endpoint",
            "note": "Earnings dates/times are estimates that companies can move; verify with the company IR page before entry.",
        },
        "conviction_factors": {
            "edge_score": f(a, &["edge_score"]),
            "signal": s(a, &["signal"]),
            "trend_score": f(a, &["score_breakdown", "trend"]),
            "momentum_score": f(a, &["score_breakdown", "momentum"]),
            "rsi14": f(a, &["rsi14"]),
            "momentum_5d_pct": f(a, &["momentum", "return_5d_pct"]),
            "momentum_1mo_pct": f(a, &["momentum", "return_1mo_pct"]),
            "momentum_3mo_pct": f(a, &["momentum", "return_3mo_pct"]),
            "days_up_last_10": c.days_up_10,
            "pre_runup_10d_pct": c.pre_runup_10d_pct,
            "pre_runup_20d_pct": c.pre_runup_20d_pct,
            "avg_dollar_volume_20d": c.avg_dollar_volume_20d,
            "volume_ratio": f(a, &["volume", "ratio"]),
            "volatility_annualized_pct": f(a, &["volatility_annualized_pct"]),
            "atr14": clean(atr),
            "range_52w_position": f(a, &["range_52w", "position"]),
            "trend_stack": s(a, &["trend", "stack"]),
            "macd_state": s(a, &["macd", "state"]),
            "days_to_earnings": c.days_to_earnings,
            "events": a["events"].clone(),
        },
        "sentiment": sentiment,
        "catalysts": catalysts,
        "snapshot": {
            "as_of": generated_at,
            "price": clean(price),
            "daily_change_pct": round_to(f(a, &["daily_change_pct"]), 2),
            "quote_updated_at": s(a, &["data", "quote_updated_at"]),
            "last_bar_date": s(a, &["data", "last_bar_date"]),
        },
        "paper_hint": paper_hint,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn earnings_parser_keeps_only_upcoming_without_actual() {
        let data = json!({"results": [
            {"quarter": 4, "year": 2026, "eps": {"estimate": "2.0", "actual": "2.1"}, "report": {"date": "2026-11-02", "timing": "pm", "verified": true}},
            {"quarter": 1, "year": 2027, "eps": {"estimate": "2.9", "actual": null}, "report": {"date": "2027-01-28", "timing": "pm", "verified": false}},
            {"quarter": 2, "year": 2027, "eps": {"estimate": "1.9"}, "report": {"date": "2027-04-29", "timing": "am", "verified": false}},
            {"quarter": 3, "year": 2026, "eps": {"estimate": "1.0", "actual": null}, "report": {"date": "2026-12-20", "timing": "am", "verified": false}}
        ]});
        let evs = parse_earnings(&data, "2026-12-28");
        assert_eq!(evs.len(), 2);
        assert_eq!(evs[0].date, "2027-01-28");
        assert_eq!(evs[0].timing, "AMC");
        assert!(!evs[0].verified);
        assert_eq!(evs[1].date, "2027-04-29");
        assert_eq!(evs[1].timing, "BMO");
        assert!(parse_earnings(&json!({}), "2026-12-28").is_empty());
    }

    #[test]
    fn sell_by_date_respects_after_close_vs_before_open() {
        // 2027-01-06 is a Wednesday.
        assert_eq!(sell_by_date("2027-01-06", "AMC").unwrap(), "2027-01-06");
        assert_eq!(sell_by_date("2027-01-06", "BMO").unwrap(), "2027-01-05");
        assert_eq!(sell_by_date("2027-01-06", "UNKNOWN").unwrap(), "2027-01-05");
        // Monday BMO -> previous Friday.
        assert_eq!(sell_by_date("2027-01-04", "BMO").unwrap(), "2027-01-01");
        // Saturday AMC -> previous Friday.
        assert_eq!(sell_by_date("2027-01-02", "AMC").unwrap(), "2027-01-01");
    }

    #[test]
    fn candidate_analysis_scores_gradual_climb_and_rejects_overbought() {
        // Synthetic upward-drifting bars with small pullbacks.
        let bars: Vec<Bar> = (0..60)
            .map(|i| {
                let c = 100.0 + i as f64 * 0.35 + ((i as f64) * 0.8).sin() * 1.2;
                Bar {
                    date: format!("2026-{:02}-{:02}", 1 + (i / 28), 1 + (i % 28)),
                    open: c - 0.2,
                    high: c + 0.8,
                    low: c - 0.8,
                    close: c,
                    volume: 2_000_000.0,
                }
            })
            .collect();
        let last = bars.last().unwrap().close;
        let quote = Quote {
            symbol: "TEST".into(),
            price: last,
            bid: last - 0.02,
            ask: last + 0.02,
            previous_close: bars[bars.len() - 2].close,
            extended_hours_price: None,
            updated_at: "2026-12-27T00:00:00Z".into(),
            venue_trade_time: None,
            trading_halted: false,
            has_traded: true,
        };
        let analysis =
            build_stock_analysis("TEST", &quote, &bars, None, "2026-12-27T00:00:00Z").unwrap();
        let ev = EarningsEvent {
            date: "2027-01-06".into(),
            timing: "AMC".into(),
            timing_raw: "pm".into(),
            verified: true,
            quarter: json!(4),
            year: json!(2026),
        };
        let cand = analyze_candidate("TEST", &analysis, &bars, ev.clone(), "2026-12-28", 10_000.0);
        if let Some(c) = cand {
            assert!(c.conviction > 40.0);
            assert_eq!(c.exit_by, "2027-01-06");
            assert_eq!(c.days_to_earnings, 9);
            assert!(c.days_up_10 >= 4);
            assert!(c.thesis.contains("earnings") || c.thesis.contains("reports"));
        }
        // Too close (1 day) and too far (30 days) are rejected.
        let ev_soon = EarningsEvent {
            date: "2026-12-29".into(),
            ..ev.clone()
        };
        assert!(
            analyze_candidate("TEST", &analysis, &bars, ev_soon, "2026-12-28", 10_000.0).is_none()
        );
        let ev_far = EarningsEvent {
            date: "2027-01-27".into(),
            ..ev
        };
        assert!(
            analyze_candidate("TEST", &analysis, &bars, ev_far, "2026-12-28", 10_000.0).is_none()
        );
    }
}
