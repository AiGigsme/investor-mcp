//! Daily Mover strategy: high-dollar-range, liquid stocks with repeated $1-4+
//! daily swings, traded as same-session dip / breakout plays that exit before
//! the close (no overnight hold). Long-only, heuristic research plans.

use crate::analysis::build_stock_analysis;
use crate::config::Config;
use crate::http::HttpClient;
use crate::indicators::Bar;
use crate::playbook::{self, Slot};
use crate::robinhood::{self, Quote};
use crate::util::{
    clamp, clean, date_add_days, format_eastern, format_iso, parse_date, round_to,
    weekday_from_days, weekday_name,
};
use serde_json::{json, Value};
use std::collections::HashSet;

/// Liquid, active US stocks (plus Robinhood movers and StockTwits trending) to
/// screen for $1–4+ daily dollar ranges. ETFs are excluded (use 7 Plays for ETFs).
pub const MOVER_UNIVERSE: &[&str] = &[
    "TSLA", "NVDA", "AMD", "AVGO", "NFLX", "AAPL", "MSFT", "AMZN", "GOOGL", "META", "COIN", "MSTR",
    "PLTR", "SOFI", "HOOD", "RIOT", "MARA", "SMCI", "UBER", "SHOP", "SNOW", "CRM", "ORCL", "INTC",
    "QCOM", "MU", "BA", "DIS", "BAC", "WFC", "C", "GS", "SCHW", "XOM", "CVX", "OXY", "LLY", "UNH",
    "PFE", "MRVL", "ARM", "APP", "NOW", "ANET", "PANW", "GE", "CAT", "DE", "JPM", "COST", "F",
    "GM", "RIVN", "LCID", "NIO", "BABA", "TSM", "PDD", "WMT", "KO", "PEP", "MCD", "NKE", "SBUX",
    "TGT", "HD", "LOW",
];
/// Must exceed `MOVER_UNIVERSE`, or live movers and trending names never fit.
const MAX_UNIVERSE: usize = 100;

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

#[derive(Clone, Copy, Debug)]
struct MoverStats {
    avg_range_20d: f64,
    days_ge_1: usize,
    days_ge_2: usize,
    days_ge_4: usize,
    avg_dollar_volume_20d: f64,
    avg_abs_change_20d: f64,
    prev_high: f64,
}

fn mover_stats(bars: &[Bar]) -> MoverStats {
    let n = bars.len();
    let w = n.min(20);
    let window = &bars[n - w..];
    let avg_range = window
        .iter()
        .map(|b| (b.high - b.low).max(0.0))
        .sum::<f64>()
        / w as f64;
    let days_ge_1 = window.iter().filter(|b| b.high - b.low >= 1.0).count();
    let days_ge_2 = window.iter().filter(|b| b.high - b.low >= 2.0).count();
    let days_ge_4 = window.iter().filter(|b| b.high - b.low >= 4.0).count();
    let adv = window.iter().map(|b| b.close * b.volume).sum::<f64>() / w as f64;
    let ch_start = n.saturating_sub(21);
    let changes: Vec<f64> = bars[ch_start..]
        .windows(2)
        .map(|p| (p[1].close - p[0].close).abs())
        .collect();
    let avg_abs_change = if changes.is_empty() {
        0.0
    } else {
        changes.iter().sum::<f64>() / changes.len() as f64
    };
    MoverStats {
        avg_range_20d: avg_range,
        days_ge_1,
        days_ge_2,
        days_ge_4,
        avg_dollar_volume_20d: adv,
        avg_abs_change_20d: avg_abs_change,
        prev_high: bars[n - 1].high,
    }
}

fn build_universe(cfg: &Config, http: &HttpClient) -> (Vec<String>, Vec<String>) {
    let mut syms: Vec<String> = MOVER_UNIVERSE.iter().map(|s| s.to_string()).collect();
    let mut warnings: Vec<String> = Vec::new();
    for dir in ["up", "down"] {
        match robinhood::movers(http, &cfg.robinhood_base, dir, 8) {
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
            Err(e) => warnings.push(format!("movers ({dir}) unavailable: {e}")),
        }
    }
    match crate::sentiment::stocktwits_trending(http, &cfg.stocktwits_base, 10) {
        Ok(list) => {
            for item in list {
                if let Some(raw) = item["symbol"].as_str() {
                    if let Ok(sym) = robinhood::normalize_symbol(raw) {
                        if !sym.contains('.')
                            && !playbook::ETF_UNIVERSE.contains(&sym.as_str())
                            && !playbook::INVERSE_ETFS.contains(&sym.as_str())
                        {
                            syms.push(sym);
                        }
                    }
                }
            }
        }
        Err(e) => warnings.push(format!("StockTwits trending unavailable: {e}")),
    }
    let mut seen = HashSet::new();
    syms.retain(|x| seen.insert(x.clone()));
    syms.truncate(MAX_UNIVERSE);
    (syms, warnings)
}

fn preferred_slot(style: &str) -> Slot {
    match style {
        "BREAKOUT_POP" => Slot::Morning,
        "DIP_BUY" => Slot::Midday,
        _ => Slot::Afternoon,
    }
}

fn assign_slots(ranked: &[(String, &'static str, f64)]) -> Vec<Slot> {
    let mut counts = [0usize; 3];
    let mut out: Vec<Option<Slot>> = vec![None; ranked.len()];
    let order = |slot: Slot| -> [Slot; 3] {
        match slot {
            Slot::Morning => [Slot::Morning, Slot::Midday, Slot::Afternoon],
            Slot::Midday => [Slot::Midday, Slot::Afternoon, Slot::Morning],
            Slot::Afternoon => [Slot::Afternoon, Slot::Morning, Slot::Midday],
        }
    };
    for (i, (_, style, _)) in ranked.iter().enumerate() {
        for slot in order(preferred_slot(style)) {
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

type MoverAnalysis = (String, Result<(Value, MoverStats), String>);

struct MoverCandidate {
    symbol: String,
    analysis: Value,
    stats: MoverStats,
    mover_score: f64,
    style: &'static str,
    conviction: f64,
    thesis: String,
}

fn classify(symbol: &str, analysis: &Value, stats: MoverStats, mover_score: f64) -> MoverCandidate {
    let price = f(analysis, &["price"]).max(0.01);
    let edge = f(analysis, &["edge_score"]);
    let trend = f(analysis, &["score_breakdown", "trend"]);
    let rsi = f(analysis, &["rsi14"]);
    let sma20 = f(analysis, &["trend", "sma20"]);
    let sma50 = f(analysis, &["trend", "sma50"]);
    let macd_state = s(analysis, &["macd", "state"]);
    let mom5 = f(analysis, &["momentum", "return_5d_pct"]);
    let high20 = f(analysis, &["range_20d", "high"]);
    let breakout_ready = high20 > 0.0
        && price >= high20 * 0.985
        && (50.0..=76.0).contains(&rsi)
        && sma20 > 0.0
        && price > sma20
        && (macd_state == "BULLISH" || mom5 > 0.0);
    let dip = (34.0..=56.0).contains(&rsi)
        && sma50 > 0.0
        && price >= sma50 * 0.97
        && sma20 > 0.0
        && price <= sma20 * 1.02;
    let (style, setup_score, setup_text) = if breakout_ready {
        (
            "BREAKOUT_POP",
            0.60 * edge + 0.40 * trend,
            format!(
                "price is pressing the 20-day high (${:.2}) with RSI {:.0} and the daily range averaging ${:.2}",
                high20, rsi, stats.avg_range_20d
            ),
        )
    } else if dip {
        (
            "DIP_BUY",
            50.0 + (56.0 - rsi) * 0.6
                + if price > sma50 { 10.0 } else { 0.0 }
                + if macd_state == "BULLISH" { 5.0 } else { 0.0 },
            format!(
                "RSI has cooled to {:.0} while price ({:.1}% vs SMA20) sits above the 50-day trend; a dip into the zone offers a defined bounce",
                rsi,
                (price / sma20.max(0.01) - 1.0) * 100.0
            ),
        )
    } else {
        (
            "RANGE_SCALP",
            40.0 + clamp(edge * 0.5, 0.0, 50.0),
            format!(
                "the stock swings ${:.2} per day on average ({} of 20 days moved $1+) but is mid-range now; buy the lower band and sell the bounce",
                stats.avg_range_20d, stats.days_ge_1
            ),
        )
    };
    let conviction = clamp(
        0.62 * mover_score + 0.38 * clamp(setup_score, 0.0, 100.0),
        0.0,
        99.0,
    );
    let thesis = format!(
        "{} is a daily mover: 20-day average range ${:.2} ({} days >= $1, {} >= $2, {} >= $4), ATR ${:.2}, average dollar volume ${:.0}M, average daily close change ${:.2}. Setup: {} — {}.",
        symbol,
        stats.avg_range_20d,
        stats.days_ge_1,
        stats.days_ge_2,
        stats.days_ge_4,
        f(analysis, &["atr14"]),
        stats.avg_dollar_volume_20d / 1_000_000.0,
        stats.avg_abs_change_20d,
        style.replace('_', " "),
        setup_text
    );
    MoverCandidate {
        symbol: symbol.to_string(),
        analysis: analysis.clone(),
        stats,
        mover_score: round_to(mover_score, 1),
        style,
        conviction: round_to(conviction, 1),
        thesis,
    }
}

/// Generate the Daily Mover slate for `session_date`.
pub fn generate_daily_mover(
    cfg: &Config,
    http: &HttpClient,
    session_date: &str,
    now: f64,
) -> Result<Value, String> {
    let generated_at = format_iso(now);
    let (account_size, account_source) = crate::orchestrator::account_context(cfg, http);
    let (universe, mut warnings) = build_universe(cfg, http);
    let (quotes, missing) = playbook::quotes_chunked(http, &cfg.robinhood_base, &universe)
        .map_err(|e| {
            format!("could not fetch Robinhood quotes for the Daily Mover universe: {e}")
        })?;
    if !missing.is_empty() {
        warnings.push(format!("no public quote for: {}", missing.join(", ")));
    }
    let qmap: std::collections::HashMap<String, Quote> =
        quotes.into_iter().map(|q| (q.symbol.clone(), q)).collect();
    let items: Vec<(String, Quote)> = universe
        .iter()
        .filter_map(|s| qmap.get(s).map(|q| (s.clone(), q.clone())))
        .collect();
    let results: Vec<MoverAnalysis> = playbook::parallel_map(&items, 4, |(sym, quote)| {
        let res = (|| -> Result<(Value, MoverStats), String> {
            let bars = robinhood::history(http, &cfg.robinhood_base, sym, "day", "year")?;
            let stats = mover_stats(&bars);
            let analysis = build_stock_analysis(sym, quote, &bars, None, &generated_at)?;
            Ok((analysis, stats))
        })();
        (sym.clone(), res)
    });
    let mut analyses: Vec<Value> = Vec::new();
    let mut errors: Vec<Value> = Vec::new();
    let mut pool: Vec<MoverCandidate> = Vec::new();
    let mut screened = 0usize;
    for (sym, res) in results {
        match res {
            Ok((analysis, stats)) => {
                analyses.push(analysis.clone());
                screened += 1;
                let price = f(&analysis, &["price"]);
                let qualifies = price >= 5.0
                    && stats.avg_range_20d >= 1.0
                    && stats.days_ge_1 >= 7
                    && stats.avg_dollar_volume_20d >= 20_000_000.0;
                if !qualifies {
                    continue;
                }
                let range_score = if stats.avg_range_20d >= 4.0 {
                    100.0
                } else if stats.avg_range_20d >= 3.0 {
                    90.0
                } else if stats.avg_range_20d >= 2.0 {
                    80.0
                } else if stats.avg_range_20d >= 1.5 {
                    70.0
                } else {
                    55.0
                };
                let consistency = (stats.days_ge_1 as f64 / 20.0 * 100.0).min(100.0);
                let liquidity = if stats.avg_dollar_volume_20d >= 500_000_000.0 {
                    100.0
                } else if stats.avg_dollar_volume_20d >= 200_000_000.0 {
                    90.0
                } else if stats.avg_dollar_volume_20d >= 100_000_000.0 {
                    80.0
                } else if stats.avg_dollar_volume_20d >= 50_000_000.0 {
                    70.0
                } else {
                    55.0
                };
                let vol_ann = f(&analysis, &["volatility_annualized_pct"]);
                let vol_score = clamp((vol_ann - 15.0) * 2.0, 10.0, 100.0);
                let mover_score_raw =
                    0.40 * range_score + 0.30 * consistency + 0.20 * liquidity + 0.10 * vol_score;
                // Volume concept: affordable shares let a small account hold
                // many shares, so a $1-3 daily move pays real money.
                let shares_in_cap = (account_size * 0.25 / price.max(0.01)).floor().max(0.0);
                let volume_bonus = (shares_in_cap.ln_1p() * 1.5).clamp(0.0, 6.0);
                let mover_score = clamp(mover_score_raw + volume_bonus, 0.0, 100.0);
                let mut cand = classify(&sym, &analysis, stats, mover_score);
                cand.conviction = clamp(cand.conviction + volume_bonus, 0.0, 99.0);
                pool.push(cand);
            }
            Err(e) => errors.push(json!({"symbol": sym, "error": e})),
        }
    }
    pool.sort_by(|a, b| {
        b.conviction
            .partial_cmp(&a.conviction)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.symbol.cmp(&b.symbol))
    });
    // Pick up to 7 distinct symbols with a soft style cap (3) first, then fill.
    let mut chosen: Vec<MoverCandidate> = Vec::new();
    let mut counts: std::collections::HashMap<&'static str, usize> =
        std::collections::HashMap::new();
    for c in &pool {
        if chosen.len() >= 7 {
            break;
        }
        if *counts.get(c.style).unwrap_or(&0) >= 3 {
            continue;
        }
        *counts.entry(c.style).or_insert(0) += 1;
        chosen.push(MoverCandidate {
            symbol: c.symbol.clone(),
            analysis: c.analysis.clone(),
            stats: c.stats,
            mover_score: c.mover_score,
            style: c.style,
            conviction: c.conviction,
            thesis: c.thesis.clone(),
        });
    }
    if chosen.len() < 7 {
        for c in &pool {
            if chosen.len() >= 7 {
                break;
            }
            if chosen.iter().any(|x| x.symbol == c.symbol) {
                continue;
            }
            chosen.push(MoverCandidate {
                symbol: c.symbol.clone(),
                analysis: c.analysis.clone(),
                stats: c.stats,
                mover_score: c.mover_score,
                style: c.style,
                conviction: c.conviction,
                thesis: c.thesis.clone(),
            });
        }
    }
    chosen.sort_by(|a, b| {
        b.conviction
            .partial_cmp(&a.conviction)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.symbol.cmp(&b.symbol))
    });
    let slots = assign_slots(
        &chosen
            .iter()
            .map(|c| (c.symbol.clone(), c.style, c.conviction))
            .collect::<Vec<_>>(),
    );
    let mut with_slots: Vec<(MoverCandidate, Slot)> = chosen.into_iter().zip(slots).collect();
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
    let symbols: Vec<String> = with_slots.iter().map(|(c, _)| c.symbol.clone()).collect();
    let enriched: Vec<(String, (Value, Value))> = playbook::parallel_map(&symbols, 4, |sym| {
        (sym.clone(), playbook::enrich_symbol(cfg, http, sym, now))
    });
    let emap: std::collections::HashMap<String, (Value, Value)> = enriched.into_iter().collect();
    let mind_on = crate::orchestrator::mind_enabled();
    let mind_ai = mind_on && crate::orchestrator::mind_ai_enabled();
    let mut plays: Vec<Value> = Vec::new();
    let mut rejected: Vec<Value> = Vec::new();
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
                build_mover_play(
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
                plays.push(play);
            } else {
                rejected.push(json!({"symbol": c.symbol, "headline": r["headline"]}));
            }
        }
        // Renumber ranks/ids after any NO_GO removals.
        for (i, p) in plays.iter_mut().enumerate() {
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
            plays.push(build_mover_play(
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
    let weekday = parse_date(session_date)
        .map(|(y, m, d)| weekday_name(weekday_from_days(crate::util::days_from_civil(y, m, d))))
        .unwrap_or("");
    let mut out = json!({
        "kind": "investor-mcp/daily-mover",
        "version": 1,
        "strategy_id": "daily_mover",
        "strategy_name": "Daily Mover",
        "session_date": session_date,
        "session_weekday": weekday,
        "generated_at": generated_at,
        "generated_at_et": format_eastern(now),
        "timezone": "US/Eastern (America/New_York); session windows are exchange local time",
        "title": format!("Daily Mover · {weekday} {session_date}"),
        "market_regime": playbook::live_regime(cfg, http, &format_iso(now)),
        "slots": playbook::slot_list(),
        "exit_policy": {
            "horizon": "same session (no overnight hold)",
            "hard_time_stop_et": "15:50",
            "rules": [
                "Every play is conditional inside its morning/midday/afternoon US/Eastern window; if the entry rule does not trigger, cancel and skip — never chase.",
                "Daily Mover plays target the stock's repeated daily dollar swing: sell 50% at target 1 and trail the rest toward target 2 (stop to breakeven after target 1).",
                "Hard time stop: exit any remaining shares by 15:50 ET on the session date. No overnight hold for this strategy.",
                "Positions are sized so a stop-out risks about 1% of the account in the example."
            ]
        },
        "universe": {
            "scanned": universe.len(),
            "screened": screened,
            "qualified": pool.len(),
            "account": {
                "size": round_to(account_size, 2),
                "source": account_source,
                "max_share_price": round_to(crate::orchestrator::max_share_price(account_size), 2),
                "volume_concept": "Affordable shares let a small account hold more shares so a $1-4 daily move pays real money."
            },
            "criteria": {
                "avg_daily_range_usd_20d_min": 1.0,
                "days_with_range_ge_1usd_20d_min": 7,
                "avg_dollar_volume_20d_min": 20000000.0,
                "min_price": 5.0,
                "note": "Common stocks only; ETFs are handled by the 7 Plays strategy."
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
        "plays": plays,
        "disclaimer": "Research plans only — not investment advice. Daily Mover uses public daily data and transparent technical heuristics; daily $ swings can reverse sharply, entries are conditional, and prices can gap through stops. Shadow-tracked performance is hypothetical. No real orders are placed by investor-mcp.",
        "source": "Robinhood public quotes & daily historicals, StockTwits public stream, Google News RSS",
        "how_to_read": "Same-session plays: entry only in the listed ET window, 50% off at target 1, remainder at target 2 or the 15:50 ET hard exit. See the Daily Mover page or `investor-mcp daily-mover`.",
    });
    if let Some(o) = out.as_object_mut() {
        o.insert("marked_prices_note".into(), json!("Quotes/prices reflect the latest available regular-session close or live quote; the session date is the next US trading weekday."));
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn build_mover_play(
    session_date: &str,
    rank: usize,
    slot: Slot,
    c: &MoverCandidate,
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
        c.stats.avg_range_20d.max(0.5)
    };
    let (entry_type, entry_label, low, high, trigger, reference, stop) = match c.style {
        "BREAKOUT_POP" => {
            let trigger = (c.stats.prev_high * 1.001).max(price * 1.002);
            (
                "STOP_BREAKOUT",
                "Buy-stop (stop order)",
                rp(trigger),
                rp(trigger * 1.004),
                Some(rp(trigger)),
                rp(trigger),
                rp(trigger - 0.8 * atr),
            )
        }
        "DIP_BUY" => (
            "BUY_LIMIT",
            "Buy-limit",
            rp(price - 0.35 * atr),
            rp(price + 0.10 * atr),
            None,
            rp(price),
            rp(price - 0.8 * atr),
        ),
        _ => (
            "LIMIT_SUPPORT",
            "Buy-limit at lower band",
            rp(price - 0.5 * atr),
            rp(price - 0.10 * atr),
            None,
            rp(price - 0.20 * atr),
            rp(price - 0.9 * atr),
        ),
    };
    let stop = stop.min(low - 0.01).max(0.0001);
    let risk = (reference - stop).max(0.0001);
    let t1 = rp(reference + 1.5 * risk);
    let t2 = rp(reference + 2.5 * risk);
    let stop_pct = risk / reference * 100.0;
    let up1 = (t1 / reference - 1.0) * 100.0;
    let up2 = (t2 / reference - 1.0) * 100.0;
    let grade = if c.conviction >= 80.0 {
        "A"
    } else if c.conviction >= 65.0 {
        "B"
    } else {
        "C"
    };
    let rule = match entry_type {
        "STOP_BREAKOUT" => format!(
            "buy-stop only above ${}",
            playbook::price_str(trigger.unwrap_or(low))
        ),
        "LIMIT_SUPPORT" => format!(
            "wait for stabilization, then buy-limit in ${}–${}",
            playbook::price_str(low),
            playbook::price_str(high)
        ),
        _ => format!(
            "buy-limit in ${}–${}",
            playbook::price_str(low),
            playbook::price_str(high)
        ),
    };
    let (entry_rules, confirmation, invalidation, risk_notes) = match c.style {
        "BREAKOUT_POP" => (
            format!(
                "Buy-stop only: trigger above ${} on strength with above-average volume during the {} window. Do not chase more than 2% above the trigger; skip if price breaks below ${} first.",
                playbook::price_str(trigger.unwrap_or(low)),
                slot.window_et(),
                playbook::price_str(stop)
            ),
            "Price clears the trigger with expanding volume; RSI stays below 78.".to_string(),
            format!(
                "No trigger by {} ET, or price trades below ${} before the trigger.",
                slot.end_hm(),
                playbook::price_str(stop)
            ),
            "Failed daily breakouts can reverse quickly; same-day exit at 15:50 ET caps overnight risk but gaps/slippage still apply.".to_string(),
        ),
        "DIP_BUY" => (
            format!(
                "Use a buy-limit inside ${}–${} during the {} window; do not average down if the zone fails.",
                playbook::price_str(low),
                playbook::price_str(high),
                slot.window_et()
            ),
            "Price stabilizes in the zone and turns back above the reference price with selling volume drying up.".to_string(),
            format!(
                "Skip if price loses ${} before filling or never trades inside the zone before {} ET.",
                playbook::price_str(stop),
                slot.end_hm()
            ),
            "Daily movers swing both ways; a dip can become a trend day down. Keep size at the 1% risk example and honor the stop.".to_string(),
        ),
        _ => (
            format!(
                "Wait for stabilization, then use a buy-limit in ${}–${} during the {} window; do not catch a falling knife below the zone.",
                playbook::price_str(low),
                playbook::price_str(high),
                slot.window_et()
            ),
            "Reversal candle or reclaim of the lower band with improving volume.".to_string(),
            format!(
                "Skip if price trades below ${} before filling; if no bounce develops by the end of the window, skip today.",
                playbook::price_str(stop)
            ),
            "Range bounces fail in strong downtrends; keep the stop close and exit any remainder before the close.".to_string(),
        ),
    };
    let risk_pct = 1.0;
    let sizing_risk = clean(account_size * risk_pct / 100.0);
    let shares = clean(sizing_risk / risk);
    let position_value = shares * reference;
    let exit_by = session_date.to_string();
    let paper_notional = clean((account_size * 0.25).clamp(1.0, 1000.0));
    let paper_hint = format!(
        "investor-mcp call paper_buy '{{\"symbol\":\"{}\",\"notional\":{},\"note\":\"daily-mover {} #{} {}\"}}'",
        c.symbol,
        round_to(paper_notional, 0),
        session_date,
        rank,
        c.style
    );
    let management = json!([
        {
            "when": format!("Day 0 · {} ({} on {})", slot.key(), slot.window_et(), session_date),
            "do": format!("{} inside the {} window. If unfilled by {} ET, cancel and skip — do not chase.", capitalize(&rule), slot.label(), slot.end_hm())
        },
        {
            "when": "Same day · manage to the close",
            "do": format!("Sell 50% at target 1 (${}) and move the stop on the remainder to breakeven (${}); trail toward target 2 (${}). Stop (${}) always overrides.", playbook::price_str(t1), playbook::price_str(reference), playbook::price_str(t2), playbook::price_str(stop))
        },
        {
            "when": "Hard time stop · 15:50 ET today",
            "do": format!("Exit any remaining shares by 15:50 ET on {} — no overnight hold for the Daily Mover strategy.", session_date)
        }
    ]);
    json!({
        "id": format!("{}-{:02}", session_date, rank),
        "rank": rank,
        "symbol": c.symbol,
        "asset_type": "STOCK",
        "direction": "LONG",
        "style": c.style,
        "slot": slot.key(),
        "slot_label": slot.label(),
        "timing": slot.window_et(),
        "conviction": c.conviction,
        "grade": grade,
        "thesis": c.thesis,
        "entry": {
            "type": entry_type,
            "type_label": entry_label,
            "low": low,
            "high": high,
            "trigger": trigger,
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
        "horizon_days": 1,
        "exit_by": exit_by,
        "hard_time_stop": format!("Exit any remaining shares by 15:50 ET today ({}) — no overnight hold.", session_date),
        "confirmation": confirmation,
        "invalidation": invalidation,
        "risk_notes": risk_notes,
        "management": management,
        "conviction_factors": {
            "mover_score": c.mover_score,
            "avg_daily_range_usd_20d": round_to(c.stats.avg_range_20d, 3),
            "days_over_1usd_20d": c.stats.days_ge_1,
            "days_over_2usd_20d": c.stats.days_ge_2,
            "days_over_4usd_20d": c.stats.days_ge_4,
            "avg_dollar_volume_20d": round_to(c.stats.avg_dollar_volume_20d, 0),
            "avg_abs_daily_change_usd_20d": round_to(c.stats.avg_abs_change_20d, 3),
            "edge_score": f(a, &["edge_score"]),
            "signal": s(a, &["signal"]),
            "trend_score": f(a, &["score_breakdown", "trend"]),
            "momentum_score": f(a, &["score_breakdown", "momentum"]),
            "rsi14": f(a, &["rsi14"]),
            "momentum_1mo_pct": f(a, &["momentum", "return_1mo_pct"]),
            "momentum_3mo_pct": f(a, &["momentum", "return_3mo_pct"]),
            "volume_ratio": f(a, &["volume", "ratio"]),
            "volatility_annualized_pct": f(a, &["volatility_annualized_pct"]),
            "atr14": clean(atr),
            "range_52w_position": f(a, &["range_52w", "position"]),
            "trend_stack": s(a, &["trend", "stack"]),
            "macd_state": s(a, &["macd", "state"]),
            "events": a["events"].clone(),
        },
        "mover_metrics": {
            "avg_daily_range_usd_20d": round_to(c.stats.avg_range_20d, 3),
            "days_over_1usd_20d": c.stats.days_ge_1,
            "days_over_2usd_20d": c.stats.days_ge_2,
            "days_over_4usd_20d": c.stats.days_ge_4,
            "avg_dollar_volume_20d": round_to(c.stats.avg_dollar_volume_20d, 0),
            "avg_abs_daily_change_usd_20d": round_to(c.stats.avg_abs_change_20d, 3),
            "same_day_exit_et": "15:50",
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

fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) => format!("{}{}", c.to_uppercase(), chars.as_str()),
        None => String::new(),
    }
}

/// Utility used by tests/other modules (kept public for consistent date output).
pub fn next_exit_date(session_date: &str) -> Option<String> {
    date_add_days(session_date, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(high: f64, low: f64, close: f64, volume: f64) -> Bar {
        Bar {
            date: "2026-01-05".into(),
            open: close,
            high,
            low,
            close,
            volume,
        }
    }

    #[test]
    fn mover_stats_measure_dollar_swings_and_liquidity() {
        let mut bars: Vec<Bar> = (0..25)
            .map(|i| {
                let c = 100.0 + i as f64 * 0.1;
                bar(c + 1.5, c - 1.5, c, 1_000_000.0)
            })
            .collect();
        bars[24].high = 110.0; // last bar range 7
        let st = mover_stats(&bars);
        assert_eq!(st.days_ge_1, 20);
        assert_eq!(st.days_ge_2, 20);
        assert!(st.days_ge_4 >= 1);
        assert!(st.avg_range_20d > 3.0);
        assert!(st.avg_dollar_volume_20d > 100_000_000.0);
        assert_eq!(st.prev_high, 110.0);
        assert!(st.avg_abs_change_20d > 0.0);
    }
}
