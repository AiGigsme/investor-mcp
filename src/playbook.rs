//! Daily "7 Plays" slate: seven conditional stock/ETF trade plans with
//! morning / midday / afternoon US/Eastern entry windows, defined entries,
//! stops, two targets, sizing, a day-by-day management plan and a hard 7-day
//! exit rule.
//!
//! Everything is a transparent technical heuristic built from public data. It
//! is research, not advice, and no real orders are ever placed.

use crate::analysis::build_stock_analysis;
use crate::config::Config;
use crate::http::HttpClient;
use crate::news;
use crate::robinhood::{self, normalize_symbol, Quote};
use crate::sentiment;
use crate::util::{
    as_f64, clamp, clean, date_add_days, days_from_civil, eastern_time, format_eastern, format_iso,
    next_session_date, now_unix, parse_date, round_to, weekday_from_days, weekday_name,
};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const PLAYBOOK_VERSION: u32 = 1;
pub const MAX_HOLD_DAYS: i64 = 7;
const MAX_UNIVERSE: usize = 260;
#[cfg(test)]
const CONVICTION_STYLES: &[&str] = &[
    "BREAKOUT",
    "TREND_CONTINUATION",
    "PULLBACK",
    "OVERSOLD_BOUNCE",
    "ETF_TREND",
    "ETF_OVERSOLD_BOUNCE",
    "HEDGE",
    "TREND_WATCH",
    "RANGE_REVERSION",
];

/// Liquid ETFs (index, sector, metals, bonds) always included in the scan.
pub const ETF_UNIVERSE: &[&str] = &[
    "SPY", "QQQ", "IWM", "DIA", "XLK", "XLF", "XLE", "XLV", "XLY", "XLP", "XLI", "XLU", "XLB",
    "XLRE", "XLC", "GLD", "TLT", "EEM", "EFA", "HYG", "LQD",
];

/// Inverse ETFs are only used for the hedge slot and only in non-risk-on regimes.
pub const INVERSE_ETFS: &[&str] = &["SH", "PSQ", "DOG", "SDS", "SQQQ", "SPXU", "TZA"];

/// Core scan universe: liquid ETFs + mega-cap stocks, augmented with Robinhood
/// S&P 500 movers and StockTwits trending tickers at generation time.
pub const CORE_UNIVERSE: &[&str] = &[
    "SPY", "QQQ", "IWM", "XLK", "XLF", "XLE", "XLV", "XLY", "XLP", "XLI", "XLU", "GLD", "TLT",
    "SH", "PSQ", "AAPL", "MSFT", "NVDA", "AMZN", "GOOGL", "META", "TSLA", "AVGO", "NFLX", "AMD",
    "JPM", "COST",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Morning,
    Midday,
    Afternoon,
}

impl Slot {
    pub fn key(self) -> &'static str {
        match self {
            Slot::Morning => "MORNING",
            Slot::Midday => "MIDDAY",
            Slot::Afternoon => "AFTERNOON",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Slot::Morning => "Morning",
            Slot::Midday => "Midday",
            Slot::Afternoon => "Afternoon",
        }
    }

    pub fn window_et(self) -> &'static str {
        match self {
            Slot::Morning => "09:30–11:00 ET",
            Slot::Midday => "11:00–14:00 ET",
            Slot::Afternoon => "14:00–15:45 ET",
        }
    }

    pub fn desktop_hint(self) -> &'static str {
        match self {
            Slot::Morning => "First 90 minutes — act on opening-range confirmation",
            Slot::Midday => "Lunch session — act on pullbacks into support",
            Slot::Afternoon => "Power hour — act on stabilization or late confirmation",
        }
    }

    pub fn start_min(self) -> u32 {
        match self {
            Slot::Morning => 9 * 60 + 30,
            Slot::Midday => 11 * 60,
            Slot::Afternoon => 14 * 60,
        }
    }

    pub fn end_min(self) -> u32 {
        match self {
            Slot::Morning => 11 * 60,
            Slot::Midday => 14 * 60,
            Slot::Afternoon => 15 * 60 + 45,
        }
    }

    pub fn end_hm(self) -> &'static str {
        match self {
            Slot::Morning => "11:00",
            Slot::Midday => "14:00",
            Slot::Afternoon => "15:45",
        }
    }

    pub fn capacity(self) -> usize {
        match self {
            Slot::Morning => 3,
            Slot::Midday => 2,
            Slot::Afternoon => 2,
        }
    }

    pub fn index(self) -> usize {
        match self {
            Slot::Morning => 0,
            Slot::Midday => 1,
            Slot::Afternoon => 2,
        }
    }

    pub fn from_key(s: &str) -> Option<Slot> {
        match s {
            "MORNING" => Some(Slot::Morning),
            "MIDDAY" => Some(Slot::Midday),
            "AFTERNOON" => Some(Slot::Afternoon),
            _ => None,
        }
    }
}

pub fn slot_list() -> Value {
    json!([
        {"key": "MORNING", "label": "Morning", "window_et": Slot::Morning.window_et(), "desktop_hint": Slot::Morning.desktop_hint(), "plays": Slot::Morning.capacity()},
        {"key": "MIDDAY", "label": "Midday", "window_et": Slot::Midday.window_et(), "desktop_hint": Slot::Midday.desktop_hint(), "plays": Slot::Midday.capacity()},
        {"key": "AFTERNOON", "label": "Afternoon", "window_et": Slot::Afternoon.window_et(), "desktop_hint": Slot::Afternoon.desktop_hint(), "plays": Slot::Afternoon.capacity()},
    ])
}

// ---------- small accessors ----------

fn n(v: &Value, path: &[&str]) -> f64 {
    let mut cur = v;
    for key in path {
        match cur.get(*key) {
            Some(x) => cur = x,
            None => return 0.0,
        }
    }
    as_f64(cur).unwrap_or(0.0)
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

fn rp(x: f64) -> f64 {
    if x >= 10.0 {
        round_to(x, 2)
    } else {
        round_to(x, 4)
    }
}

pub fn price_str(x: f64) -> String {
    if x.abs() >= 10.0 {
        format!("{x:.2}")
    } else {
        format!("{x:.4}")
    }
}

// ---------- paths & private atomic writes ----------

pub fn playbook_dir(cfg: &Config) -> PathBuf {
    cfg.home.join("playbooks")
}

pub fn playbook_paths(cfg: &Config, session_date: &str) -> (PathBuf, PathBuf) {
    let dir = playbook_dir(cfg);
    (
        dir.join(format!("{session_date}.json")),
        dir.join(format!("{session_date}.html")),
    )
}

fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("could not create {}: {e}", parent.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
        }
    }
    let tmp = path.with_file_name(format!(
        ".{}.tmp-{}",
        path.file_name()
            .and_then(|x| x.to_str())
            .unwrap_or("playbook"),
        std::process::id()
    ));
    let result = (|| -> Result<(), String> {
        let mut f = fs::File::create(&tmp)
            .map_err(|e| format!("could not create {}: {e}", tmp.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = f.set_permissions(fs::Permissions::from_mode(0o600));
        }
        f.write_all(bytes)
            .map_err(|e| format!("could not write {}: {e}", tmp.display()))?;
        f.sync_all().ok();
        drop(f);
        fs::rename(&tmp, path).map_err(|e| format!("could not replace {}: {e}", path.display()))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

// ---------- parallel helper (scoped threads, no async runtime) ----------

pub(crate) fn parallel_map<T: Sync, R: Send>(
    items: &[T],
    workers: usize,
    f: impl Fn(&T) -> R + Sync,
) -> Vec<R> {
    if items.is_empty() {
        return Vec::new();
    }
    let workers = workers.max(1).min(items.len());
    let chunk = items.len().div_ceil(workers);
    let mut indexed: Vec<(usize, R)> = std::thread::scope(|scope| {
        let mut handles = Vec::new();
        for (ci, slice) in items.chunks(chunk).enumerate() {
            let f_ref = &f;
            handles.push(scope.spawn(move || {
                let base = ci * chunk;
                slice
                    .iter()
                    .enumerate()
                    .map(|(j, item)| (base + j, f_ref(item)))
                    .collect::<Vec<_>>()
            }));
        }
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap_or_default())
            .collect()
    });
    indexed.sort_by_key(|(i, _)| *i);
    indexed.into_iter().map(|(_, r)| r).collect()
}

// ---------- classification ----------

#[derive(Clone)]
struct Ranked {
    symbol: String,
    analysis: Value,
    is_etf: bool,
    is_inverse: bool,
    style: &'static str,
    conviction: f64,
    thesis: String,
}

#[derive(Clone)]
struct Pick {
    style: &'static str,
    conviction: f64,
    thesis: String,
}

fn best_pick(mut picks: Vec<Pick>) -> Option<Pick> {
    picks.sort_by(|a, b| {
        b.conviction
            .partial_cmp(&a.conviction)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    picks.into_iter().next()
}

/// Fetch SPY quote + 1y history and build the same market-regime object used by
/// the 7 Plays slate. Used by the additional strategies for their headers.
pub(crate) fn live_regime(cfg: &Config, http: &HttpClient, now_iso: &str) -> Value {
    match (
        crate::robinhood::quote(http, &cfg.robinhood_base, "SPY"),
        crate::robinhood::history(http, &cfg.robinhood_base, "SPY", "day", "year"),
    ) {
        (Ok(q), Ok(bars)) => match build_stock_analysis("SPY", &q, &bars, None, now_iso) {
            Ok(a) => determine_regime(Some(&a)),
            Err(_) => determine_regime(None),
        },
        _ => determine_regime(None),
    }
}

pub(crate) fn determine_regime(spy: Option<&Value>) -> Value {
    let Some(a) = spy else {
        return json!({
            "label": "CAUTIOUS",
            "notes": ["SPY data was unavailable, so the regime defaults to CAUTIOUS and inverse-ETF hedges stay off unless a play qualifies on its own."],
        });
    };
    let price = n(a, &["price"]);
    let sma20 = n(a, &["trend", "sma20"]);
    let sma50 = n(a, &["trend", "sma50"]);
    let rsi = n(a, &["rsi14"]);
    let edge = n(a, &["edge_score"]);
    let mom5 = n(a, &["momentum", "return_5d_pct"]);
    let mom1 = n(a, &["momentum", "return_1mo_pct"]);
    let label = if sma20 > 0.0 && price < sma20 && (rsi < 45.0 || (sma50 > 0.0 && sma20 < sma50)) {
        "RISK_OFF"
    } else if sma20 > 0.0
        && sma50 > 0.0
        && price > sma20
        && sma20 > sma50
        && rsi >= 45.0
        && edge >= 52.0
    {
        "RISK_ON"
    } else {
        "CAUTIOUS"
    };
    let note = format!(
        "SPY is {:.1}% {} its 20-day SMA and {:.1}% {} its 50-day SMA; RSI {:.0}, 5-day momentum {:+.1}%, 1-month {:+.1}%, composite {:.0} → {}.",
        ((price / sma20 - 1.0) * 100.0).abs(),
        if price >= sma20 { "above" } else { "below" },
        if sma50 > 0.0 { ((price / sma50 - 1.0) * 100.0).abs() } else { 0.0 },
        if price >= sma50 { "above" } else { "below" },
        rsi,
        mom5,
        mom1,
        edge,
        label
    );
    json!({
        "label": label,
        "spy": {
            "price": clean(price),
            "sma20": clean(sma20),
            "sma50": clean(sma50),
            "rsi14": round_to(rsi, 2),
            "edge_score": edge,
            "momentum_5d_pct": round_to(mom5, 2),
            "momentum_1mo_pct": round_to(mom1, 2),
            "trend_stack": s(a, &["trend", "stack"]),
            "macd_state": s(a, &["macd", "state"]),
            "volatility_annualized_pct": n(a, &["volatility_annualized_pct"]),
        },
        "notes": [note],
    })
}

fn classify_regular(
    symbol: &str,
    a: &Value,
    is_etf: bool,
    is_inverse: bool,
    regime: &str,
    spy_rsi: f64,
) -> Option<Pick> {
    let price = n(a, &["price"]);
    let edge = n(a, &["edge_score"]);
    let rsi = n(a, &["rsi14"]);
    let trend = n(a, &["score_breakdown", "trend"]);
    let range = n(a, &["range_52w", "position"]);
    let volr = n(a, &["volume", "ratio"]);
    let vol = n(a, &["volatility_annualized_pct"]);
    let sma20 = n(a, &["trend", "sma20"]);
    let sma50 = n(a, &["trend", "sma50"]);
    let sma200 = n(a, &["trend", "sma200"]);
    let macd_state = s(a, &["macd", "state"]);
    let mom1 = n(a, &["momentum", "return_1mo_pct"]);
    let mom3 = n(a, &["momentum", "return_3mo_pct"]);
    let mom5 = n(a, &["momentum", "return_5d_pct"]);
    let pctb = n(a, &["bollinger", "percent_b"]);
    let low20 = n(a, &["range_20d", "low"]);
    let high20 = n(a, &["range_20d", "high"]);
    let shift = s(a, &["momentum_shift"]);
    let vs20 = n(a, &["trend", "price_vs_sma20_pct"]);
    let vs50 = n(a, &["trend", "price_vs_sma50_pct"]);
    let vs200 = n(a, &["trend", "price_vs_sma200_pct"]);

    if is_inverse {
        if regime == "RISK_ON" {
            return None;
        }
        let above20 = sma20 > 0.0 && price > sma20;
        if !(above20 || edge >= 48.0) {
            return None;
        }
        let conv = clamp(
            50.0 + 0.28 * edge
                + if above20 { 8.0 } else { 0.0 }
                + if regime == "RISK_OFF" { 10.0 } else { 0.0 }
                + if mom5 > 0.0 { 4.0 } else { 0.0 },
            35.0,
            92.0,
        );
        let thesis = format!(
            "Market regime is {} (SPY RSI {:.0}); {} is an inverse ETF (it is built to rise when the market falls). Price is {:+.1}% vs SMA20 with 5-day momentum {:+.1}% and composite {:.0}. Use only as short-horizon portfolio insurance, sized smaller than the long plays.",
            regime, spy_rsi, symbol, if sma20 > 0.0 { (price / sma20 - 1.0) * 100.0 } else { 0.0 }, mom5, edge
        );
        return Some(Pick {
            style: "HEDGE",
            conviction: round_to(conv, 1),
            thesis,
        });
    }

    if is_etf {
        let mut picks = Vec::new();
        if rsi <= 34.0 && sma200 > 0.0 && price > sma200 && mom3 > -25.0 {
            let conv = clamp(
                55.0 + (34.0 - rsi) * 1.1 + if pctb < 0.1 { 4.0 } else { 0.0 } + 0.15 * edge,
                40.0,
                92.0,
            );
            picks.push(Pick {
                style: "ETF_OVERSOLD_BOUNCE",
                conviction: round_to(conv, 1),
                thesis: format!(
                    "ETF pullback in a longer-term uptrend: {} has RSI {:.0}, Bollinger %B {:.2}, and sits {:.1}% above its 200-day SMA with 3-month momentum {:+.1}%. Wait for stabilization above the 20-day low (${:.2}); a bounce can target the 20-day mean (${:.2}).",
                    symbol, rsi, pctb, vs200, mom3, low20, sma20
                ),
            });
        }
        if edge >= 48.0
            && rsi >= 40.0
            && ((sma50 > 0.0 && price > sma50) || (sma20 > 0.0 && price > sma20))
        {
            let conv = clamp(
                edge + 3.0
                    + if vol < 24.0 { 4.0 } else { 0.0 }
                    + if trend >= 75.0 { 3.0 } else { 0.0 },
                35.0,
                96.0,
            );
            picks.push(Pick {
                style: "ETF_TREND",
                conviction: round_to(conv, 1),
                thesis: format!(
                    "Diversified ETF trend candidate: {} scores {:.0} with RSI {:.0}, 1-month momentum {:+.1}%, price {:+.1}% vs SMA20 and SMA20 {:+.1}% vs SMA50; annualized volatility {:.1}%. ETF structure spreads single-stock risk while the plan keeps a defined stop below short-term support.",
                    symbol, edge, rsi, mom1, vs20, if sma50 > 0.0 { (sma20 / sma50 - 1.0) * 100.0 } else { 0.0 }, vol
                ),
            });
        }
        return best_pick(picks);
    }

    let mut picks = Vec::new();
    if range >= 0.88
        && (48.0..=76.0).contains(&rsi)
        && trend >= 75.0
        && sma20 > 0.0
        && price > sma20
        && mom1 > 0.0
        && (volr >= 0.9 || edge >= 65.0)
    {
        let conv = clamp(
            edge + 6.0
                + if volr >= 1.5 {
                    4.0
                } else if volr >= 1.1 {
                    2.0
                } else {
                    0.0
                }
                + if range >= 0.97 { 3.0 } else { 0.0 },
            40.0,
            98.0,
        );
        picks.push(Pick {
            style: "BREAKOUT",
            conviction: round_to(conv, 1),
            thesis: format!(
                "{} is pressing its 52-week range ({:.0}% of the high-low range) with RSI {:.0} and 1-month momentum {:+.1}%. Volume is {:.1}x its 20-day average, MACD is {}, and price is {:+.1}% vs SMA20. A volume-backed push through the 20-day high (${:.2}) confirms continuation.",
                symbol, range * 100.0, rsi, mom1, volr, macd_state, vs20, high20
            ),
        });
    }
    if edge >= 58.0
        && sma20 > 0.0
        && sma50 > 0.0
        && price > sma20
        && sma20 > sma50
        && trend >= 75.0
        && (42.0..=72.0).contains(&rsi)
        && (macd_state == "BULLISH" || matches!(shift, "ACCELERATING" | "BULLISH"))
    {
        let conv = clamp(edge + 2.0 + if volr >= 1.2 { 2.0 } else { 0.0 }, 40.0, 97.0);
        picks.push(Pick {
            style: "TREND_CONTINUATION",
            conviction: round_to(conv, 1),
            thesis: format!(
                "{} scores {:.0}/100 on the trend/momentum composite: trend {:.0}, RSI {:.0}, MACD {}, 3-month momentum {:+.1}% (1-month {:+.1}%, 5-day {:+.1}%). Price is {:+.1}% vs SMA20 and {:+.1}% vs SMA50; buying a controlled dip inside the zone keeps risk defined.",
                symbol, edge, trend, rsi, macd_state, mom3, mom1, mom5, vs20, vs50
            ),
        });
    }
    if sma20 > sma50
        && sma50 > sma200
        && sma200 > 0.0
        && price > sma200
        && (36.0..=56.0).contains(&rsi)
        && sma20 > 0.0
        && price <= sma20 * 1.035
        && price >= sma20 * 0.93
        && mom3 > -12.0
    {
        let conv = clamp(
            45.0 + 0.35 * edge
                + 12.0
                + if (40.0..=52.0).contains(&rsi) {
                    5.0
                } else {
                    0.0
                },
            40.0,
            95.0,
        );
        picks.push(Pick {
            style: "PULLBACK",
            conviction: round_to(conv, 1),
            thesis: format!(
                "{} remains in a primary uptrend (SMA20 > SMA50 > SMA200; price {:+.1}% vs SMA200) while RSI cooled to {:.0} with 1-month momentum {:+.1}%. Price is {:+.1}% vs SMA20 (${:.2}); a support hold offers a lower-risk continuation entry than chasing strength.",
                symbol, vs200, rsi, mom1, vs20, sma20
            ),
        });
    }
    if rsi <= 33.0 && sma200 > 0.0 && price > sma200 && mom3 > -30.0 && price >= low20 * 0.96 {
        let conv = clamp(
            50.0 + (34.0 - rsi) * 1.1
                + 10.0
                + if mom3 > -10.0 { 5.0 } else { 0.0 }
                + if pctb < 0.1 { 3.0 } else { 0.0 },
            40.0,
            92.0,
        );
        picks.push(Pick {
            style: "OVERSOLD_BOUNCE",
            conviction: round_to(conv, 1),
            thesis: format!(
                "{} is stretched short-term: RSI {:.0}, Bollinger %B {:.2}, yet the longer-term trend is intact (price {:+.1}% vs SMA200, 3-month momentum {:+.1}%). Watch for stabilization above the 20-day low (${:.2}) instead of catching the falling knife; a mean-reversion bounce can target the 20-day SMA (${:.2}).",
                symbol, rsi, pctb, vs200, mom3, low20, sma20
            ),
        });
    }
    best_pick(picks)
}

fn classify_fallback(symbol: &str, a: &Value) -> Pick {
    let edge = n(a, &["edge_score"]);
    let rsi = n(a, &["rsi14"]);
    let price = n(a, &["price"]);
    let sma20 = n(a, &["trend", "sma20"]);
    let range = n(a, &["range_52w", "position"]);
    let mom1 = n(a, &["momentum", "return_1mo_pct"]);
    let low20 = n(a, &["range_20d", "low"]);
    let pctb = n(a, &["bollinger", "percent_b"]);
    if sma20 > 0.0 && price >= sma20 && edge >= 32.0 {
        Pick {
            style: "TREND_WATCH",
            conviction: round_to(clamp(edge * 0.6 + 14.0 + if rsi < 70.0 { 3.0 } else { 0.0 }, 28.0, 64.0), 1),
            thesis: format!(
                "{} has no textbook setup today but grades as a relative-strength watch: composite {:.0}, RSI {:.0}, 1-month momentum {:+.1}%, 52-week range position {:.0}%. Only take it if the entry zone triggers; otherwise skip.",
                symbol, edge, rsi, mom1, range * 100.0
            ),
        }
    } else {
        Pick {
            style: "RANGE_REVERSION",
            conviction: round_to(clamp(edge * 0.5 + 22.0 + if rsi < 35.0 { 4.0 } else { 0.0 }, 28.0, 64.0), 1),
            thesis: format!(
                "{} is near the lower end of its recent range (RSI {:.0}, Bollinger %B {:.2}, 52-week range position {:.0}%). A stabilization above 20-day support (${:.2}) sets up a mean-reversion bounce with a tight stop below the low.",
                symbol, rsi, pctb, range * 100.0, low20
            ),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn try_add_candidate(
    c: &Ranked,
    chosen: &mut Vec<Ranked>,
    used: &mut HashSet<String>,
    etf_count: &mut usize,
    hedge_count: &mut usize,
    style_counts: &mut HashMap<&'static str, usize>,
    enforce_style_cap: bool,
    etf_cap: usize,
) -> bool {
    if chosen.len() >= 7 || used.contains(&c.symbol) {
        return false;
    }
    let is_hedge = c.style == "HEDGE";
    if is_hedge && *hedge_count >= 1 {
        return false;
    }
    if c.is_etf && *etf_count >= etf_cap {
        return false;
    }
    if enforce_style_cap && *style_counts.get(c.style).unwrap_or(&0) >= 3 {
        return false;
    }
    used.insert(c.symbol.clone());
    if c.is_etf {
        *etf_count += 1;
    }
    if is_hedge {
        *hedge_count += 1;
    }
    *style_counts.entry(c.style).or_insert(0) += 1;
    chosen.push(c.clone());
    true
}

fn preferred_slot(style: &str) -> Slot {
    match style {
        "BREAKOUT" | "TREND_CONTINUATION" | "HEDGE" => Slot::Morning,
        "PULLBACK" | "ETF_TREND" | "TREND_WATCH" => Slot::Midday,
        _ => Slot::Afternoon,
    }
}

fn fallback_slots(slot: Slot) -> [Slot; 3] {
    match slot {
        Slot::Morning => [Slot::Morning, Slot::Midday, Slot::Afternoon],
        Slot::Midday => [Slot::Midday, Slot::Afternoon, Slot::Morning],
        Slot::Afternoon => [Slot::Afternoon, Slot::Morning, Slot::Midday],
    }
}

/// Assign slots in conviction order, filling preferred slots first and
/// overflowing into the next available slot so every slate has 3/2/2 timing.
fn assign_slots(ranked: &[Ranked]) -> Vec<Slot> {
    let mut counts = [0usize; 3];
    let mut out: Vec<Option<Slot>> = vec![None; ranked.len()];
    for (i, c) in ranked.iter().enumerate() {
        let pref = preferred_slot(c.style);
        for slot in fallback_slots(pref) {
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

// ---------- trade plan construction ----------

/// Returns (entry_type, entry_low, entry_high, trigger, reference, stop).
fn plan_levels(a: &Value, style: &str) -> (String, f64, f64, Option<f64>, f64, f64) {
    let price = n(a, &["price"]).max(0.01);
    let atr_raw = n(a, &["atr14"]);
    let atr = if atr_raw > 0.0 {
        atr_raw
    } else {
        price * 0.025
    };
    let sma20_raw = n(a, &["trend", "sma20"]);
    let sma20 = if sma20_raw > 0.0 { sma20_raw } else { price };
    let sma50_raw = n(a, &["trend", "sma50"]);
    let sma50 = if sma50_raw > 0.0 { sma50_raw } else { sma20 };
    let high20_raw = n(a, &["range_20d", "high"]);
    let high20 = if high20_raw > 0.0 {
        high20_raw
    } else {
        price * 1.02
    };
    let low20_raw = n(a, &["range_20d", "low"]);
    let low20 = if low20_raw > 0.0 {
        low20_raw
    } else {
        price * 0.97
    };

    let (entry_type, low, high, trigger, reference, stop) = match style {
        "BREAKOUT" => {
            let trigger = if price >= high20 * 0.995 {
                (price * 1.002).max(high20 * 1.001)
            } else {
                high20 * 1.002
            };
            let low = trigger;
            let high = trigger * 1.008;
            let stop = trigger - (1.6 * atr).max(trigger * 0.02);
            (
                "STOP_BREAKOUT",
                low,
                high,
                Some(rp(trigger)),
                rp(trigger),
                rp(stop.max(trigger * 0.5)),
            )
        }
        "PULLBACK" => {
            let center = if sma20 < price && sma20 > price * 0.94 {
                sma20
            } else {
                price
            };
            let low = center - 0.35 * atr;
            let high = center + 0.25 * atr;
            let mut stop = (center - 1.6 * atr).min(sma50 * 0.985);
            stop = stop.max(center - 2.2 * atr);
            stop = stop.min(low - 0.5 * atr);
            (
                "BUY_LIMIT",
                rp(low),
                rp(high),
                None,
                rp(center),
                rp(stop.max(0.01)),
            )
        }
        "OVERSOLD_BOUNCE" | "ETF_OVERSOLD_BOUNCE" => {
            let low = low20.max(price - 0.8 * atr).min(price - 0.05 * atr);
            let high = price + 0.15 * atr;
            let reference = clamp(price, low, high);
            let stop = low - (1.2 * atr).max(low * 0.015);
            (
                "LIMIT_SUPPORT",
                rp(low),
                rp(high),
                None,
                rp(reference),
                rp(stop.max(0.01)),
            )
        }
        "RANGE_REVERSION" => {
            let low = (price - 0.45 * atr).max(low20);
            let high = price + 0.2 * atr;
            let reference = clamp(price, low, high);
            let stop = low.min(low20) - (0.8 * atr).max(price * 0.012);
            (
                "LIMIT_SUPPORT",
                rp(low),
                rp(high),
                None,
                rp(reference),
                rp(stop.max(0.01)),
            )
        }
        "TREND_CONTINUATION" | "TREND_WATCH" => {
            let low = price - 0.45 * atr;
            let high = price + 0.15 * atr;
            let stop = price - 1.8 * atr;
            (
                "BUY_LIMIT",
                rp(low),
                rp(high),
                None,
                rp(price),
                rp(stop.max(0.01)),
            )
        }
        "ETF_TREND" => {
            let low = price - 0.4 * atr;
            let high = price + 0.15 * atr;
            let stop = price - 1.6 * atr;
            (
                "BUY_LIMIT",
                rp(low),
                rp(high),
                None,
                rp(price),
                rp(stop.max(0.01)),
            )
        }
        "HEDGE" => {
            let low = price - 0.3 * atr;
            let high = price + 0.25 * atr;
            let stop = price - 1.7 * atr;
            (
                "BUY_LIMIT",
                rp(low),
                rp(high),
                None,
                rp(price),
                rp(stop.max(0.01)),
            )
        }
        _ => {
            let low = price - 0.4 * atr;
            let high = price + 0.2 * atr;
            let stop = price - 1.6 * atr;
            (
                "BUY_LIMIT",
                rp(low),
                rp(high),
                None,
                rp(price),
                rp(stop.max(0.01)),
            )
        }
    };
    // Final safety: ensure the stop is strictly below the entry zone and the
    // reference price sits inside the zone.
    let low = rp(low.min(high));
    let high = rp(high.max(low));
    let reference = rp(clamp(reference, low, high));
    let stop = rp(stop.min(low - 0.01).max(0.0001));
    (entry_type.to_string(), low, high, trigger, reference, stop)
}

fn rule_short(entry_type: &str, low: f64, high: f64, trigger: Option<f64>) -> String {
    match entry_type {
        "STOP_BREAKOUT" => format!("buy-stop only above ${}", price_str(trigger.unwrap_or(low))),
        "LIMIT_SUPPORT" => format!(
            "wait for stabilization, then buy-limit in ${}–${}",
            price_str(low),
            price_str(high)
        ),
        _ => format!("buy-limit in ${}–${}", price_str(low), price_str(high)),
    }
}

#[allow(clippy::too_many_arguments)]
fn manage_plan(
    session_date: &str,
    slot: Slot,
    stop: f64,
    reference: f64,
    t1: f64,
    t2: f64,
    sma20: f64,
    exit_by: &str,
    rule: &str,
) -> Value {
    json!([
        {
            "when": format!("Day 0 · {} ({} on {})", slot.key(), slot.window_et(), session_date),
            "do": format!("{} inside the {} window. If unfilled by {} ET, cancel the order and skip — do not chase.", capitalize(rule), slot.label(), slot.end_hm())
        },
        {
            "when": "Day 1",
            "do": format!("Hold above the stop (${}). At target 1 (${}) sell 50% and raise the stop on the remainder to breakeven (${}).", price_str(stop), price_str(t1), price_str(reference))
        },
        {
            "when": "Days 2–3",
            "do": format!("Let the remainder work toward target 2 (${}); trail the stop toward target 1. Exit early on a daily close below SMA20 (${}) or if momentum fades.", price_str(t2), price_str(sma20))
        },
        {
            "when": "Days 4–5",
            "do": "Tighten the stop; if target 2 has not been reached, be quicker to take profits or exit — do not add capital."
        },
        {
            "when": "Days 6–7 · hard time stop",
            "do": format!("Exit any remaining shares by 15:30 ET on {} (within {} calendar days of the session), even if targets were missed.", exit_by, MAX_HOLD_DAYS)
        }
    ])
}

fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) => format!("{}{}", c.to_uppercase(), chars.as_str()),
        None => String::new(),
    }
}

#[allow(clippy::too_many_arguments)]
fn style_copy(
    style: &str,
    slot: Slot,
    low: f64,
    high: f64,
    trigger: Option<f64>,
    stop: f64,
    reference: f64,
    sma20: f64,
) -> (String, String, String, String) {
    // (entry_rules, confirmation, invalidation, risk_notes)
    let win = slot.window_et();
    let tr = price_str(trigger.unwrap_or(low));
    match style {
        "BREAKOUT" => (
            format!("Buy-stop only: trigger above ${tr} on intraday strength with above-average volume. Valid only in the {win} window. Do not chase if it opens more than 3% above the trigger; skip if price breaks below ${} first.", price_str(stop)),
            format!("Price clears ${tr} with expanding volume; RSI stays below 78."),
            format!("No trigger by {} ET, or price trades below ${} before the trigger.", slot.end_hm(), price_str(stop)),
            "Failed breakouts reverse quickly and gaps can fill below the stop; size so a full stop-out costs no more than 1% of the account.".into(),
        ),
        "TREND_CONTINUATION" | "TREND_WATCH" => (
            format!("Use a buy-limit inside ${}–${} during the {win} window. Do not pay above the zone; a close below the stop invalidates the setup.", price_str(low), price_str(high)),
            "Price holds above the 20-day SMA and stays inside the zone; MACD/momentum does not roll over.".into(),
            format!("Skip if price closes below ${} or never trades inside the zone before {} ET.", price_str(stop), slot.end_hm()),
            "Earnings or news gaps can jump the stop; keep total risk to 1% of the account and check the earnings calendar before holding over the week.".into(),
        ),
        "PULLBACK" => (
            format!("Use a buy-limit in the ${}–${} support zone during the {win} window; the pullback should stabilize rather than accelerate lower.", price_str(low), price_str(high)),
            format!("Support holds and price reclaims ${}; selling volume dries up.", price_str(reference)),
            format!("Skip if price closes below ${} or selling accelerates through the zone before fill.", price_str(stop)),
            "Pullbacks can turn into trend reversals; demand the zone and honor the stop. Earnings gaps can jump the stop.".into(),
        ),
        "OVERSOLD_BOUNCE" | "ETF_OVERSOLD_BOUNCE" | "RANGE_REVERSION" => (
            format!("Wait for stabilization, then use a buy-limit in ${}–${} during the {win} window; do not catch a falling knife below the zone.", price_str(low), price_str(high)),
            format!("Reversal candle or reclaim of ${} with improving volume/breadth.", price_str(low)),
            format!("Skip if price trades below ${} before filling; a close below ${} without reclaim invalidates the bounce.", price_str(stop), price_str(low)),
            "Mean-reversion trades fail in strong downtrends; keep size smaller, avoid averaging down, and honor the stop.".into(),
        ),
        "ETF_TREND" => (
            format!("Use a buy-limit inside ${}–${} during the {win} window; don't pay above the zone.", price_str(low), price_str(high)),
            format!("Price holds above SMA20 (${}) and the zone; ETF trend remains constructive.", price_str(sma20)),
            format!("Skip if price closes below ${} or never trades inside the zone before {} ET.", price_str(stop), slot.end_hm()),
            "Diversified ETF reduces single-stock risk but can still gap; no leverage is modeled. Check sector/news risk before holding over the week.".into(),
        ),
        "HEDGE" => (
            format!("Buy-limit inside ${}–${} during the {win} window as portfolio insurance; do not chase above the zone.", price_str(low), price_str(high)),
            format!("Market weakness continues and the inverse ETF holds above SMA20 (${}).", price_str(sma20)),
            format!("Skip if price closes below ${} or the market regime flips back to RISK_ON before the window.", price_str(stop)),
            "Inverse ETFs are short-horizon hedges with daily-reset decay in choppy markets; intended for up to 7 days only and sized smaller than long plays.".into(),
        ),
        _ => (
            format!("Use a buy-limit inside ${}–${} during the {win} window. Do not chase above the zone.", price_str(low), price_str(high)),
            "Price holds above the entry zone and short-term support.".into(),
            format!("Skip if price closes below ${}.", price_str(stop)),
            "Gaps can jump the stop; size so a stop-out risks no more than 1% of the account.".into(),
        ),
    }
}

pub(crate) fn enrich_symbol(
    cfg: &Config,
    http: &HttpClient,
    symbol: &str,
    now: f64,
) -> (Value, Value) {
    let sentiment = match sentiment::stocktwits_sentiment(http, &cfg.stocktwits_base, symbol, 20) {
        Ok(v) => json!({
            "label": v["label"],
            "score": v["score"],
            "confidence": v["confidence"],
            "messages_analyzed": v["messages_analyzed"],
        }),
        Err(e) => json!({"error": e}),
    };
    let catalysts = match news::scan_catalysts(
        http,
        &cfg.google_news_base,
        &[symbol.to_string()],
        3,
        4,
        now,
    ) {
        Ok(v) => {
            let r = v["results"][0].clone();
            if r.get("error").is_some() {
                json!({"error": r["error"]})
            } else {
                let heads: Vec<Value> = r["headlines"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
                    .into_iter()
                    .take(2)
                    .map(|h| {
                        json!({
                            "title": h["title"],
                            "tags": h["tags"],
                            "tone": h["tone"],
                            "source": h["source"],
                        })
                    })
                    .collect();
                json!({
                    "tone_label": r["tone_label"],
                    "tone_score": r["tone_score"],
                    "dominant_catalysts": r["dominant_catalysts"],
                    "headlines": heads,
                })
            }
        }
        Err(e) => json!({"error": e}),
    };
    (sentiment, catalysts)
}

#[allow(clippy::too_many_arguments)]
fn build_play(
    session_date: &str,
    rank: usize,
    slot: Slot,
    c: &Ranked,
    sentiment: &Value,
    catalysts: &Value,
    generated_at: &str,
    account_size: f64,
    account_source: &str,
) -> Value {
    let a = &c.analysis;
    let price = n(a, &["price"]);
    let sma20 = n(a, &["trend", "sma20"]);
    let atr = n(a, &["atr14"]);
    let (entry_type, low, high, trigger, reference, stop) = plan_levels(a, c.style);
    let risk = (reference - stop).max(0.0001);
    let t1 = rp(reference + 1.5 * risk);
    let t2 = rp(reference + 2.5 * risk);
    let risk_actual = (reference - stop).max(0.0001);
    let stop_pct = risk_actual / reference * 100.0;
    let rr1 = (t1 - reference) / risk_actual;
    let rr2 = (t2 - reference) / risk_actual;
    let up1 = (t1 / reference - 1.0) * 100.0;
    let up2 = (t2 / reference - 1.0) * 100.0;
    let exit_by =
        date_add_days(session_date, MAX_HOLD_DAYS).unwrap_or_else(|| session_date.to_string());
    let grade = if c.conviction >= 78.0 {
        "A"
    } else if c.conviction >= 62.0 {
        "B"
    } else {
        "C"
    };
    let asset_type = if c.is_inverse {
        "INVERSE_ETF"
    } else if c.is_etf {
        "ETF"
    } else {
        "STOCK"
    };
    let direction = if c.style == "HEDGE" { "HEDGE" } else { "LONG" };
    let rule = rule_short(&entry_type, low, high, trigger);
    let (entry_rules, confirmation, invalidation, risk_notes) =
        style_copy(c.style, slot, low, high, trigger, stop, reference, sma20);
    let risk_pct = 1.0;
    let sizing_risk = clean(account_size * risk_pct / 100.0);
    let shares = clean(sizing_risk / risk_actual);
    let position_value = shares * reference;
    let entry_order_label = match entry_type.as_str() {
        "STOP_BREAKOUT" => "Buy-stop (stop order)",
        "LIMIT_SUPPORT" => "Buy-limit after stabilization",
        _ => "Buy-limit",
    };
    let paper_notional = clean((account_size * 0.25).clamp(1.0, 1000.0));
    let paper_hint = format!(
        "investor-mcp call paper_buy '{{\"symbol\":\"{}\",\"notional\":{},\"note\":\"7-plays {} #{} {}\"}}'",
        c.symbol,
        round_to(paper_notional, 0),
        session_date,
        rank,
        c.style
    );
    let snapshot_price = price;
    let snap_change = n(a, &["daily_change_pct"]);
    let quote_time = s(a, &["data", "quote_updated_at"]).to_string();
    let last_bar = s(a, &["data", "last_bar_date"]).to_string();

    json!({
        "id": format!("{}-{rank:02}", session_date),
        "rank": rank,
        "symbol": c.symbol,
        "asset_type": asset_type,
        "direction": direction,
        "style": c.style,
        "slot": slot.key(),
        "slot_label": slot.label(),
        "timing": slot.window_et(),
        "conviction": c.conviction,
        "grade": grade,
        "thesis": c.thesis,
        "entry": {
            "type": entry_type,
            "type_label": entry_order_label,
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
        "reward_risk_t1": round_to(rr1, 2),
        "reward_risk_t2": round_to(rr2, 2),
        "risk_per_share": round_to(risk_actual, 4),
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
        "horizon_days": MAX_HOLD_DAYS,
        "exit_by": exit_by,
        "hard_time_stop": format!("Exit any remaining shares by 15:30 ET on {} (within {} calendar days).", exit_by, MAX_HOLD_DAYS),
        "confirmation": confirmation,
        "invalidation": invalidation,
        "risk_notes": risk_notes,
        "management": manage_plan(session_date, slot, stop, reference, t1, t2, sma20, &exit_by, &rule),
        "conviction_factors": {
            "edge_score": n(a, &["edge_score"]),
            "signal": s(a, &["signal"]),
            "trend_score": n(a, &["score_breakdown", "trend"]),
            "momentum_score": n(a, &["score_breakdown", "momentum"]),
            "rsi14": n(a, &["rsi14"]),
            "momentum_1mo_pct": n(a, &["momentum", "return_1mo_pct"]),
            "momentum_3mo_pct": n(a, &["momentum", "return_3mo_pct"]),
            "volume_ratio": n(a, &["volume", "ratio"]),
            "volatility_annualized_pct": n(a, &["volatility_annualized_pct"]),
            "atr14": clean(atr),
            "range_52w_position": n(a, &["range_52w", "position"]),
            "trend_stack": s(a, &["trend", "stack"]),
            "macd_state": s(a, &["macd", "state"]),
            "events": a["events"].clone(),
        },
        "sentiment": sentiment,
        "catalysts": catalysts,
        "snapshot": {
            "as_of": generated_at,
            "price": clean(snapshot_price),
            "daily_change_pct": round_to(snap_change, 2),
            "quote_updated_at": quote_time,
            "last_bar_date": last_bar,
        },
        "paper_hint": paper_hint,
    })
}

// ---------- generation ----------

fn build_universe(cfg: &Config, http: &HttpClient) -> (Vec<String>, Vec<String>) {
    // Wide sector spread: liquid ETFs + the existing core + Trade
    // Intelligence's ~190-stock swing universe, then live movers/trending.
    let mut syms: Vec<String> = Vec::new();
    for s in ETF_UNIVERSE
        .iter()
        .chain(INVERSE_ETFS.iter())
        .chain(CORE_UNIVERSE.iter())
        .chain(crate::orchestrator::SWING_UNIVERSE.iter())
    {
        if let Ok(norm) = normalize_symbol(s) {
            syms.push(norm);
        }
    }
    let mut warnings: Vec<String> = Vec::new();
    for dir in ["up", "down"] {
        match robinhood::movers(http, &cfg.robinhood_base, dir, 6) {
            Ok(list) => {
                for m in list {
                    if let Some(raw) = m["symbol"].as_str() {
                        if let Ok(sym) = normalize_symbol(raw) {
                            syms.push(sym);
                        }
                    }
                }
            }
            Err(e) => warnings.push(format!("movers ({dir}) unavailable: {e}")),
        }
    }
    match sentiment::stocktwits_trending(http, &cfg.stocktwits_base, 10) {
        Ok(list) => {
            for item in list {
                if let Some(raw) = item["symbol"].as_str() {
                    if let Ok(sym) = normalize_symbol(raw) {
                        if !sym.contains('.') || CORE_UNIVERSE.contains(&sym.as_str()) {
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

/// Robinhood's public quotes endpoint accepts at most 25 symbols per call, so
/// the 7 Plays universe is fetched in chunks.
pub(crate) fn quotes_chunked(
    http: &HttpClient,
    base: &str,
    symbols: &[String],
) -> Result<(Vec<Quote>, Vec<String>), String> {
    let mut all: Vec<Quote> = Vec::new();
    let mut missing: Vec<String> = Vec::new();
    let mut first_err: Option<String> = None;
    for chunk in symbols.chunks(20) {
        match robinhood::quotes(http, base, chunk) {
            Ok((qs, m)) => {
                all.extend(qs);
                missing.extend(m);
            }
            Err(e) => {
                if first_err.is_none() {
                    first_err = Some(e);
                }
                missing.extend(chunk.iter().cloned());
            }
        }
    }
    if all.is_empty() {
        return Err(first_err.unwrap_or_else(|| "Robinhood returned no quotes".into()));
    }
    Ok((all, missing))
}

pub fn generate_playbook(
    cfg: &Config,
    http: &HttpClient,
    session_date: &str,
    now: f64,
) -> Result<Value, String> {
    let generated_at = format_iso(now);
    let (account_size, account_source) = crate::orchestrator::account_context(cfg, http);
    let max_price = crate::orchestrator::max_share_price(account_size);
    let (universe, mut warnings) = build_universe(cfg, http);
    let (quotes, missing) = quotes_chunked(http, &cfg.robinhood_base, &universe)
        .map_err(|e| format!("could not fetch Robinhood quotes for the 7 Plays universe: {e}"))?;
    if !missing.is_empty() {
        warnings.push(format!("no public quote for: {}", missing.join(", ")));
    }
    let qmap: HashMap<String, Quote> = quotes.into_iter().map(|q| (q.symbol.clone(), q)).collect();
    let items: Vec<(String, Quote)> = universe
        .iter()
        .filter_map(|s| qmap.get(s).map(|q| (s.clone(), q.clone())))
        .collect();

    let results: Vec<(String, Result<Value, String>)> = parallel_map(&items, 6, |(sym, q)| {
        let res = match robinhood::history(http, &cfg.robinhood_base, sym, "day", "year") {
            Ok(bars) => build_stock_analysis(sym, q, &bars, None, &generated_at),
            Err(e) => Err(e),
        };
        (sym.clone(), res)
    });
    let mut analyses: Vec<Value> = Vec::new();
    let mut errors: Vec<Value> = Vec::new();
    for (sym, res) in results {
        match res {
            Ok(a) => analyses.push(a),
            Err(e) => errors.push(json!({"symbol": sym, "error": e})),
        }
    }
    if analyses.len() < 7 {
        return Err(format!(
            "only {} of {} universe symbols produced usable history (need at least 7). First error: {}. Try again or check connectivity.",
            analyses.len(),
            items.len(),
            errors.first().and_then(|e| e["error"].as_str()).unwrap_or("unknown")
        ));
    }
    let spy = analyses
        .iter()
        .find(|a| s(a, &["symbol"]) == "SPY")
        .cloned();
    let spy_rsi = spy.as_ref().map(|a| n(a, &["rsi14"])).unwrap_or(50.0);
    let regime = determine_regime(spy.as_ref());
    let regime_label = s(&regime, &["label"]).to_string();

    // Classify every analyzed symbol into its best setup (if any). The
    // "volume" concept: an affordable share price lets the account hold many
    // shares, so a $1-3 move is worth real money (100 shares x $1 = $100 vs one
    // share of an $800 stock x $1 = $1). Affordable names get a ranking bonus.
    let mut pool: Vec<Ranked> = Vec::new();
    let mut expensive_skipped = 0usize;
    for a in &analyses {
        let sym = s(a, &["symbol"]).to_string();
        let price = n(a, &["price"]).max(0.01);
        let is_inv = INVERSE_ETFS.contains(&sym.as_str());
        let is_etf = ETF_UNIVERSE.contains(&sym.as_str()) || is_inv;
        if let Some(p) = classify_regular(&sym, a, is_etf, is_inv, &regime_label, spy_rsi) {
            if price > max_price {
                expensive_skipped += 1;
                continue;
            }
            let shares_in_cap =
                (account_size * crate::orchestrator::MAX_POSITION_PCT / 100.0 / price)
                    .floor()
                    .max(0.0);
            let volume_bonus = (shares_in_cap.ln_1p() * 1.5).clamp(0.0, 8.0);
            let conviction = round_to(clamp(p.conviction + volume_bonus, 0.0, 99.0), 1);
            pool.push(Ranked {
                symbol: sym,
                analysis: a.clone(),
                is_etf,
                is_inverse: is_inv,
                style: p.style,
                conviction,
                thesis: p.thesis,
            });
        }
    }
    pool.sort_by(|a, b| {
        b.conviction
            .partial_cmp(&a.conviction)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.symbol.cmp(&b.symbol))
    });

    let mut chosen: Vec<Ranked> = Vec::new();
    let mut used: HashSet<String> = HashSet::new();
    let mut etf_count = 0usize;
    let mut hedge_count = 0usize;
    let mut style_counts: HashMap<&'static str, usize> = HashMap::new();
    // Pass 1: diversification constraints (style cap 3, ETF cap 3, hedge cap 1).
    for c in &pool {
        try_add_candidate(
            c,
            &mut chosen,
            &mut used,
            &mut etf_count,
            &mut hedge_count,
            &mut style_counts,
            true,
            3,
        );
        if chosen.len() == 7 {
            break;
        }
    }
    // Pass 2: allow more of the same style if needed, ETF cap 4.
    if chosen.len() < 7 {
        for c in &pool {
            try_add_candidate(
                c,
                &mut chosen,
                &mut used,
                &mut etf_count,
                &mut hedge_count,
                &mut style_counts,
                false,
                4,
            );
            if chosen.len() == 7 {
                break;
            }
        }
    }
    // Pass 3: fallback setups for remaining analyzed symbols, ranked by edge score.
    if chosen.len() < 7 {
        let mut rest: Vec<&Value> = analyses
            .iter()
            .filter(|a| !used.contains(s(a, &["symbol"])))
            .filter(|a| !INVERSE_ETFS.contains(&s(a, &["symbol"])))
            .filter(|a| n(a, &["price"]) <= max_price)
            .collect();
        rest.sort_by(|a, b| {
            n(b, &["edge_score"])
                .partial_cmp(&n(a, &["edge_score"]))
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| s(a, &["symbol"]).cmp(s(b, &["symbol"])))
        });
        for a in rest {
            if chosen.len() >= 7 {
                break;
            }
            let sym = s(a, &["symbol"]).to_string();
            let is_etf = ETF_UNIVERSE.contains(&sym.as_str());
            let p = classify_fallback(&sym, a);
            let c = Ranked {
                symbol: sym,
                analysis: a.clone(),
                is_etf,
                is_inverse: false,
                style: p.style,
                conviction: p.conviction,
                thesis: p.thesis,
            };
            try_add_candidate(
                &c,
                &mut chosen,
                &mut used,
                &mut etf_count,
                &mut hedge_count,
                &mut style_counts,
                false,
                6,
            );
        }
    }
    // Pass 4: if affordability left fewer than seven, relax the price cap
    // rather than fail; the slate notes how many expensive names were skipped.
    if chosen.len() < 7 {
        let mut rest: Vec<&Value> = analyses
            .iter()
            .filter(|a| !used.contains(s(a, &["symbol"])))
            .filter(|a| !INVERSE_ETFS.contains(&s(a, &["symbol"])))
            .collect();
        rest.sort_by(|a, b| {
            n(b, &["edge_score"])
                .partial_cmp(&n(a, &["edge_score"]))
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| s(a, &["symbol"]).cmp(s(b, &["symbol"])))
        });
        for a in rest {
            if chosen.len() >= 7 {
                break;
            }
            let sym = s(a, &["symbol"]).to_string();
            let is_etf = ETF_UNIVERSE.contains(&sym.as_str());
            let p = classify_fallback(&sym, a);
            let c = Ranked {
                symbol: sym,
                analysis: a.clone(),
                is_etf,
                is_inverse: false,
                style: p.style,
                conviction: p.conviction,
                thesis: p.thesis,
            };
            try_add_candidate(
                &c,
                &mut chosen,
                &mut used,
                &mut etf_count,
                &mut hedge_count,
                &mut style_counts,
                false,
                6,
            );
        }
        if !chosen.is_empty() && expensive_skipped > 0 {
            warnings.push(format!(
                "only {} affordable plays fit a ${:.0} account at <= ${:.2}/share; filled the rest from pricier names",
                chosen.len().saturating_sub(expensive_skipped.min(chosen.len())),
                account_size,
                max_price
            ));
        }
    }
    if chosen.len() != 7 {
        return Err(format!(
            "could only build {} of 7 plays from {} analyzed symbols; try again later",
            chosen.len(),
            analyses.len()
        ));
    }

    // Trade Intelligence review: the app's own rules + historical replay +
    // optional blind AI second opinions decide which candidates survive and
    // replace any NO_GO with the next best candidate. This is wired into every
    // slate, not a separate checklist to review.
    let mind_on = crate::orchestrator::mind_enabled();
    let mind_ai = mind_on && crate::orchestrator::mind_ai_enabled();
    let risk_pct = 1.0;
    let mut reviews: HashMap<String, Value> = HashMap::new();
    let mut rejected: Vec<Value> = Vec::new();
    let mut replaced: Vec<Value> = Vec::new();
    if mind_on {
        let review_one = |c: &Ranked| -> Value {
            let draft = build_play(
                session_date,
                0,
                Slot::Morning,
                c,
                &json!({}),
                &json!({}),
                &generated_at,
                account_size,
                account_source,
            );
            match crate::orchestrator::review_play(
                cfg,
                http,
                session_date,
                &draft,
                Some(account_size),
                risk_pct,
                mind_ai,
                now,
            ) {
                Ok(r) => r,
                Err(e) => json!({
                    "verdict": "ADJUST",
                    "score": null,
                    "headline": format!("Trade Intelligence could not check this play: {e}"),
                    "evidence": null,
                    "evidence_text": "",
                    "checks": [],
                    "notes": [],
                    "suggestion": {"found": false, "text": "Check unavailable; play kept with caution."},
                    "research": {"status": "error", "message": e},
                    "second_opinions": [],
                    "earnings": null,
                    "checked_at_et": format_eastern(now)
                }),
            }
        };
        let initial_reviews = parallel_map(&chosen, 4, |c| (c.symbol.clone(), review_one(c)));
        let mut map: HashMap<String, Value> = initial_reviews.into_iter().collect();
        let mut attempted: HashSet<String> = HashSet::new();
        let mut accepted: Vec<Ranked> = Vec::new();
        let mut soft_rejected: Vec<(Ranked, Value)> = Vec::new();
        for c in chosen.drain(..) {
            attempted.insert(c.symbol.clone());
            let r = map.remove(&c.symbol).unwrap_or(Value::Null);
            if !crate::orchestrator::mind_keeps(&r) {
                rejected.push(json!({"symbol": c.symbol, "headline": r["headline"]}));
                if r["verdict"].as_str() != Some("NO_GO") {
                    soft_rejected.push((c, r));
                }
            } else {
                reviews.insert(c.symbol.clone(), r);
                accepted.push(c);
            }
        }
        // Replacements can come from the classified pool or from the
        // fallback classification of other affordable symbols.
        let mut replacement_pool: Vec<Ranked> = pool.clone();
        for a in &analyses {
            let sym = s(a, &["symbol"]).to_string();
            if used.contains(&sym)
                || attempted.contains(&sym)
                || replacement_pool.iter().any(|c| c.symbol == sym)
            {
                continue;
            }
            if n(a, &["price"]) > max_price || INVERSE_ETFS.contains(&sym.as_str()) {
                continue;
            }
            let is_etf = ETF_UNIVERSE.contains(&sym.as_str());
            let p = classify_fallback(&sym, a);
            replacement_pool.push(Ranked {
                symbol: sym,
                analysis: a.clone(),
                is_etf,
                is_inverse: false,
                style: p.style,
                conviction: p.conviction,
                thesis: p.thesis,
            });
        }
        replacement_pool.sort_by(|a, b| {
            b.conviction
                .partial_cmp(&a.conviction)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.symbol.cmp(&b.symbol))
        });
        let mut queue: Vec<Ranked> = replacement_pool
            .into_iter()
            .filter(|c| !used.contains(&c.symbol) && !attempted.contains(&c.symbol))
            .collect();
        let mut extra_reviewed = 0usize;
        while accepted.len() < 7 && !queue.is_empty() && extra_reviewed < 20 {
            let c = queue.remove(0);
            if !attempted.insert(c.symbol.clone()) {
                continue;
            }
            extra_reviewed += 1;
            let r = review_one(&c);
            if !crate::orchestrator::mind_keeps(&r) {
                rejected.push(json!({"symbol": c.symbol, "headline": r["headline"]}));
                if r["verdict"].as_str() != Some("NO_GO") {
                    soft_rejected.push((c, r));
                }
            } else {
                replaced.push(json!({"in": c.symbol, "verdict": r["verdict"]}));
                reviews.insert(c.symbol.clone(), r);
                accepted.push(c);
            }
        }
        // If strict screening left fewer than seven, fill from the ADJUST
        // candidates whose only problem was the historical edge (never from
        // NO_GO vetoes) so the slate still has seven conditional plans.
        let mut soft_iter = soft_rejected.into_iter();
        while accepted.len() < 7 {
            let Some((c, r)) = soft_iter.next() else {
                break;
            };
            reviews.insert(c.symbol.clone(), r);
            accepted.push(c);
        }
        chosen = accepted;
    }
    if chosen.len() != 7 {
        return Err(format!(
            "could only build {} of 7 plays after Trade Intelligence checks; try again later",
            chosen.len()
        ));
    }

    // Assign timing windows (3 morning / 2 midday / 2 afternoon) in conviction order.
    chosen.sort_by(|a, b| {
        b.conviction
            .partial_cmp(&a.conviction)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.symbol.cmp(&b.symbol))
    });
    let slots = assign_slots(&chosen);
    let mut with_slots: Vec<(Ranked, Slot)> = chosen.into_iter().zip(slots).collect();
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

    // Best-effort sentiment + catalyst enrichment for the final seven.
    let symbols: Vec<String> = with_slots.iter().map(|(c, _)| c.symbol.clone()).collect();
    let enriched: Vec<(String, (Value, Value))> = parallel_map(&symbols, 4, |sym| {
        (sym.clone(), enrich_symbol(cfg, http, sym, now))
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
        let mut play = build_play(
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
        if mind_on {
            if let Some(r) = reviews.get(&c.symbol) {
                let _ = crate::orchestrator::attach_review(
                    &mut play,
                    r,
                    Some(account_size),
                    risk_pct,
                    account_source,
                );
            }
        }
        plays.push(play);
    }

    let uniq_warnings: Vec<String> = {
        let mut seen = HashSet::new();
        warnings
            .into_iter()
            .filter(|w| seen.insert(w.clone()))
            .collect()
    };
    let weekday = parse_date(session_date)
        .map(|(y, m, d)| weekday_name(weekday_from_days(days_from_civil(y, m, d))))
        .unwrap_or("");

    let mut out = json!({
        "kind": "investor-mcp/7-plays",
        "version": PLAYBOOK_VERSION,
        "session_date": session_date,
        "session_weekday": weekday,
        "generated_at": generated_at,
        "generated_at_et": format_eastern(now),
        "timezone": "US/Eastern (America/New_York); session windows are exchange local time",
        "title": format!("7 Plays · {} {}", weekday, session_date),
        "market_regime": regime,
        "slots": slot_list(),
        "exit_policy": {
            "max_hold_calendar_days": MAX_HOLD_DAYS,
            "hard_time_stop_et": "15:30",
            "rules": [
                "Every play is conditional: if the entry does not trigger inside its assigned morning, midday or afternoon ET window, cancel and skip it — never chase.",
                "Sell 50% at target 1 and move the stop on the remainder to breakeven; trail toward target 2.",
                "Hard time stop: exit any remaining shares by 15:30 ET on the play's exit_by date (7 calendar days after the session) even if targets were missed.",
                "One new slate of 7 plays is generated per trading day; each play is sized so a stop-out risks ~1% of the account in the example."
            ]
        },
        "universe": {
            "scanned": universe.len(),
            "analyzed": analyses.len(),
            "expensive_skipped": expensive_skipped,
            "account": {
                "size": round_to(account_size, 2),
                "source": account_source,
                "max_share_price": round_to(max_price, 2),
                "min_shares": crate::orchestrator::MIN_SHARES,
                "position_cap_pct": crate::orchestrator::MAX_POSITION_PCT,
                "volume_concept": "Affordable shares let the account hold more shares, so a $1-3 move matters more than one expensive share; names priced above max_share_price are skipped when enough affordable plays exist."
            },
            "errors": errors,
            "warnings": uniq_warnings,
        },
        "mind": {
            "enabled": mind_on,
            "ai_review": mind_ai,
            "source": "Trade Intelligence (knowledge map + historical replay + blind AI second opinions)",
            "kept": plays.iter().filter(|p| p["mind"]["verdict"].as_str() != Some("NO_GO")).count(),
            "rejected": rejected,
            "replacements": replaced,
        },
        "plays": plays,
        "disclaimer": "Research plans only — not investment advice. Scans use public data and transparent technical heuristics; entries are conditional and may never trigger. Prices can gap through stops, and past price behavior does not predict future results. Verify quotes, earnings dates and resolution details with your broker before acting. No real orders are placed by investor-mcp.",
        "source": "Robinhood public quotes & daily historicals, StockTwits public stream, Google News RSS",
    });
    // Helpful for humans reading the JSON directly.
    if let Some(obj) = out.as_object_mut() {
        obj.insert(
            "how_to_read".into(),
            json!("Each play lists its timing window (ET), entry rule, stop, target 1 (sell 50%), target 2 (runner), 7-day exit_by date, sizing example and day-by-day management. See `investor-mcp playbook` for the live status/action per play or open the rendered HTML."),
        );
    }
    Ok(out)
}

// ---------- review / live action ----------

pub fn session_status(session_date: &str, now: f64) -> &'static str {
    let et = eastern_time(now);
    if session_date > et.date.as_str() {
        return "PRE_SESSION";
    }
    if session_date < et.date.as_str() {
        return "PAST_SESSION";
    }
    if et.minutes_of_day < 9 * 60 + 30 {
        "PRE_MARKET"
    } else if et.minutes_of_day < 16 * 60 {
        "MARKET_OPEN"
    } else {
        "AFTER_CLOSE"
    }
}

pub fn session_status_label(status: &str) -> &'static str {
    match status {
        "PRE_SESSION" => "PRE-SESSION · NEXT SESSION PLAN",
        "PRE_MARKET" => "PRE-MARKET",
        "MARKET_OPEN" => "MARKET OPEN",
        "AFTER_CLOSE" => "AFTER CLOSE",
        "PAST_SESSION" => "PAST SESSION",
        _ => "SESSION",
    }
}

fn live_status(play: &Value, quote: Option<&Quote>, session_state: &str, now: f64) -> Value {
    let et = eastern_time(now);
    let id = s(play, &["id"]).to_string();
    let rank = play["rank"].as_u64().unwrap_or(0);
    let symbol = s(play, &["symbol"]).to_string();
    let slot = Slot::from_key(s(play, &["slot"])).unwrap_or(Slot::Morning);
    let timing = slot.window_et();
    let exit_by = s(play, &["exit_by"]).to_string();
    let entry_type = s(play, &["entry", "type"]).to_string();
    let low = n(play, &["entry", "low"]);
    let high = n(play, &["entry", "high"]);
    let trigger = play["entry"]["trigger"].as_f64();
    let reference = n(play, &["entry", "reference"]);
    let stop = n(play, &["stop"]);
    let t1 = n(play, &["target_1"]);
    let t2 = n(play, &["target_2"]);
    let rule = s(play, &["entry", "rule_short"]).to_string();
    let current = quote.map(|q| q.price);
    let change_pct = quote.map(|q| q.change_pct());
    let quote_time = quote.map(|q| q.updated_at.clone());
    let session_date = play["id"].as_str().unwrap_or("").get(0..10).unwrap_or("");

    let (status, action): (&str, String) = if session_state == "PAST_SESSION" {
        (
            "PAST_SESSION",
            format!(
                "This slate was generated for {session_date}. Run today's playbook for fresh plays. If you still hold a position from this plan, honor the stop (${}), targets (${} / ${}) and exit by {}.",
                price_str(stop), price_str(t1), price_str(t2), exit_by
            ),
        )
    } else if session_state == "PRE_SESSION" || session_date > et.date.as_str() {
        (
            "SCHEDULED",
            format!(
                "Scheduled for {} ({}) on {}. No action until the {} window opens. Prepare any order then; do not enter before the window.",
                slot.label(), timing, session_date, slot.label()
            ),
        )
    } else {
        match current {
            None => (
                "UNKNOWN",
                "Live quote unavailable — use the plan levels manually and check your broker before acting.".to_string(),
            ),
            Some(price) => {
                if price <= stop {
                    (
                        "STOP_HIT",
                        format!(
                            "IF IN: exit now — ${} is at/below the ${} stop; the setup is invalidated. IF FLAT: skip this play.",
                            price_str(price), price_str(stop)
                        ),
                    )
                } else if price >= t2 {
                    (
                        "TARGET_2_HIT",
                        format!(
                            "IF IN: take the remaining profit / exit — ${} has reached target 2 (${}); do not chase further. IF FLAT: no entry now.",
                            price_str(price), price_str(t2)
                        ),
                    )
                } else if price >= t1 {
                    (
                        "TARGET_1_HIT",
                        format!(
                            "IF IN: sell 50% at target 1 (${}) and move the stop on the rest to breakeven (${}); trail toward target 2 (${}). IF FLAT: no chase above the entry zone.",
                            price_str(t1), price_str(reference), price_str(t2)
                        ),
                    )
                } else if et.minutes_of_day > slot.end_min() {
                    (
                        "WINDOW_CLOSED",
                        format!(
                            "The {} window closed at {} ET — no new entry today. IF FLAT: cancel any resting order and wait for tomorrow's slate. IF IN: hold above ${}; targets ${} / ${}; hard exit by {}.",
                            slot.label(), slot.end_hm(), price_str(stop), price_str(t1), price_str(t2), exit_by
                        ),
                    )
                } else if et.minutes_of_day < slot.start_min() {
                    (
                        "UPCOMING",
                        format!(
                            "Wait for the {} window ({}). Then: {}.",
                            slot.label(), timing, rule
                        ),
                    )
                } else {
                    match entry_type.as_str() {
                        "STOP_BREAKOUT" => {
                            let tr = trigger.unwrap_or(low);
                            if price >= tr {
                                (
                                    "ENTRY_TRIGGERED",
                                    format!(
                                        "TRIGGER HIT: ${} is above the ${} buy-stop. IF FLAT: enter now per plan (stop ${}, target 1 ${}, target 2 ${}); avoid chasing if already >3% above the trigger. IF IN: hold.",
                                        price_str(price), price_str(tr), price_str(stop), price_str(t1), price_str(t2)
                                    ),
                                )
                            } else {
                                (
                                    "WAIT_TRIGGER",
                                    format!(
                                        "Window open: waiting for price to clear the ${} trigger (now ${}); do not anticipate. If it has not triggered by {} ET, skip today.",
                                        price_str(tr), price_str(price), slot.end_hm()
                                    ),
                                )
                            }
                        }
                        _ => {
                            if price >= low && price <= high {
                                (
                                    "IN_ZONE",
                                    format!(
                                        "Price ${} is inside the ${}–${} entry zone. IF FLAT: buy limit per plan now (stop ${}, target 1 ${}, target 2 ${}); do not pay above ${}. IF IN: hold. Window closes {} ET.",
                                        price_str(price), price_str(low), price_str(high), price_str(stop), price_str(t1), price_str(t2), price_str(high), slot.end_hm()
                                    ),
                                )
                            } else if price > high {
                                (
                                    "WAIT_PULLBACK",
                                    format!(
                                        "Price ${} is above the ${}–${} entry zone — wait for a pullback; do not chase. No fill by {} ET means skip today.",
                                        price_str(price), price_str(low), price_str(high), slot.end_hm()
                                    ),
                                )
                            } else {
                                (
                                    "BELOW_ZONE",
                                    format!(
                                        "Price ${} is below the ${} entry zone but above the ${} stop — wait for stabilization and a reclaim of ${}; skip if price loses ${}. Window closes {} ET.",
                                        price_str(price), price_str(low), price_str(stop), price_str(low), price_str(stop), slot.end_hm()
                                    ),
                                )
                            }
                        }
                    }
                }
            }
        }
    };

    let distances = match current {
        Some(price) => json!({
            "move_to_stop_pct": round_to((stop / price - 1.0) * 100.0, 2),
            "move_to_target_1_pct": round_to((t1 / price - 1.0) * 100.0, 2),
            "move_to_target_2_pct": round_to((t2 / price - 1.0) * 100.0, 2),
        }),
        None => Value::Null,
    };

    json!({
        "id": id,
        "rank": rank,
        "symbol": symbol,
        "slot": slot.key(),
        "timing": timing,
        "status": status,
        "action_now": action,
        "current_price": current.map(clean),
        "change_pct": change_pct.map(|x| round_to(x, 2)),
        "quote_updated_at": quote_time,
        "entry_low": low,
        "entry_high": high,
        "trigger": trigger,
        "reference": reference,
        "stop": stop,
        "target_1": t1,
        "target_2": t2,
        "exit_by": exit_by,
        "distances_pct": distances,
    })
}

pub fn review_playbook(
    playbook: &Value,
    http: &HttpClient,
    robinhood_base: &str,
    now: f64,
) -> Value {
    let session_date = s(playbook, &["session_date"]).to_string();
    let session_state = session_status(&session_date, now);
    let plays = playbook["plays"].as_array().cloned().unwrap_or_default();
    let symbols: Vec<String> = plays
        .iter()
        .filter_map(|p| p["symbol"].as_str().map(|x| x.to_string()))
        .collect();
    let mut quotes: HashMap<String, Quote> = HashMap::new();
    let mut errors: Vec<String> = Vec::new();
    if !symbols.is_empty() {
        match robinhood::quotes(http, robinhood_base, &symbols) {
            Ok((qs, missing)) => {
                for q in qs {
                    quotes.insert(q.symbol.clone(), q);
                }
                if !missing.is_empty() {
                    errors.push(format!("no quote returned for: {}", missing.join(", ")));
                }
            }
            Err(e) => errors.push(format!("live quote fetch failed: {e}")),
        }
    }
    let mut rows: Vec<Value> = Vec::new();
    let mut counts: Map<String, Value> = Map::new();
    for p in &plays {
        let sym = s(p, &["symbol"]);
        let q = quotes.get(sym);
        let row = live_status(p, q, session_state, now);
        let key = row["status"].as_str().unwrap_or("UNKNOWN").to_string();
        let c = counts.get(&key).and_then(|v| v.as_u64()).unwrap_or(0) + 1;
        counts.insert(key, json!(c));
        rows.push(row);
    }
    let summary = counts
        .iter()
        .map(|(k, v)| format!("{v} {k}"))
        .collect::<Vec<_>>()
        .join(" · ");
    json!({
        "session_date": session_date,
        "as_of": format_iso(now),
        "as_of_et": format_eastern(now),
        "session_status": session_state,
        "session_status_label": session_status_label(session_state),
        "quotes_available": !quotes.is_empty(),
        "summary": summary,
        "status_counts": counts,
        "plays": rows,
        "errors": errors,
        "note": "Status is derived from the latest public Robinhood last price vs the plan levels and the US/Eastern clock. It does NOT know whether you actually entered, so follow the IF FLAT / IF IN branches. Heuristic research, not investment advice; no real orders.",
    })
}

// ---------- bundle: load or generate, review, render, persist ----------

pub struct PlaybookBundle {
    pub playbook: Value,
    pub review: Value,
    pub research: Option<Value>,
    pub generated: bool,
    pub session_date: String,
    pub json_path: PathBuf,
    pub html_path: PathBuf,
}

/// Re-render and persist `{session_date}.html` + `latest.html`, optionally with
/// AI research attached.
pub fn save_html(
    cfg: &Config,
    playbook: &Value,
    review: &Value,
    research: Option<&Value>,
) -> Result<PathBuf, String> {
    let session_date = s(playbook, &["session_date"]);
    let (_, html_path) = playbook_paths(cfg, session_date);
    let html = crate::playbook_html::render_html(playbook, review, research, false);
    write_private(&html_path, html.as_bytes())?;
    let latest = playbook_dir(cfg).join("latest.html");
    write_private(&latest, html.as_bytes())?;
    Ok(html_path)
}

pub fn load_or_generate(
    cfg: &Config,
    http: &HttpClient,
    refresh: bool,
    now: f64,
) -> Result<PlaybookBundle, String> {
    let (session_date, _is_today) = next_session_date(now);
    let (json_path, html_path) = playbook_paths(cfg, &session_date);
    let mut generated = false;
    let mut playbook: Option<Value> = None;
    if !refresh && json_path.exists() {
        if let Ok(text) = fs::read_to_string(&json_path) {
            if let Ok(v) = serde_json::from_str::<Value>(&text) {
                let same_day = s(&v, &["session_date"]) == session_date;
                let seven = v["plays"].as_array().map(|a| a.len()) == Some(7);
                if same_day && seven {
                    playbook = Some(v);
                }
            }
        }
    }
    let playbook = match playbook {
        Some(p) => p,
        None => {
            generated = true;
            let pb = generate_playbook(cfg, http, &session_date, now)?;
            let body = serde_json::to_string_pretty(&pb)
                .map_err(|e| format!("could not serialize playbook: {e}"))?;
            write_private(&json_path, body.as_bytes())?;
            pb
        }
    };
    let _ = crate::performance::record_slate(cfg, "seven_plays", &playbook);
    let review = review_playbook(&playbook, http, &cfg.robinhood_base, now);
    let research = crate::research::load_cached_research(cfg, &playbook);
    save_html(cfg, &playbook, &review, research.as_ref())?;
    Ok(PlaybookBundle {
        playbook,
        review,
        research,
        generated,
        session_date,
        json_path,
        html_path,
    })
}

/// Load an existing slate for the current/next session without generating or
/// modifying anything. Used by `ask_models` / `model_strategy` for optional context.
pub fn load_existing(cfg: &Config, now: f64) -> Option<Value> {
    let (session_date, _) = next_session_date(now);
    let (json_path, _) = playbook_paths(cfg, &session_date);
    let text = fs::read_to_string(json_path).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    if s(&v, &["session_date"]) != session_date || v["plays"].as_array().map(|a| a.len()) != Some(7)
    {
        return None;
    }
    Some(v)
}

// Keep `now_unix` import useful for CLI/tools that want the current time.
pub fn current_unix() -> f64 {
    now_unix()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::indicators::Bar;
    use crate::robinhood::Quote;

    fn make_bars(closes: &[f64]) -> Vec<Bar> {
        closes
            .iter()
            .enumerate()
            .map(|(i, &c)| Bar {
                date: {
                    let (y, m, d) = crate::util::civil_from_days(20_000 + i as i64);
                    format!("{y:04}-{m:02}-{d:02}")
                },
                open: c - 0.5,
                high: c + 1.0,
                low: c - 1.0,
                close: c,
                volume: if i + 1 == closes.len() {
                    2_000_000.0
                } else {
                    1_000_000.0
                },
            })
            .collect()
    }

    fn analysis_for(closes: &[f64]) -> Value {
        let bars = make_bars(closes);
        let last = closes[closes.len() - 1];
        let q = Quote {
            symbol: "TEST".into(),
            price: last,
            bid: last - 0.02,
            ask: last + 0.02,
            previous_close: closes[closes.len() - 2],
            extended_hours_price: None,
            updated_at: "2026-12-26T21:00:00Z".into(),
            venue_trade_time: None,
            trading_halted: false,
            has_traded: true,
        };
        build_stock_analysis("TEST", &q, &bars, None, "2026-12-26T21:00:00Z").unwrap()
    }

    #[test]
    fn slots_sum_to_seven_and_assign_3_2_2() {
        assert_eq!(
            Slot::Morning.capacity() + Slot::Midday.capacity() + Slot::Afternoon.capacity(),
            7
        );
        // Seven breakout-style (morning-preferred) candidates overflow into midday/afternoon.
        let ranked: Vec<Ranked> = (0..7)
            .map(|i| Ranked {
                symbol: format!("S{i}"),
                analysis: json!({}),
                is_etf: false,
                is_inverse: false,
                style: "BREAKOUT",
                conviction: 90.0 - i as f64,
                thesis: String::new(),
            })
            .collect();
        let slots = assign_slots(&ranked);
        assert_eq!(slots.iter().filter(|s| **s == Slot::Morning).count(), 3);
        assert_eq!(slots.iter().filter(|s| **s == Slot::Midday).count(), 2);
        assert_eq!(slots.iter().filter(|s| **s == Slot::Afternoon).count(), 2);
        // Highest conviction gets the preferred slot.
        assert_eq!(slots[0], Slot::Morning);
        // Afternoon-preferring names fill afternoon when available.
        let ranked2: Vec<Ranked> = (0..7)
            .map(|i| Ranked {
                symbol: format!("A{i}"),
                analysis: json!({}),
                is_etf: false,
                is_inverse: false,
                style: if i < 2 { "BREAKOUT" } else { "RANGE_REVERSION" },
                conviction: 80.0 - i as f64,
                thesis: String::new(),
            })
            .collect();
        let slots2 = assign_slots(&ranked2);
        assert_eq!(slots2.iter().filter(|s| **s == Slot::Afternoon).count(), 2);
        assert_eq!(slots2.iter().filter(|s| **s == Slot::Morning).count(), 3);
    }

    #[test]
    fn trade_plans_are_well_formed_for_every_style() {
        let uptrend: Vec<f64> = (0..240)
            .map(|i| 100.0 + i as f64 * 0.2 + (i as f64 * 0.5).sin() * 3.0)
            .collect();
        let a = analysis_for(&uptrend);
        for style in CONVICTION_STYLES {
            let (entry_type, low, high, trigger, reference, stop) = plan_levels(&a, style);
            assert!(low > 0.0 && high > 0.0, "{style}");
            assert!(low <= high, "{style}: {low} > {high}");
            assert!(stop < low, "{style}: stop {stop} not below entry low {low}");
            assert!(
                reference >= low && reference <= high,
                "{style}: ref {reference} outside [{low},{high}]"
            );
            if entry_type == "STOP_BREAKOUT" {
                let t = trigger.expect("breakout trigger");
                assert!(t >= low && t <= high, "{style}: trigger {t} outside zone");
            } else {
                assert!(trigger.is_none(), "{style}");
            }
            let risk = reference - stop;
            assert!(risk > 0.0, "{style}");
        }
    }

    fn synth(price: f64, edge: f64, trend: f64, rsi: f64) -> Value {
        json!({
            "price": price, "edge_score": edge, "direction": "MIXED",
            "rsi14": rsi,
            "score_breakdown": {"trend": trend, "momentum": edge},
            "range_52w": {"position": 0.6, "low": price * 0.6, "high": price * 1.1},
            "range_20d": {"low": price * 0.95, "high": price * 1.03},
            "volume": {"ratio": 1.0},
            "volatility_annualized_pct": 25.0,
            "trend": {"sma20": price * 0.97, "sma50": price * 0.90, "sma200": price * 0.80, "stack": "BULLISH",
                       "price_vs_sma20_pct": 3.1, "price_vs_sma50_pct": 11.1, "price_vs_sma200_pct": 25.0},
            "macd": {"state": "BULLISH", "histogram": 0.5, "macd": 0.2, "signal": 0.1},
            "momentum": {"return_1mo_pct": 5.0, "return_3mo_pct": 12.0, "return_5d_pct": 1.5},
            "bollinger": {"percent_b": 0.55, "mid": price, "upper": price * 1.05, "lower": price * 0.95},
            "momentum_shift": "BULLISH", "events": []
        })
    }

    #[test]
    fn classify_styles_from_synthetic_metrics() {
        // Breakout: near 52w high, trend 100, RSI 62, volume confirmation, positive momentum.
        let mut a = synth(100.0, 70.0, 100.0, 62.0);
        a["range_52w"]["position"] = json!(0.95);
        a["volume"]["ratio"] = json!(1.6);
        let p = classify_regular("AAA", &a, false, false, "RISK_ON", 55.0).unwrap();
        assert_eq!(p.style, "BREAKOUT");
        assert!(p.conviction > 75.0);

        // Trend continuation: lower range position but strong trend/momentum.
        let mut a2 = synth(100.0, 66.0, 100.0, 58.0);
        a2["range_52w"]["position"] = json!(0.55);
        a2["volume"]["ratio"] = json!(0.95);
        let p2 = classify_regular("BBB", &a2, false, false, "RISK_ON", 55.0).unwrap();
        assert_eq!(p2.style, "TREND_CONTINUATION");
        assert!(p2.conviction > 60.0);

        // Pullback: primary uptrend but price dipped below SMA20 and RSI cooled.
        let mut a3 = synth(99.0, 50.0, 75.0, 46.0);
        a3["trend"]["sma20"] = json!(100.0);
        a3["trend"]["sma50"] = json!(94.0);
        a3["trend"]["sma200"] = json!(85.0);
        a3["macd"]["state"] = json!("BEARISH");
        a3["momentum"]["return_3mo_pct"] = json!(4.0);
        let p3 = classify_regular("CCC", &a3, false, false, "CAUTIOUS", 48.0).unwrap();
        assert_eq!(p3.style, "PULLBACK");
        assert!(p3.conviction > 65.0);

        // Oversold bounce: RSI 26, long-term uptrend intact, price near 20-day low.
        let mut a4 = synth(105.0, 42.0, 50.0, 26.0);
        a4["range_52w"]["position"] = json!(0.2);
        a4["trend"]["sma20"] = json!(112.0);
        a4["trend"]["sma50"] = json!(108.0);
        a4["trend"]["sma200"] = json!(100.0);
        a4["bollinger"]["percent_b"] = json!(0.03);
        a4["momentum"]["return_3mo_pct"] = json!(-12.0);
        a4["range_20d"]["low"] = json!(104.0);
        let p4 = classify_regular("DDD", &a4, false, false, "CAUTIOUS", 40.0).unwrap();
        assert_eq!(p4.style, "OVERSOLD_BOUNCE");
        assert!(p4.conviction > 60.0);

        // ETF trend.
        let a5 = synth(100.0, 60.0, 100.0, 55.0);
        let p5 = classify_regular("XLK", &a5, true, false, "RISK_ON", 55.0).unwrap();
        assert_eq!(p5.style, "ETF_TREND");
        // Inverse ETF only when regime is not RISK_ON.
        assert!(classify_regular("SH", &a5, true, true, "RISK_ON", 60.0).is_none());
        let hedge = classify_regular("SH", &a5, true, true, "RISK_OFF", 35.0).unwrap();
        assert_eq!(hedge.style, "HEDGE");
        assert!(hedge.conviction > 55.0);
    }

    #[test]
    fn classify_picks_breakout_trend_and_oversold_appropriately() {
        // Steady uptrend: should produce a long technical setup.
        let uptrend: Vec<f64> = (0..240)
            .map(|i| 100.0 + i as f64 * 0.3 + (i as f64 * 0.8).sin() * 4.0)
            .collect();
        let a = analysis_for(&uptrend);
        let p = classify_regular("TEST", &a, false, false, "RISK_ON", 55.0).expect("pick");
        assert!(matches!(
            p.style,
            "BREAKOUT" | "TREND_CONTINUATION" | "PULLBACK"
        ));
        assert!(p.conviction > 35.0);

        // Long uptrend then sharp 2-week selloff: RSI low but above SMA200 -> oversold bounce or fallback.
        let mut closes: Vec<f64> = (0..220).map(|i| 80.0 + i as f64 * 0.4).collect();
        closes.extend((0..20).map(|i| 168.0 - i as f64 * 2.6 + ((i as f64) * 0.9).sin() * 1.2));
        let b = analysis_for(&closes);
        let rsi = n(&b, &["rsi14"]);
        assert!(rsi < 40.0, "rsi={rsi}");
        let pb = classify_regular("TEST", &b, false, false, "CAUTIOUS", 45.0);
        if let Some(p) = pb {
            assert!(matches!(
                p.style,
                "OVERSOLD_BOUNCE" | "RANGE_REVERSION" | "TREND_WATCH"
            ));
        }
    }

    #[test]
    fn regime_labels_follow_spy_trend() {
        let up: Vec<f64> = (0..240)
            .map(|i| 100.0 + i as f64 * 0.25 + (i as f64 * 0.6).sin() * 2.0)
            .collect();
        let a = analysis_for(&up);
        let r = determine_regime(Some(&a));
        assert!(matches!(s(&r, &["label"]), "RISK_ON" | "CAUTIOUS"));
        let mut down: Vec<f64> = (0..200).map(|i| 200.0 - i as f64 * 0.3).collect();
        down.extend((0..40).map(|i| 140.0 - i as f64 * 1.2 + (i as f64 * 0.7).sin() * 1.5));
        let b = analysis_for(&down);
        let r2 = determine_regime(Some(&b));
        assert_eq!(s(&r2, &["label"]), "RISK_OFF");
        assert_eq!(determine_regime(None)["label"], "CAUTIOUS");
    }

    #[test]
    fn session_status_and_time_windows() {
        let mon_1000 = crate::util::parse_iso_unix("2026-12-28T15:00:00Z").unwrap();
        assert_eq!(session_status("2026-12-28", mon_1000), "MARKET_OPEN");
        assert_eq!(session_status("2026-12-29", mon_1000), "PRE_SESSION");
        assert_eq!(session_status("2026-12-25", mon_1000), "PAST_SESSION");
        let mon_0800 = crate::util::parse_iso_unix("2026-12-28T13:00:00Z").unwrap();
        assert_eq!(session_status("2026-12-28", mon_0800), "PRE_MARKET");
        let mon_1700 = crate::util::parse_iso_unix("2026-12-28T22:00:00Z").unwrap();
        assert_eq!(session_status("2026-12-28", mon_1700), "AFTER_CLOSE");
        assert_eq!(Slot::from_key("MIDDAY"), Some(Slot::Midday));
        assert_eq!(Slot::from_key("NOPE"), None);
    }

    #[test]
    fn review_logic_triggers_stop_target_zone_and_windows() {
        let mon = crate::util::parse_iso_unix("2026-12-28T15:00:00Z").unwrap(); // 10:00 ET Monday
        let play = json!({
            "id": "2026-12-28-01", "rank": 1, "symbol": "TEST", "slot": "MORNING", "slot_label": "Morning",
            "exit_by": "2027-01-04",
            "entry": {"type": "STOP_BREAKOUT", "low": 101.0, "high": 102.0, "trigger": 101.0, "reference": 101.0, "rule_short": "buy-stop only above $101.00"},
            "stop": 97.0, "target_1": 107.0, "target_2": 111.0
        });
        let quote = |price: f64| Quote {
            symbol: "TEST".into(),
            price,
            bid: price - 0.01,
            ask: price + 0.01,
            previous_close: price,
            extended_hours_price: None,
            updated_at: "2026-12-28T15:00:00Z".into(),
            venue_trade_time: None,
            trading_halted: false,
            has_traded: true,
        };
        let r = live_status(&play, Some(&quote(100.0)), "MARKET_OPEN", mon);
        assert_eq!(r["status"], "WAIT_TRIGGER");
        let r = live_status(&play, Some(&quote(101.5)), "MARKET_OPEN", mon);
        assert_eq!(r["status"], "ENTRY_TRIGGERED");
        let r = live_status(&play, Some(&quote(96.0)), "MARKET_OPEN", mon);
        assert_eq!(r["status"], "STOP_HIT");
        let r = live_status(&play, Some(&quote(107.5)), "MARKET_OPEN", mon);
        assert_eq!(r["status"], "TARGET_1_HIT");
        let r = live_status(&play, Some(&quote(111.5)), "MARKET_OPEN", mon);
        assert_eq!(r["status"], "TARGET_2_HIT");
        // 10:00 ET is before the Midday window.
        let mut midday = play.clone();
        midday["slot"] = json!("MIDDAY");
        let r = live_status(&midday, Some(&quote(100.0)), "MARKET_OPEN", mon);
        assert_eq!(r["status"], "UPCOMING");
        // 15:00 ET is after the Morning window closed.
        let mon_1500 = crate::util::parse_iso_unix("2026-12-28T20:00:00Z").unwrap();
        let r = live_status(&play, Some(&quote(100.0)), "MARKET_OPEN", mon_1500);
        assert_eq!(r["status"], "WINDOW_CLOSED");
        // Future session -> scheduled.
        let r = live_status(&play, Some(&quote(100.0)), "PRE_SESSION", mon);
        assert_eq!(r["status"], "SCHEDULED");
        // Limit entry in zone / above zone / below zone.
        let mut limit = play.clone();
        limit["entry"] = json!({"type": "BUY_LIMIT", "low": 99.0, "high": 100.0, "reference": 99.5, "rule_short": "buy-limit in $99.00–$100.00"});
        let r = live_status(&limit, Some(&quote(99.5)), "MARKET_OPEN", mon);
        assert_eq!(r["status"], "IN_ZONE");
        let r = live_status(&limit, Some(&quote(100.5)), "MARKET_OPEN", mon);
        assert_eq!(r["status"], "WAIT_PULLBACK");
        let r = live_status(&limit, Some(&quote(98.5)), "MARKET_OPEN", mon);
        assert_eq!(r["status"], "BELOW_ZONE");
    }

    #[test]
    fn private_write_creates_owner_only_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("playbooks").join("x.json");
        write_private(&path, b"{\"ok\":true}").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "{\"ok\":true}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
    }

    #[test]
    fn parallel_map_preserves_order() {
        let items: Vec<usize> = (0..10).collect();
        let out = parallel_map(&items, 4, |x| x * 2);
        let vals: Vec<usize> = out;
        assert_eq!(vals, vec![0, 2, 4, 6, 8, 10, 12, 14, 16, 18]);
    }
}
