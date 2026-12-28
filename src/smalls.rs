//! Smalls: a small-risk testing strategy on $1–$5 US stocks.
//!
//! The point is to give the other strategies' entry styles (dip-buy, breakout,
//! range bounce) a cheap sandbox: liquid sub-$5 names, whole-share sizes capped
//! at a small risk budget and a small position value (defaults $50 max risk and
//! $100 max per play), and a 24-hour cycle (enter today, exit by 15:50 ET the
//! next session). Long-only heuristic research plans; no real orders here.

use crate::analysis::{analysis_on_day, build_stock_analysis};
use crate::config::Config;
use crate::http::HttpClient;
use crate::indicators::Bar;
use crate::playbook::{self, Slot};
use crate::robinhood::{self, Quote};
use crate::util::{
    clamp, clean, format_eastern, format_iso, next_trading_session, parse_date, round_to,
    weekday_from_days, weekday_name,
};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

pub const SMALLS_MIN_PRICE: f64 = 1.0;
pub const SMALLS_MAX_PRICE: f64 = 5.0;
pub const SMALLS_MAX_PLAYS: usize = 5;
/// Hard cap on what one Smalls play can lose at its stop (whole shares).
pub const SMALLS_MAX_RISK_USD: f64 = 50.0;
/// Hard cap on the position value of one Smalls play.
pub const SMALLS_MAX_POSITION_USD: f64 = 100.0;
const MIN_AVG_DOLLAR_VOLUME: f64 = 1_000_000.0;
const MIN_AVG_RANGE_PCT: f64 = 2.5;
const MAX_UNIVERSE: usize = 100;

/// Liquid low-priced US common stocks commonly found in the $1–$5 band, plus
/// live movers/trending names (filtered by the live $1–$5 price anyway).
pub const SMALLS_UNIVERSE: &[&str] = &[
    "SNDL", "PLUG", "SOUN", "RIG", "NOK", "TLRY", "BBAI", "LCID", "NIO", "XPEV", "AI", "PATH",
    "OPEN", "RKT", "CHPT", "BLNK", "EVGO", "WKHS", "GOEV", "ACB", "CGC", "SAVA", "SENS", "SES",
    "SLDP", "QS", "ENVX", "MVIS", "SPCE", "JOBY", "ACHR", "LUNR", "ASTS", "RDW", "IONQ", "QUBT",
    "RGTI", "CRML", "USAR", "LAC", "VNET", "GPRO", "FUBO", "SKLZ", "CLOV", "SPWR", "RUN", "NOVA",
    "AMTX", "GEVO", "GPRE", "IDEX", "KULR", "SHPH", "HOTH", "VBIV", "NKLA", "FFIE", "MULN", "CNSP",
    "TTOO", "BNGO", "ASXC", "OCGN", "CLSK", "HUT", "CIFR", "BTBT", "CAN", "MARA", "RIOT", "WULF",
    "IREN", "CORZ", "APLD", "SOI", "GSAT", "UEC", "CCJ", "DNN", "UUUU", "LEU",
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

#[derive(Clone, Copy, Debug)]
struct SmallsStats {
    avg_range_pct_20d: f64,
    avg_dollar_volume_20d: f64,
    prev_high: f64,
}

fn smalls_stats(bars: &[Bar]) -> SmallsStats {
    let n = bars.len();
    let w = n.min(20);
    let window = &bars[n - w..];
    let avg_range_pct = window
        .iter()
        .map(|b| ((b.high - b.low) / b.close.max(0.0001)).max(0.0))
        .sum::<f64>()
        / w as f64
        * 100.0;
    let adv = window.iter().map(|b| b.close * b.volume).sum::<f64>() / w as f64;
    SmallsStats {
        avg_range_pct_20d: avg_range_pct,
        avg_dollar_volume_20d: adv,
        prev_high: bars[n - 1].high,
    }
}

#[derive(Clone)]
struct SmallsCandidate {
    symbol: String,
    analysis: Value,
    stats: SmallsStats,
    mover_score: f64,
    style: &'static str,
    conviction: f64,
    thesis: String,
}

/// Shared sizing rule: whole shares inside both the $50 risk cap and the $100
/// position cap. Always at least one share for the $1–$5 band.
pub fn smalls_size(entry: f64, stop: f64) -> (f64, f64, f64) {
    let risk_per_share = (entry - stop).max(0.0001);
    let by_risk = SMALLS_MAX_RISK_USD / risk_per_share;
    let by_position = SMALLS_MAX_POSITION_USD / entry.max(0.01);
    let shares = by_risk.min(by_position).floor().max(1.0);
    let risk_dollars = round_to(shares * risk_per_share, 2);
    let position_value = round_to(shares * entry, 2);
    (shares, risk_dollars, position_value)
}

fn build_universe(cfg: &Config, http: &HttpClient) -> (Vec<String>, Vec<String>) {
    let mut syms: Vec<String> = SMALLS_UNIVERSE.iter().map(|x| x.to_string()).collect();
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

fn candidate_from(symbol: &str, analysis: &Value, stats: SmallsStats) -> Option<SmallsCandidate> {
    let price = f(analysis, &["price"]);
    if !(SMALLS_MIN_PRICE..=SMALLS_MAX_PRICE).contains(&price) {
        return None;
    }
    if stats.avg_dollar_volume_20d < MIN_AVG_DOLLAR_VOLUME
        || stats.avg_range_pct_20d < MIN_AVG_RANGE_PCT
    {
        return None;
    }
    let edge = f(analysis, &["edge_score"]);
    let rsi = f(analysis, &["rsi14"]);
    let sma20 = f(analysis, &["trend", "sma20"]);
    let high20 = f(analysis, &["range_20d", "high"]);
    let vol_ratio = f(analysis, &["volume", "ratio"]);
    let macd_state = s(analysis, &["macd", "state"]);
    let mom5 = f(analysis, &["momentum", "return_5d_pct"]);
    let (style, setup_score, setup_text) = if (25.0..=45.0).contains(&rsi) {
        (
            "DIP_BUY",
            58.0 + (45.0 - rsi) * 0.9 + if macd_state == "BULLISH" { 6.0 } else { 0.0 },
            format!("RSI is {rsi:.0}, cooled into a dip-buy zone while the stock still trades {:.1}% versus its 20-day average", if sma20 > 0.0 { (price / sma20 - 1.0) * 100.0 } else { 0.0 }),
        )
    } else if high20 > 0.0
        && price >= high20 * 0.97
        && (48.0..=82.0).contains(&rsi)
        && (vol_ratio >= 1.0 || mom5 > 0.0)
    {
        (
            "BREAKOUT_POP",
            64.0 + clamp((vol_ratio - 1.0) * 15.0, 0.0, 20.0) + clamp(mom5, 0.0, 10.0),
            format!(
                "price is pressing the 20-day high (${:.2}) with RSI {:.0} and volume ratio {:.2}",
                high20, rsi, vol_ratio
            ),
        )
    } else if rsi >= 25.0 {
        (
            "RANGE_SCALP",
            44.0 + clamp(edge * 0.25, 0.0, 25.0),
            format!("mid-range chop: RSI {:.0}, 20-day average range {:.1}% — buy the lower band and sell the bounce", rsi, stats.avg_range_pct_20d),
        )
    } else {
        return None;
    };
    let range_score = clamp((stats.avg_range_pct_20d - 2.5) / 7.5 * 100.0, 0.0, 100.0);
    let liq_score = clamp(
        (stats.avg_dollar_volume_20d / 1_000_000.0).ln() / 3.0 * 100.0,
        0.0,
        100.0,
    );
    let mover_score = 0.45 * range_score + 0.30 * liq_score + 0.25 * clamp(edge, 0.0, 100.0);
    let conviction = clamp(0.55 * mover_score + 0.45 * setup_score, 0.0, 99.0);
    let thesis = format!(
        "{} is a ${:.2} smalls test name: 20-day average range {:.1}% (${:.2}), average dollar volume ${:.1}M, RSI {:.0}. Setup: {} — {}. Sized for a test: max ${:.0} risk and ${:.0} position.",
        symbol,
        price,
        stats.avg_range_pct_20d,
        price * stats.avg_range_pct_20d / 100.0,
        stats.avg_dollar_volume_20d / 1_000_000.0,
        rsi,
        style.replace('_', " "),
        setup_text,
        SMALLS_MAX_RISK_USD,
        SMALLS_MAX_POSITION_USD
    );
    Some(SmallsCandidate {
        symbol: symbol.to_string(),
        analysis: analysis.clone(),
        stats,
        mover_score: round_to(mover_score, 1),
        style,
        conviction: round_to(conviction, 1),
        thesis,
    })
}

fn screen(symbol: &str, analysis: &Value, stats: SmallsStats) -> Option<SmallsCandidate> {
    candidate_from(symbol, analysis, stats)
}

/// Past days on which this strategy would have picked the same style.
fn past_setup_days(c: &SmallsCandidate, bars: &[Bar]) -> Vec<bool> {
    (0..bars.len())
        .map(|i| {
            if i < 199 {
                return false;
            }
            analysis_on_day(&c.symbol, bars, i)
                .and_then(|a| screen(&c.symbol, &a, smalls_stats(&bars[i - 199..=i])))
                .is_some_and(|p| p.style == c.style)
        })
        .collect()
}

fn preferred_slot(style: &str) -> Slot {
    match style {
        "BREAKOUT_POP" => Slot::Morning,
        "DIP_BUY" => Slot::Midday,
        _ => Slot::Afternoon,
    }
}

fn assign_slots(ranked: &[(&str, &'static str)]) -> Vec<Slot> {
    let mut counts = [0usize; 3];
    let mut out: Vec<Option<Slot>> = vec![None; ranked.len()];
    let order = |slot: Slot| -> [Slot; 3] {
        match slot {
            Slot::Morning => [Slot::Morning, Slot::Midday, Slot::Afternoon],
            Slot::Midday => [Slot::Midday, Slot::Afternoon, Slot::Morning],
            Slot::Afternoon => [Slot::Afternoon, Slot::Morning, Slot::Midday],
        }
    };
    for (i, (_, style)) in ranked.iter().enumerate() {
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

/// Generate the Smalls slate for `session_date`.
pub fn generate_smalls(
    cfg: &Config,
    http: &HttpClient,
    session_date: &str,
    now: f64,
) -> Result<Value, String> {
    let generated_at = format_iso(now);
    let (account_size, account_source) = crate::orchestrator::account_context(cfg, http);
    let (universe, mut warnings) = build_universe(cfg, http);
    let (quotes, missing) = playbook::quotes_chunked(http, &cfg.robinhood_base, &universe)
        .map_err(|e| format!("could not fetch Robinhood quotes for the Smalls universe: {e}"))?;
    if !missing.is_empty() {
        warnings.push(format!("no public quote for: {}", missing.join(", ")));
    }
    let qmap: HashMap<String, Quote> = quotes.into_iter().map(|q| (q.symbol.clone(), q)).collect();
    let items: Vec<(String, Quote)> = universe
        .iter()
        .filter_map(|s| qmap.get(s).map(|q| (s.clone(), q.clone())))
        .collect();
    type SmallsResult = (String, Result<(Value, SmallsStats), String>);
    let results: Vec<SmallsResult> = playbook::parallel_map(&items, 4, |(sym, quote)| {
        let res = (|| -> Result<(Value, SmallsStats), String> {
            let bars = robinhood::history(http, &cfg.robinhood_base, sym, "day", "year")?;
            let stats = smalls_stats(&bars);
            let analysis = build_stock_analysis(sym, quote, &bars, None, &generated_at)?;
            Ok((analysis, stats))
        })();
        (sym.clone(), res)
    });
    let mut analyses: Vec<Value> = Vec::new();
    let mut errors: Vec<Value> = Vec::new();
    let mut pool: Vec<SmallsCandidate> = Vec::new();
    let mut screened = 0usize;
    let mut outside_band = 0usize;
    for (sym, res) in results {
        match res {
            Ok((analysis, stats)) => {
                analyses.push(analysis.clone());
                screened += 1;
                let price = f(&analysis, &["price"]);
                if !(SMALLS_MIN_PRICE..=SMALLS_MAX_PRICE).contains(&price) {
                    outside_band += 1;
                } else if let Some(c) = screen(&sym, &analysis, stats) {
                    pool.push(c);
                }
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
    let mut chosen: Vec<SmallsCandidate> = pool.clone();
    let mind_on = crate::orchestrator::mind_enabled();
    let mind_ai = mind_on && crate::orchestrator::mind_ai_enabled();
    let mut reviews: HashMap<String, Value> = HashMap::new();
    let mut reviewed = crate::orchestrator::Reviewed {
        kept: Vec::new(),
        rejected: Vec::new(),
        checked: 0,
    };
    if mind_on {
        reviewed = crate::orchestrator::review_candidates(
            &crate::orchestrator::SlateReview {
                cfg,
                http,
                session: session_date,
                account: account_size,
                use_ai: mind_ai,
                now,
            },
            &chosen,
            SMALLS_MAX_PLAYS,
            |_, _| true,
            |c| {
                build_smalls_play(
                    session_date,
                    0,
                    Slot::Morning,
                    c,
                    &Value::Null,
                    &Value::Null,
                    &generated_at,
                    account_size,
                    account_source,
                )
            },
            past_setup_days,
        );
        let mut kept = Vec::new();
        for (i, r) in reviewed.kept.drain(..) {
            reviews.insert(chosen[i].symbol.clone(), r);
            kept.push(chosen[i].clone());
        }
        chosen = kept;
    }
    chosen.truncate(SMALLS_MAX_PLAYS);
    chosen.sort_by(|a, b| {
        b.conviction
            .partial_cmp(&a.conviction)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.symbol.cmp(&b.symbol))
    });
    let slot_input: Vec<(&str, &'static str)> = chosen
        .iter()
        .map(|c| (c.symbol.as_str(), c.style))
        .collect();
    let slots = assign_slots(&slot_input);
    let mut with_slots: Vec<(SmallsCandidate, Slot)> = chosen.into_iter().zip(slots).collect();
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
    let emap: HashMap<String, (Value, Value)> = enriched.into_iter().collect();
    let mut plays: Vec<Value> = Vec::new();
    for (i, (c, slot)) in with_slots.iter().enumerate() {
        let (sent, cat) = emap.get(&c.symbol).cloned().unwrap_or_else(|| {
            (
                json!({"error": "enrichment missing"}),
                json!({"error": "enrichment missing"}),
            )
        });
        let mut play = build_smalls_play(
            session_date,
            i + 1,
            *slot,
            c,
            &sent,
            &cat,
            &generated_at,
            account_size,
            account_source,
        );
        if let Some(r) = reviews.get(&c.symbol) {
            crate::orchestrator::attach_review(&mut play, r, "smalls_test_size");
        }
        plays.push(play);
    }
    let weekday = parse_date(session_date)
        .map(|(y, m, d)| weekday_name(weekday_from_days(crate::util::days_from_civil(y, m, d))))
        .unwrap_or("");
    let holds_overnight = true;
    let mut out = json!({
        "kind": "investor-mcp/smalls",
        "version": 1,
        "strategy_id": "smalls",
        "strategy_name": "Smalls",
        "session_date": session_date,
        "session_weekday": weekday,
        "generated_at": generated_at,
        "generated_at_et": format_eastern(now),
        "timezone": "US/Eastern (America/New_York); session windows are exchange local time",
        "title": format!("Smalls · {weekday} {session_date} · $1–$5 test plays"),
        "market_regime": playbook::live_regime(cfg, http, &format_iso(now)),
        "slots": playbook::slot_list(),
        "exit_policy": {
            "horizon": "24-hour cycle: enter on the session date, exit any remainder by 15:50 ET next session",
            "hard_time_stop_et": "15:50",
            "max_risk_usd_per_play": SMALLS_MAX_RISK_USD,
            "max_position_usd_per_play": SMALLS_MAX_POSITION_USD,
            "overnight_hold": holds_overnight,
            "rules": [
                "Test only: $1.00–$5.00 US common stocks with real liquidity (20-day average dollar volume >= $1M) and at least a 2.5% average daily range.",
                "Each play is conditional inside its ET window; if the entry rule does not trigger, cancel and skip — never chase.",
                "Whole-share size is capped at $50 risk at the stop and $100 position value, whichever is smaller.",
                "Sell 50% at target 1 and move the stop on the remainder to breakeven; exit any remainder by 15:50 ET on exit_by (one overnight, about 24 hours).",
                "Cheap stocks can be volatile and gappy; this is a small-risk sandbox for testing the strategies, not a promise of fills."
            ]
        },
        "universe": {
            "scanned": universe.len(),
            "screened": screened,
            "qualified": pool.len(),
            "selected": plays.len(),
            "account": {
                "size": round_to(account_size, 2),
                "source": account_source,
                "max_share_price": round_to(crate::orchestrator::max_share_price(account_size), 2),
                "max_risk_usd": SMALLS_MAX_RISK_USD,
                "max_position_usd": SMALLS_MAX_POSITION_USD,
                "outside_band_skipped": outside_band
            },
            "criteria": {
                "min_price": SMALLS_MIN_PRICE,
                "max_price": SMALLS_MAX_PRICE,
                "avg_dollar_volume_20d_min": MIN_AVG_DOLLAR_VOLUME,
                "avg_daily_range_pct_20d_min": MIN_AVG_RANGE_PCT,
                "max_plays": SMALLS_MAX_PLAYS,
                "note": "US common stocks only (no ETFs/ETNs); small-risk test sizing: max $50 at risk and $100 per play."
            },
            "errors": errors,
            "warnings": warnings,
        },
        "mind": crate::orchestrator::mind_summary_slots(mind_on, mind_ai, plays.len(), SMALLS_MAX_PLAYS, &reviewed),
        "plays": plays,
        "disclaimer": "Research plans only — not investment advice. Smalls tests dip/breakout/range entries on $1–$5 stocks with deliberately tiny size (max $50 risk / $100 position per play). Sub-$5 stocks are volatile, spreads can widen, and prices can gap through stops; shadow-tracked performance is hypothetical. No real orders are placed by investor-mcp unless you explicitly approve them in the AI Stock Manager panel.",
        "source": "Robinhood public quotes & daily historicals, StockTwits public stream, Google News RSS",
        "how_to_read": "Smalls test plays: buy-limit/buy-stop in the listed ET window, sell 50% at target 1, exit any remainder by 15:50 ET on exit_by (about a 24-hour cycle). Max $50 risk and $100 position per play. See the Smalls page or `investor-mcp smalls`.",
    });
    if let Some(o) = out.as_object_mut() {
        o.insert("marked_prices_note".into(), json!("Quotes/prices reflect the latest available regular-session close or live quote; the session date is the next US trading weekday."));
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn build_smalls_play(
    session_date: &str,
    rank: usize,
    slot: Slot,
    c: &SmallsCandidate,
    sentiment: &Value,
    catalysts: &Value,
    generated_at: &str,
    account_size: f64,
    account_source: &str,
) -> Value {
    let a = &c.analysis;
    let price = f(a, &["price"]).max(0.01);
    let atr_raw = f(a, &["atr14"]);
    let atr = if atr_raw > 0.0 { atr_raw } else { price * 0.06 };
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
                rp((trigger - 0.9 * atr).max(0.0001)),
            )
        }
        "DIP_BUY" => (
            "BUY_LIMIT",
            "Buy-limit",
            rp(price - 0.35 * atr),
            rp(price + 0.10 * atr),
            None,
            rp(price),
            rp(price - 1.5 * atr),
        ),
        _ => (
            "LIMIT_SUPPORT",
            "Buy-limit at lower band",
            rp(price - 0.5 * atr),
            rp(price - 0.05 * atr),
            None,
            rp(price - 0.2 * atr),
            rp(price - 1.5 * atr),
        ),
    };
    let low = low.max(0.01);
    let high = high.max(low + 0.01);
    let reference = reference.clamp(0.01, high.max(0.01));
    let stop = stop.min(low - 0.0001).max(0.0001);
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
                "Buy-stop only: trigger above ${} on strength with volume during the {} window. Do not chase more than 2% above the trigger; skip if price breaks below ${} first.",
                playbook::price_str(trigger.unwrap_or(low)),
                slot.window_et(),
                playbook::price_str(stop)
            ),
            "Price clears the trigger with expanding volume and holds above the entry zone.".to_string(),
            format!(
                "No trigger by {} ET, or price trades below ${} before the trigger.",
                slot.end_hm(),
                playbook::price_str(stop)
            ),
            format!(
                "Sub-$5 breakouts can fail fast; max ${:.0} risk and ${:.0} position per play, and the 24-hour hard exit caps overnight risk (gaps/slippage still apply).",
                SMALLS_MAX_RISK_USD, SMALLS_MAX_POSITION_USD
            ),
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
            format!(
                "Cheap stocks swing both ways; a dip can become a downtrend. Keep size at the Smalls test cap (${:.0} risk / ${:.0} position) and honor the stop.",
                SMALLS_MAX_RISK_USD, SMALLS_MAX_POSITION_USD
            ),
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
            format!(
                "Range bounces fail in strong downtrends; keep the stop close and size at the Smalls test cap (${:.0} risk / ${:.0} position).",
                SMALLS_MAX_RISK_USD, SMALLS_MAX_POSITION_USD
            ),
        ),
    };
    let exit_by = next_trading_session(session_date).unwrap_or_else(|| session_date.to_string());
    let horizon_days = if exit_by == session_date { 1 } else { 2 };
    let (shares, risk_dollars, position_value) = smalls_size(reference, stop);
    let pct = |x: f64, of: f64| round_to(x / of.max(0.01) * 100.0, 2);
    let sizing_example = json!({
        "account_size": round_to(account_size, 2),
        "account_source": account_source,
        "risk_pct": round_to(risk_dollars / account_size * 100.0, 2),
        "risk_dollars": risk_dollars,
        "shares": shares,
        "position_value": position_value,
        "position_pct_of_account": round_to(position_value / account_size * 100.0, 1),
        "risk_cap_usd": SMALLS_MAX_RISK_USD,
        "position_cap_usd": SMALLS_MAX_POSITION_USD,
        "note": format!("Smalls test size: whole shares capped at ${:.0} risk at the stop and ${:.0} position value.", SMALLS_MAX_RISK_USD, SMALLS_MAX_POSITION_USD),
    });
    let account_fit = json!({
        "account_size": round_to(account_size, 2),
        "risk_pct": 1.0,
        "max_share_price_for_min_shares": round_to(crate::orchestrator::max_share_price(account_size), 2),
        "min_shares_required_for_fit": crate::orchestrator::MIN_SHARES,
        "suggested_shares": shares,
        "position_value": position_value,
        "position_pct_of_account": pct(position_value, account_size),
        "target_move_pct": pct(t1 - reference, reference),
        "gain_at_target": round_to(shares * (t1 - reference).max(0.0), 2),
        "gain_pct_of_account": pct(shares * (t1 - reference).max(0.0), account_size),
        "loss_at_stop": risk_dollars,
        "loss_pct_of_account": pct(risk_dollars, account_size),
        "note": format!("Smalls test sizing — capped at ${:.0} risk and ${:.0} per play regardless of account size.", SMALLS_MAX_RISK_USD, SMALLS_MAX_POSITION_USD),
    });
    let management = json!([
        {
            "when": format!("Day 0 · {} ({} on {})", slot.key(), slot.window_et(), session_date),
            "do": format!("{} inside the {} window. If unfilled by {} ET, cancel and skip — do not chase. Smalls test size only.", capitalize(&rule), slot.label(), slot.end_hm())
        },
        {
            "when": "Day 0 → next session · manage the 24-hour cycle",
            "do": format!("Sell 50% at target 1 (${}) and move the stop on the remainder to breakeven (${}); trail toward target 2 (${}). Stop (${}) always overrides.", playbook::price_str(t1), playbook::price_str(reference), playbook::price_str(t2), playbook::price_str(stop))
        },
        {
            "when": format!("Hard time stop · 15:50 ET on {exit_by}"),
            "do": format!("Exit any remaining shares by 15:50 ET on {} — the Smalls 24-hour cycle never holds longer than one overnight.", exit_by)
        }
    ]);
    let paper_notional = position_value;
    let paper_hint = format!(
        "investor-mcp call paper_buy '{{\"symbol\":\"{}\",\"notional\":{},\"note\":\"smalls {} #{} {}\"}}'",
        c.symbol,
        round_to(paper_notional, 0),
        session_date,
        rank,
        c.style
    );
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
        "sizing_example": sizing_example,
        "account_fit": account_fit,
        "entry_expires": format!("End of the {} window ({} ET) on {}", slot.label(), slot.end_hm(), session_date),
        "horizon_days": horizon_days,
        "exit_by": exit_by,
        "hard_time_stop": format!("Exit any remaining shares by 15:50 ET on {} — 24-hour cycle (max one overnight).", exit_by),
        "confirmation": confirmation,
        "invalidation": invalidation,
        "risk_notes": risk_notes,
        "management": management,
        "smalls_metrics": {
            "avg_daily_range_pct_20d": round_to(c.stats.avg_range_pct_20d, 2),
            "avg_daily_range_usd_20d": round_to(price * c.stats.avg_range_pct_20d / 100.0, 4),
            "avg_dollar_volume_20d": round_to(c.stats.avg_dollar_volume_20d, 0),
            "price": clean(price),
            "max_risk_usd": SMALLS_MAX_RISK_USD,
            "max_position_usd": SMALLS_MAX_POSITION_USD,
        },
        "conviction_factors": {
            "mover_score": c.mover_score,
            "avg_daily_range_pct_20d": round_to(c.stats.avg_range_pct_20d, 2),
            "avg_dollar_volume_20d": round_to(c.stats.avg_dollar_volume_20d, 0),
            "edge_score": f(a, &["edge_score"]),
            "signal": s(a, &["signal"]),
            "rsi14": f(a, &["rsi14"]),
            "volume_ratio": f(a, &["volume", "ratio"]),
            "atr14": clean(atr),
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

fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) => format!("{}{}", c.to_uppercase(), chars.as_str()),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smalls_size_caps_risk_and_position() {
        for (entry, stop) in [
            (1.20, 1.02),
            (2.50, 2.20),
            (3.80, 3.10),
            (4.95, 4.10),
            (4.95, 4.90),
        ] {
            let (shares, risk, value) = smalls_size(entry, stop);
            assert!(shares >= 1.0 && shares.fract() == 0.0, "{entry}/{stop}");
            assert!(risk <= SMALLS_MAX_RISK_USD + 0.01, "{entry}/{stop}: {risk}");
            assert!(
                value <= SMALLS_MAX_POSITION_USD + 0.01,
                "{entry}/{stop}: {value}"
            );
        }
        // A tight $1.20 stop would allow huge size by risk, so position cap binds.
        let (shares, risk, value) = smalls_size(4.95, 4.90);
        assert_eq!(shares, 20.0);
        assert!(risk <= 5.0 && value <= 100.0);
    }
}
