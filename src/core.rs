//! Core systematic portfolio strategies (research models):
//! - Multi-Factor Rotation (momentum / trend / low-volatility across sectors & broad ETFs)
//! - Risk Parity + Dual Momentum (inverse-vol weights on assets passing absolute/relative momentum)
//! - Income & Hedge Overlay (defensive income ETFs + TLT/GLD hedge sleeve, risk-on/off regime)
//!
//! These are transparent, long-only ETF models computed from public daily bars and
//! monthly-rebalanced in a simple backtest. They are research only — not JPMorgan
//! proprietary strategies, not investment advice, and they never place orders.

use crate::config::Config;
use crate::http::HttpClient;
use crate::indicators::{max_drawdown, mean, std_dev};
use crate::robinhood;
use crate::util::{format_eastern, format_iso, now_iso, round_to, write_private_atomic};
use serde_json::{json, Value};
use std::collections::HashMap;

pub const CORE_STRATEGIES_ID: &str = "core_strategies";
const WARMUP: usize = 127;
const REBALANCE_DAYS: usize = 21;
const FEE_BPS: f64 = 5.0;

#[derive(Clone, Copy)]
struct Asset {
    symbol: &'static str,
    name: &'static str,
    class: &'static str,
}

const FACTOR_UNIVERSE: &[Asset] = &[
    Asset {
        symbol: "SPY",
        name: "S&P 500 ETF",
        class: "US large cap",
    },
    Asset {
        symbol: "QQQ",
        name: "Nasdaq-100 ETF",
        class: "US growth",
    },
    Asset {
        symbol: "IWM",
        name: "Russell 2000 ETF",
        class: "US small cap",
    },
    Asset {
        symbol: "XLK",
        name: "Technology Select Sector",
        class: "Sector · tech",
    },
    Asset {
        symbol: "XLF",
        name: "Financial Select Sector",
        class: "Sector · financials",
    },
    Asset {
        symbol: "XLE",
        name: "Energy Select Sector",
        class: "Sector · energy",
    },
    Asset {
        symbol: "XLV",
        name: "Health Care Select Sector",
        class: "Sector · health care",
    },
    Asset {
        symbol: "XLY",
        name: "Consumer Discretionary Select Sector",
        class: "Sector · discretionary",
    },
    Asset {
        symbol: "XLP",
        name: "Consumer Staples Select Sector",
        class: "Sector · staples",
    },
    Asset {
        symbol: "XLI",
        name: "Industrial Select Sector",
        class: "Sector · industrials",
    },
    Asset {
        symbol: "XLU",
        name: "Utilities Select Sector",
        class: "Sector · utilities",
    },
];

const RISK_PARITY_UNIVERSE: &[Asset] = &[
    Asset {
        symbol: "SPY",
        name: "S&P 500 ETF",
        class: "US large-cap equity",
    },
    Asset {
        symbol: "IWM",
        name: "Russell 2000 ETF",
        class: "US small-cap equity",
    },
    Asset {
        symbol: "TLT",
        name: "20+ Year Treasury Bond ETF",
        class: "Long Treasuries",
    },
    Asset {
        symbol: "GLD",
        name: "Gold Trust",
        class: "Gold",
    },
    Asset {
        symbol: "XLU",
        name: "Utilities Select Sector",
        class: "Defensive equity",
    },
];

const INCOME_CANDIDATES: &[Asset] = &[
    Asset {
        symbol: "SCHD",
        name: "Schwab US Dividend Equity ETF",
        class: "Dividend quality",
    },
    Asset {
        symbol: "JEPI",
        name: "JPMorgan Equity Premium Income ETF",
        class: "Covered-call / options income",
    },
    Asset {
        symbol: "JEPQ",
        name: "JPMorgan Nasdaq Equity Premium Income ETF",
        class: "Covered-call / options income",
    },
    Asset {
        symbol: "QYLD",
        name: "Global X Nasdaq 100 Covered Call ETF",
        class: "Covered-call income",
    },
    Asset {
        symbol: "XLP",
        name: "Consumer Staples Select Sector",
        class: "Defensive equity",
    },
    Asset {
        symbol: "XLV",
        name: "Health Care Select Sector",
        class: "Defensive equity",
    },
    Asset {
        symbol: "XLU",
        name: "Utilities Select Sector",
        class: "Defensive equity",
    },
];

const INCOME_OVERLAY_EXTRA: &[Asset] = &[
    Asset {
        symbol: "SPY",
        name: "S&P 500 ETF",
        class: "Market regime benchmark",
    },
    Asset {
        symbol: "TLT",
        name: "20+ Year Treasury Bond ETF",
        class: "Hedge / duration",
    },
    Asset {
        symbol: "GLD",
        name: "Gold Trust",
        class: "Hedge / real asset",
    },
];

fn all_symbols() -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for a in FACTOR_UNIVERSE
        .iter()
        .chain(RISK_PARITY_UNIVERSE.iter())
        .chain(INCOME_CANDIDATES.iter())
        .chain(INCOME_OVERLAY_EXTRA.iter())
    {
        if !out.contains(&a.symbol) {
            out.push(a.symbol);
        }
    }
    out
}

fn fetch_bars(
    cfg: &Config,
    http: &HttpClient,
    symbols: &[&'static str],
) -> (HashMap<String, Vec<crate::indicators::Bar>>, Vec<String>) {
    let fetched = crate::playbook::parallel_map(symbols, 4, |sym| {
        (
            sym.to_string(),
            robinhood::history(http, &cfg.robinhood_base, sym, "day", "5year"),
        )
    });
    let mut map = HashMap::new();
    let mut errors = Vec::new();
    for (sym, res) in fetched {
        match res {
            Ok(bars) if bars.len() >= 130 => {
                map.insert(sym, bars);
            }
            Ok(bars) => errors.push(format!("{sym}: only {} daily bars available", bars.len())),
            Err(e) => errors.push(format!("{sym}: {e}")),
        }
    }
    (map, errors)
}

struct Aligned {
    dates: Vec<String>,
    closes: Vec<Vec<f64>>,
    symbols: Vec<String>,
    names: HashMap<String, String>,
    classes: HashMap<String, String>,
}

fn asset_meta<'a>(universes: &[&'a [Asset]], sym: &str) -> Option<&'a Asset> {
    for u in universes {
        if let Some(a) = u.iter().find(|a| a.symbol == sym) {
            return Some(a);
        }
    }
    None
}

fn align(
    bars: &HashMap<String, Vec<crate::indicators::Bar>>,
    requested: &[&'static str],
    meta_universes: &[&[Asset]],
) -> Result<Aligned, String> {
    let available: Vec<String> = requested
        .iter()
        .filter(|s| bars.contains_key(**s))
        .map(|s| s.to_string())
        .collect();
    if available.len() < 3 {
        return Err(format!(
            "need at least 3 symbols with daily history; only {} available",
            available.len()
        ));
    }
    let maps: Vec<HashMap<String, f64>> = available
        .iter()
        .map(|s| {
            bars[s]
                .iter()
                .map(|b| (b.date.clone(), b.close))
                .collect::<HashMap<_, _>>()
        })
        .collect();
    let mut dates: Vec<String> = bars[&available[0]]
        .iter()
        .map(|b| b.date.clone())
        .filter(|d| maps.iter().all(|m| m.contains_key(d)))
        .collect();
    dates.sort();
    if dates.len() < WARMUP + 10 {
        return Err(format!(
            "only {} common trading days across {} symbols (need at least {})",
            dates.len(),
            available.len(),
            WARMUP + 10
        ));
    }
    let closes: Vec<Vec<f64>> = maps
        .iter()
        .map(|m| dates.iter().map(|d| m[d]).collect())
        .collect();
    let mut names = HashMap::new();
    let mut classes = HashMap::new();
    for s in &available {
        if let Some(a) = asset_meta(meta_universes, s) {
            names.insert(s.clone(), a.name.to_string());
            classes.insert(s.clone(), a.class.to_string());
        } else {
            names.insert(s.clone(), s.clone());
            classes.insert(s.clone(), "ETF".to_string());
        }
    }
    Ok(Aligned {
        dates,
        closes,
        symbols: available,
        names,
        classes,
    })
}

fn mom(closes: &[f64], i: usize, lookback: usize) -> Option<f64> {
    if i < lookback || closes[i - lookback] <= 0.0 {
        return None;
    }
    Some(closes[i] / closes[i - lookback] - 1.0)
}

fn sma_at(closes: &[f64], i: usize, period: usize) -> Option<f64> {
    if i + 1 < period {
        return None;
    }
    let slice = &closes[i + 1 - period..=i];
    Some(mean(slice))
}

fn vol_at(closes: &[f64], i: usize, lookback: usize) -> Option<f64> {
    if i < lookback {
        return None;
    }
    let rets: Vec<f64> = (i + 1 - lookback..=i)
        .filter_map(|j| {
            if j == 0 || closes[j - 1] <= 0.0 {
                None
            } else {
                Some((closes[j] / closes[j - 1]).ln())
            }
        })
        .collect();
    if rets.len() < 10 {
        return None;
    }
    let s = std_dev(&rets) * 252f64.sqrt();
    if s.is_finite() && s > 0.0 {
        Some(s)
    } else {
        None
    }
}

fn price_drawdown_at(closes: &[f64], i: usize, lookback: usize) -> Option<f64> {
    if i < lookback {
        return None;
    }
    let slice = &closes[i + 1 - lookback..=i];
    Some(max_drawdown(slice))
}

fn percentile_rank(value: f64, values: &[f64], higher_better: bool) -> f64 {
    let n = values.len();
    if n <= 1 {
        return 0.5;
    }
    let less = values.iter().filter(|v| **v < value - 1e-12).count() as f64;
    let eq = values
        .iter()
        .filter(|v| (**v - value).abs() <= 1e-12)
        .count() as f64;
    let mut r = (less + (eq - 1.0) / 2.0) / (n as f64 - 1.0);
    if !higher_better {
        r = 1.0 - r;
    }
    r.clamp(0.0, 1.0)
}

fn inv_vol_weights(selected: &[(usize, f64)], total: f64, cap: f64, out_len: usize) -> Vec<f64> {
    let mut out = vec![0.0; out_len];
    if selected.is_empty() || total <= 0.0 {
        return out;
    }
    let raw: Vec<f64> = selected.iter().map(|(_, v)| 1.0 / v.max(0.01)).collect();
    let sum: f64 = raw.iter().sum();
    if sum <= 0.0 {
        return out;
    }
    let mut w: Vec<f64> = raw.iter().map(|x| x / sum * total).collect();
    for _ in 0..6 {
        let mut excess = 0.0;
        for x in &mut w {
            if *x > cap {
                excess += *x - cap;
                *x = cap;
            }
        }
        if excess <= 1e-12 {
            break;
        }
        let room: f64 = w.iter().filter(|x| **x < cap).sum();
        if room <= 1e-12 {
            break;
        }
        for x in &mut w {
            if *x < cap {
                *x += excess * (*x / room);
            }
        }
    }
    for ((idx, _), weight) in selected.iter().zip(w.iter()) {
        if *idx < out_len {
            out[*idx] += *weight;
        }
    }
    out
}

fn series_at<'a>(aligned: &'a Aligned, sym: &str) -> Option<&'a [f64]> {
    aligned
        .symbols
        .iter()
        .position(|s| s == sym)
        .map(|i| aligned.closes[i].as_slice())
}

fn spy_regime(aligned: &Aligned, i: usize) -> (bool, String, f64) {
    let Some(c) = series_at(aligned, "SPY") else {
        return (false, "SPY unavailable".into(), 0.0);
    };
    let trend = sma_at(c, i, 100).map(|s| c[i] / s - 1.0).unwrap_or(0.0);
    let m3 = mom(c, i, 63).unwrap_or(0.0);
    let risk_on = trend > 0.0 && m3 > 0.0;
    let label = if risk_on {
        "Risk-on".to_string()
    } else if trend <= 0.0 {
        "Risk-off · SPY below 100d trend".to_string()
    } else {
        "Cautious · 3m momentum negative".to_string()
    };
    (risk_on, label, m3)
}

#[derive(Clone)]
struct FactorRow {
    idx: usize,
    symbol: String,
    name: String,
    class: String,
    mom3: f64,
    mom6: f64,
    trend: f64,
    vol: f64,
    score: f64,
    eligible: bool,
    selected: bool,
    weight: f64,
}

fn factor_rows(aligned: &Aligned, i: usize) -> Vec<FactorRow> {
    let mut raw: Vec<FactorRow> = aligned
        .symbols
        .iter()
        .enumerate()
        .filter_map(|(idx, sym)| {
            let c = &aligned.closes[idx];
            let m3 = mom(c, i, 63)?;
            let m6 = mom(c, i, 126)?;
            let sma = sma_at(c, i, 100)?;
            let vol = vol_at(c, i, 63)?;
            let trend = c[i] / sma - 1.0;
            Some(FactorRow {
                idx,
                symbol: sym.clone(),
                name: aligned
                    .names
                    .get(sym)
                    .cloned()
                    .unwrap_or_else(|| sym.clone()),
                class: aligned
                    .classes
                    .get(sym)
                    .cloned()
                    .unwrap_or_else(|| "ETF".into()),
                mom3: m3,
                mom6: m6,
                trend,
                vol,
                score: 0.0,
                eligible: trend > 0.0 && m6 > 0.0,
                selected: false,
                weight: 0.0,
            })
        })
        .collect();
    if raw.is_empty() {
        return raw;
    }
    let m3s: Vec<f64> = raw.iter().map(|r| r.mom3).collect();
    let m6s: Vec<f64> = raw.iter().map(|r| r.mom6).collect();
    let trs: Vec<f64> = raw.iter().map(|r| r.trend).collect();
    let vs: Vec<f64> = raw.iter().map(|r| r.vol).collect();
    for r in &mut raw {
        let s3 = percentile_rank(r.mom3, &m3s, true);
        let s6 = percentile_rank(r.mom6, &m6s, true);
        let st = percentile_rank(r.trend, &trs, true);
        let sv = percentile_rank(r.vol, &vs, false);
        r.score = 0.35 * s6 + 0.25 * s3 + 0.20 * st + 0.20 * sv;
    }
    let mut eligible: Vec<FactorRow> = raw.iter().filter(|r| r.eligible).cloned().collect();
    eligible.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.symbol.cmp(&b.symbol))
    });
    let picked: Vec<&FactorRow> = eligible.iter().take(3).collect();
    let chosen: Vec<(usize, f64)> = picked.iter().map(|r| (r.idx, r.vol)).collect();
    let weights = inv_vol_weights(&chosen, 1.0, 0.5, aligned.symbols.len());
    for r in &mut raw {
        if let Some(pos) = picked.iter().position(|x| x.idx == r.idx) {
            r.selected = true;
            r.weight = weights[picked[pos].idx];
        }
    }
    raw.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.symbol.cmp(&b.symbol))
    });
    raw
}

fn factor_weights(aligned: &Aligned, i: usize) -> Vec<f64> {
    let mut out = vec![0.0; aligned.symbols.len()];
    for r in factor_rows(aligned, i) {
        out[r.idx] = r.weight;
    }
    out
}

#[derive(Clone)]
struct RiskRow {
    idx: usize,
    symbol: String,
    name: String,
    class: String,
    mom6: f64,
    trend: f64,
    vol: f64,
    eligible: bool,
    selected: bool,
    weight: f64,
}

fn risk_rows(aligned: &Aligned, i: usize) -> Vec<RiskRow> {
    let mut rows: Vec<RiskRow> = aligned
        .symbols
        .iter()
        .enumerate()
        .filter_map(|(idx, sym)| {
            let c = &aligned.closes[idx];
            let m6 = mom(c, i, 126)?;
            let sma = sma_at(c, i, 100)?;
            let vol = vol_at(c, i, 63)?;
            let trend = c[i] / sma - 1.0;
            Some(RiskRow {
                idx,
                symbol: sym.clone(),
                name: aligned
                    .names
                    .get(sym)
                    .cloned()
                    .unwrap_or_else(|| sym.clone()),
                class: aligned
                    .classes
                    .get(sym)
                    .cloned()
                    .unwrap_or_else(|| "ETF".into()),
                mom6: m6,
                trend,
                vol,
                eligible: m6 > 0.0 && trend > 0.0,
                selected: false,
                weight: 0.0,
            })
        })
        .collect();
    let mut eligible: Vec<RiskRow> = rows.iter().filter(|r| r.eligible).cloned().collect();
    eligible.sort_by(|a, b| {
        b.mom6
            .partial_cmp(&a.mom6)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.symbol.cmp(&b.symbol))
    });
    let picked: Vec<&RiskRow> = eligible.iter().take(3).collect();
    let chosen: Vec<(usize, f64)> = picked.iter().map(|r| (r.idx, r.vol)).collect();
    let weights = inv_vol_weights(&chosen, 1.0, 0.5, aligned.symbols.len());
    for r in &mut rows {
        if picked.iter().any(|x| x.idx == r.idx) {
            r.selected = true;
            r.weight = weights[r.idx];
        }
    }
    rows.sort_by(|a, b| {
        b.mom6
            .partial_cmp(&a.mom6)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.symbol.cmp(&b.symbol))
    });
    rows
}

fn risk_weights(aligned: &Aligned, i: usize) -> Vec<f64> {
    let mut out = vec![0.0; aligned.symbols.len()];
    for r in risk_rows(aligned, i) {
        out[r.idx] = r.weight;
    }
    out
}

fn roc_penalty(sym: &str) -> f64 {
    match crate::dividends::roc_risk_for(sym).unwrap_or("") {
        "High" => 0.45,
        s if s.starts_with("Moderate") => 0.22,
        s if s.starts_with("Low–Moderate") || s.starts_with("Low-Moderate") => 0.10,
        _ => 0.0,
    }
}

#[derive(Clone)]
struct IncomeRow {
    idx: usize,
    symbol: String,
    name: String,
    class: String,
    roc_risk: String,
    mom6: f64,
    vol: f64,
    max_dd_1y: f64,
    trend: f64,
    score: f64,
    selected: bool,
    weight: f64,
}

fn income_rows_and_weights(
    aligned: &Aligned,
    i: usize,
) -> (Vec<IncomeRow>, Vec<f64>, bool, String) {
    let risk_on = spy_regime(aligned, i).0;
    let income_sleeve = if risk_on { 0.65 } else { 0.40 };
    let mut rows: Vec<IncomeRow> = INCOME_CANDIDATES
        .iter()
        .filter_map(|a| {
            let idx = aligned.symbols.iter().position(|s| s == a.symbol)?;
            let c = &aligned.closes[idx];
            let m6 = mom(c, i, 126)?;
            let vol = vol_at(c, i, 63)?;
            let sma = sma_at(c, i, 100)?;
            let dd = price_drawdown_at(c, i, 252)
                .unwrap_or_else(|| price_drawdown_at(c, i, 126).unwrap_or(0.0));
            Some(IncomeRow {
                idx,
                symbol: a.symbol.to_string(),
                name: a.name.to_string(),
                class: a.class.to_string(),
                roc_risk: crate::dividends::roc_risk_for(a.symbol)
                    .unwrap_or("—")
                    .to_string(),
                mom6: m6,
                vol,
                max_dd_1y: dd,
                trend: c[i] / sma - 1.0,
                score: 0.0,
                selected: false,
                weight: 0.0,
            })
        })
        .collect();
    let mut weights = vec![0.0; aligned.symbols.len()];
    if rows.is_empty() {
        return (
            rows,
            weights,
            risk_on,
            "Income candidates unavailable".into(),
        );
    }
    let m6s: Vec<f64> = rows.iter().map(|r| r.mom6).collect();
    let vs: Vec<f64> = rows.iter().map(|r| r.vol).collect();
    let dds: Vec<f64> = rows.iter().map(|r| r.max_dd_1y).collect();
    let trs: Vec<f64> = rows.iter().map(|r| r.trend).collect();
    for r in &mut rows {
        let s_m = percentile_rank(r.mom6, &m6s, true);
        let s_v = percentile_rank(r.vol, &vs, false);
        let s_dd = percentile_rank(r.max_dd_1y, &dds, true);
        let s_t = percentile_rank(r.trend, &trs, true);
        r.score = (0.35 * s_v + 0.30 * s_m + 0.20 * s_dd + 0.15 * s_t - roc_penalty(&r.symbol))
            .clamp(0.0, 1.0);
    }
    let mut ranked = rows.clone();
    ranked.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.symbol.cmp(&b.symbol))
    });
    let picked: Vec<&IncomeRow> = ranked.iter().take(2).collect();
    let chosen: Vec<(usize, f64)> = picked.iter().map(|r| (r.idx, r.vol)).collect();
    let sleeve_w = inv_vol_weights(
        &chosen,
        income_sleeve,
        income_sleeve * 0.78,
        aligned.symbols.len(),
    );
    for r in &mut rows {
        if picked.iter().any(|x| x.idx == r.idx) {
            r.selected = true;
            r.weight = sleeve_w[r.idx];
        }
    }
    weights = sleeve_w;
    // Hedge sleeve: TLT + GLD + cash. Risk-off shifts more to TLT/GLD.
    let (tlt_w, gld_w) = if risk_on { (0.15, 0.10) } else { (0.35, 0.20) };
    if let Some(idx) = aligned.symbols.iter().position(|s| s == "TLT") {
        weights[idx] += tlt_w;
    }
    if let Some(idx) = aligned.symbols.iter().position(|s| s == "GLD") {
        weights[idx] += gld_w;
    }
    let total: f64 = weights.iter().sum();
    let note = format!(
        "{} regime — income sleeve {:.0}% (2 picks, inverse-vol capped), TLT {:.0}%, GLD {:.0}%, cash {:.0}% (invested {:.0}%).",
        if risk_on { "Risk-on" } else { "Risk-off" },
        income_sleeve * 100.0,
        tlt_w * 100.0,
        gld_w * 100.0,
        (1.0 - total).max(0.0) * 100.0,
        total * 100.0
    );
    (rows, weights, risk_on, note)
}

fn income_weights(aligned: &Aligned, i: usize) -> Vec<f64> {
    income_rows_and_weights(aligned, i).1
}

fn metrics(
    daily_returns: &[f64],
    equity: &[f64],
    start_date: &str,
    end_date: &str,
    rebalances: usize,
    avg_turnover: f64,
    is_benchmark: bool,
) -> Value {
    let n = daily_returns.len() as f64;
    let total =
        equity.last().copied().unwrap_or(1.0) / equity.first().copied().unwrap_or(1.0) - 1.0;
    let cagr = if n > 0.0 && equity.last().copied().unwrap_or(1.0) > 0.0 {
        (1.0 + total).powf(252.0 / n) - 1.0
    } else {
        0.0
    };
    let vol = std_dev(daily_returns) * 252f64.sqrt();
    let sharpe = if vol > 1e-9 {
        mean(daily_returns) * 252.0 / vol
    } else {
        0.0
    };
    let mdd = max_drawdown(equity);
    json!({
        "total_return_pct": round_to(total * 100.0, 2),
        "cagr_pct": round_to(cagr * 100.0, 2),
        "volatility_pct": round_to(vol * 100.0, 2),
        "sharpe": round_to(sharpe, 2),
        "max_drawdown_pct": round_to(mdd * 100.0, 2),
        "start_date": start_date,
        "end_date": end_date,
        "trading_days": daily_returns.len(),
        "rebalances": if is_benchmark { Value::Null } else { json!(rebalances) },
        "avg_turnover_pct": if is_benchmark { Value::Null } else { json!(round_to(avg_turnover * 100.0, 1)) },
        "fee_bps_per_turnover": FEE_BPS
    })
}

fn run_backtest(
    aligned: &Aligned,
    weight_fn: &dyn Fn(&Aligned, usize) -> Vec<f64>,
) -> Result<(Value, Value), String> {
    let n = aligned.dates.len();
    if n <= WARMUP + 5 {
        return Err("not enough common daily bars for a backtest".into());
    }
    let k = aligned.symbols.len();
    let mut weights = vec![0.0; k];
    let mut last_weights = vec![0.0; k];
    let mut equity = vec![1.0f64];
    let mut daily_returns: Vec<f64> = Vec::new();
    let mut next_rebalance = WARMUP;
    let mut rebalances = 0usize;
    let mut turnover_sum = 0.0f64;
    for i in WARMUP..n - 1 {
        let pending_cost: f64;
        if i >= next_rebalance {
            let new_w = weight_fn(aligned, i);
            let new_sum: f64 = new_w.iter().sum::<f64>().clamp(0.0, 1.0);
            let last_sum: f64 = last_weights.iter().sum::<f64>().clamp(0.0, 1.0);
            let asset_diff: f64 = new_w
                .iter()
                .zip(last_weights.iter())
                .map(|(a, b)| (a - b).abs())
                .sum();
            let cash_diff = ((1.0 - new_sum) - (1.0 - last_sum)).abs();
            let turnover = ((asset_diff + cash_diff) / 2.0).clamp(0.0, 1.0);
            turnover_sum += turnover;
            rebalances += 1;
            pending_cost = turnover * FEE_BPS / 10_000.0;
            weights = new_w.into_iter().map(|w| w.clamp(0.0, 1.0)).collect();
            last_weights = weights.clone();
            next_rebalance = i + REBALANCE_DAYS;
        } else {
            pending_cost = 0.0;
        }
        let mut r = 0.0;
        for j in 0..k {
            if weights[j] > 0.0 {
                let a = aligned.closes[j][i];
                let b = aligned.closes[j][i + 1];
                if a > 0.0 && b > 0.0 {
                    r += weights[j] * (b / a - 1.0);
                }
            }
        }
        r -= pending_cost;
        daily_returns.push(r);
        let last = *equity.last().unwrap_or(&1.0);
        equity.push((last * (1.0 + r)).max(0.0001));
    }
    let start = aligned.dates.get(WARMUP).cloned().unwrap_or_default();
    let end = aligned.dates.last().cloned().unwrap_or_default();
    let strat = metrics(
        &daily_returns,
        &equity,
        &start,
        &end,
        rebalances,
        if rebalances > 0 {
            turnover_sum / rebalances as f64
        } else {
            0.0
        },
        false,
    );
    // Benchmark SPY over the exact same daily window.
    let spy_idx = aligned
        .symbols
        .iter()
        .position(|s| s == "SPY")
        .ok_or_else(|| "SPY benchmark missing from aligned data".to_string())?;
    let mut bench_returns = Vec::new();
    let mut bench_equity = vec![1.0f64];
    for i in WARMUP..n - 1 {
        let r = aligned.closes[spy_idx][i + 1] / aligned.closes[spy_idx][i] - 1.0;
        bench_returns.push(r);
        let last = *bench_equity.last().unwrap_or(&1.0);
        bench_equity.push(last * (1.0 + r));
    }
    let bench = metrics(&bench_returns, &bench_equity, &start, &end, 0, 0.0, true);
    Ok((strat, bench))
}

fn allocation_json(aligned: &Aligned, weights: &[f64], names: &HashMap<String, String>) -> Value {
    let last = aligned.dates.len().saturating_sub(1);
    let mut rows: Vec<Value> = Vec::new();
    for (i, w) in weights.iter().enumerate() {
        if *w > 0.0001 {
            let sym = &aligned.symbols[i];
            let price = aligned
                .closes
                .get(i)
                .and_then(|c| c.get(last))
                .copied()
                .unwrap_or(0.0);
            rows.push(json!({
                "symbol": sym,
                "name": names.get(sym).cloned().unwrap_or_else(|| sym.clone()),
                "weight_pct": round_to(w * 100.0, 2),
                "price": round_to(price, 4),
                "price_date": aligned.dates.get(last).cloned().unwrap_or_default()
            }));
        }
    }
    let total: f64 = weights.iter().sum();
    if total < 0.9995 {
        rows.push(json!({
            "symbol": "CASH",
            "name": "Cash / T-bill reserve",
            "weight_pct": round_to((1.0 - total).max(0.0) * 100.0, 2),
            "price": Value::Null,
            "price_date": Value::Null
        }));
    }
    Value::Array(rows)
}

fn factor_info() -> Value {
    json!({
        "what": "A systematic factor-rotation sleeve that ranks a broad set of US equity and sector ETFs on momentum, trend and low volatility, then holds the strongest three.",
        "how": [
            "Scores 11 ETFs (SPY, QQQ, IWM and eight sector ETFs) on 35% six-month momentum, 25% three-month momentum, 20% trend above the 100-day average and 20% low-volatility rank.",
            "Only assets with positive six-month return and price above the 100-day average are eligible; the top three are held with inverse-volatility weights (single asset capped at 50%).",
            "If nothing qualifies, the model moves to cash. Signals refresh every 21 trading days; backtest assumes 5 bps cost per unit turnover."
        ],
        "use": [
            "Use it as a core equity / factor sleeve idea: read the current top 3, weights and factor table, compare its volatility and drawdown with SPY, then decide whether it fits your risk budget.",
            "It is a monthly model, not a daily trade signal. Rebalance periodically or when weights drift materially; review after large sector rotations.",
            "No orders are placed automatically. If you choose to act, transfer the target weights to your own brokerage workflow (the Robinhood manual ticket is approval-gated). Consider taxes and fund fees before trading."
        ],
        "risks": [
            "Concentrated in only three ETFs and can cluster in one sector; momentum can whipsaw at turning points.",
            "This is a simplified ETF-proxy backtest without fund fees, taxes, extra slippage or dividends reinvested; recent performance can lag SPY for long stretches.",
            "Not a JPMorgan product and not a forecast — past backtest results do not predict future returns."
        ]
    })
}

fn risk_parity_info() -> Value {
    json!({
        "what": "A defensive multi-asset allocation model that balances risk across equities, long Treasuries, gold and utilities, while a dual-momentum filter steps aside to cash when trends are weak.",
        "how": [
            "Starts with five liquid ETFs: SPY (large-cap equity), IWM (small-cap equity), TLT (long Treasuries), GLD (gold) and XLU (defensive utilities).",
            "Each month, an asset must have positive six-month return and trade above its 100-day average to qualify; the top three by six-month momentum are kept.",
            "Qualifying assets are weighted by inverse 63-day volatility (single asset capped at 50%). If fewer than three pass — or none — the remainder or all of the portfolio is cash.",
            "Monthly rebalance (21 trading days), 5 bps modeled turnover cost; SPY buy-and-hold is the comparison benchmark."
        ],
        "use": [
            "Use it as an allocation anchor or defensive core idea: the target weights show how much risk the model currently wants in equities, bonds, gold and cash.",
            "When the regime card says Risk-off / 100% cash, that is the trend filter doing its job — not a prediction that markets must fall. Review monthly and stay patient through whipsaws.",
            "No auto-trading. If implementing manually, keep position sizes aligned with your overall portfolio and leave room for taxes/fund fees; do not treat cash as a permanent market-timing signal."
        ],
        "risks": [
            "Long Treasuries (TLT) can fall sharply when rates rise; gold can be volatile and may not hedge every drawdown; trend filters lag at turning points.",
            "Cash periods create cash drag in strong rallies; inverse-vol weights are unstable when volatility spikes.",
            "Backtest uses ETF proxies, monthly closes and simplified costs; not JPMorgan proprietary risk parity and not a forecast."
        ]
    })
}

fn income_overlay_info() -> Value {
    json!({
        "what": "A defensive income and hedge sleeve model: it selects a small set of dividend / covered-call / defensive ETFs penalized for return-of-capital risk, then adds long Treasuries, gold and cash as a hedge bucket.",
        "how": [
            "Ranks SCHD, JEPI, JEPQ, QYLD, XLP, XLV and XLU using low-volatility rank (35%), six-month momentum (30%), shallow one-year drawdown (20%) and trend (15%), then subtracts a penalty for higher Dividend Bank ROC-risk tendency.",
            "Holds the top two income candidates with inverse-volatility weights inside the income sleeve.",
            "Risk-on regime: 65% income sleeve, 15% TLT, 10% GLD, 10% cash. Risk-off regime (SPY below 100-day trend or negative 3-month momentum): 40% income, 35% TLT, 20% GLD, 5% cash.",
            "Monthly rebalance; 5 bps modeled turnover cost. The model does not buy, sell or price options — covered-call exposure comes only through the ETF proxies."
        ],
        "use": [
            "Use it as a framework for an income sleeve plus hedges, not as guaranteed income: check the ROC-risk tags and current allocation, then decide whether the yield/defensiveness trade-off fits your needs.",
            "Income distributions vary and can be cut; ROC risk tags matter for taxable accounts because return of capital lowers cost basis. Confirm official 19a / 1099-DIV figures.",
            "No orders are placed automatically. If you act manually, use limit orders and approval controls, and revisit the allocation when the regime flips."
        ],
        "risks": [
            "Covered-call / high-payout ETFs can erode NAV, cap upside and change distributions; defensive sectors can lag in growth rallies.",
            "Long Treasuries and gold are volatile hedges; cash drag reduces total return; ETF fees and taxes are not in the backtest.",
            "This is a simplified research model, not JPMorgan's JEPI/JEPQ or any proprietary strategy, and not investment or tax advice."
        ]
    })
}

fn strategy_factor(aligned: &Aligned) -> Result<Value, String> {
    let (strat, bench) = run_backtest(aligned, &|a, i| factor_weights(a, i))?;
    let last = aligned.dates.len() - 1;
    let rows = factor_rows(aligned, last);
    let weights = factor_weights(aligned, last);
    let allocation = allocation_json(aligned, &weights, &aligned.names);
    let universe: Vec<Value> = rows
        .iter()
        .map(|r| {
            json!({
                "symbol": r.symbol,
                "name": r.name,
                "class": r.class,
                "mom3_pct": round_to(r.mom3 * 100.0, 2),
                "mom6_pct": round_to(r.mom6 * 100.0, 2),
                "trend_pct": round_to(r.trend * 100.0, 2),
                "vol_pct": round_to(r.vol * 100.0, 2),
                "score": round_to(r.score, 3),
                "score_100": round_to(r.score * 100.0, 1),
                "eligible": r.eligible,
                "selected": r.selected,
                "weight_pct": round_to(weights[r.idx] * 100.0, 2)
            })
        })
        .collect();
    let selected: Vec<String> = rows
        .iter()
        .filter(|r| r.selected)
        .map(|r| r.symbol.clone())
        .collect();
    Ok(json!({
        "id": "multi_factor",
        "name": "Multi-Factor Rotation",
        "badge": "SYSTEMATIC · MONTHLY",
        "description": "Rotates among 11 broad and sector ETFs using momentum (6m + 3m), trend above the 100-day average, and low-volatility rank; holds the top 3 passing assets inverse-volatility weighted, otherwise cash.",
        "methodology": "Composite score = 35% 6-month momentum + 25% 3-month momentum + 20% trend above 100-day SMA + 20% low-volatility rank. Eligibility requires positive 6-month return and price above the 100-day average. Top 3 equalized by inverse 63-day volatility (single asset capped at 50%); rebalanced every 21 trading days; 5 bps cost per unit turnover.",
        "rebalance": "Monthly (21 trading days)",
        "info": factor_info(),
        "universe": universe,
        "allocation": allocation,
        "selected": selected,
        "regime": {
            "label": if selected.is_empty() { "Defensive · no eligible assets".to_string() } else { format!("{} selected", selected.len()) },
            "note": if selected.is_empty() { "No ETF passed trend + momentum; model holds cash until the next rebalance check.".to_string() } else { format!("Current picks: {}. Inverse-vol weights; single-name cap 50%.", selected.join(", ")) }
        },
        "metrics": strat,
        "benchmark": bench,
    }))
}

fn strategy_risk_parity(aligned: &Aligned) -> Result<Value, String> {
    let (strat, bench) = run_backtest(aligned, &|a, i| risk_weights(a, i))?;
    let last = aligned.dates.len() - 1;
    let rows = risk_rows(aligned, last);
    let weights = risk_weights(aligned, last);
    let allocation = allocation_json(aligned, &weights, &aligned.names);
    let (risk_on, label, spy_m3) = spy_regime(aligned, last);
    let universe: Vec<Value> = rows
        .iter()
        .map(|r| {
            json!({
                "symbol": r.symbol,
                "name": r.name,
                "class": r.class,
                "mom6_pct": round_to(r.mom6 * 100.0, 2),
                "trend_pct": round_to(r.trend * 100.0, 2),
                "vol_pct": round_to(r.vol * 100.0, 2),
                "eligible": r.eligible,
                "selected": r.selected,
                "weight_pct": round_to(weights[r.idx] * 100.0, 2)
            })
        })
        .collect();
    let selected: Vec<String> = rows
        .iter()
        .filter(|r| r.selected)
        .map(|r| r.symbol.clone())
        .collect();
    Ok(json!({
        "id": "risk_parity",
        "name": "Risk Parity + Dual Momentum",
        "badge": "ALLOCATION · MONTHLY",
        "description": "Balances US large/small equity, long Treasuries, gold and defensives by inverse volatility, but only holds assets with positive absolute and relative momentum (above 100-day trend and positive 6m return). Falls back to cash when the trend filter fails.",
        "methodology": "Universe: SPY, IWM, TLT, GLD, XLU. Absolute filter: price > 100-day SMA and positive 6-month return. Relative filter: keep top 3 by 6-month momentum. Weight the survivors by inverse 63-day volatility (single asset capped at 50%); otherwise cash. Rebalanced every 21 trading days; 5 bps cost per unit turnover.",
        "rebalance": "Monthly (21 trading days)",
        "info": risk_parity_info(),
        "universe": universe,
        "allocation": allocation,
        "selected": selected,
        "regime": {
            "label": label,
            "risk_on": risk_on,
            "spy_mom3_pct": round_to(spy_m3 * 100.0, 2),
            "note": if selected.is_empty() { "All assets failed the dual-momentum filter — model is in cash until the trend returns.".to_string() } else { format!("Holding {} with inverse-vol weights (single asset cap 50%).", selected.join(", ")) }
        },
        "metrics": strat,
        "benchmark": bench,
    }))
}

fn strategy_income_overlay(aligned: &Aligned) -> Result<Value, String> {
    let (strat, bench) = run_backtest(aligned, &|a, i| income_weights(a, i))?;
    let last = aligned.dates.len() - 1;
    let (rows, weights, risk_on, note) = income_rows_and_weights(aligned, last);
    let allocation = allocation_json(aligned, &weights, &aligned.names);
    let universe: Vec<Value> = rows
        .iter()
        .map(|r| {
            json!({
                "symbol": r.symbol,
                "name": r.name,
                "class": r.class,
                "roc_risk": r.roc_risk,
                "mom6_pct": round_to(r.mom6 * 100.0, 2),
                "vol_pct": round_to(r.vol * 100.0, 2),
                "max_dd_1y_pct": round_to(r.max_dd_1y * 100.0, 2),
                "trend_pct": round_to(r.trend * 100.0, 2),
                "score": round_to(r.score, 3),
                "score_100": round_to(r.score * 100.0, 1),
                "selected": r.selected,
                "weight_pct": round_to(weights[r.idx] * 100.0, 2)
            })
        })
        .collect();
    let selected: Vec<String> = rows
        .iter()
        .filter(|r| r.selected)
        .map(|r| r.symbol.clone())
        .collect();
    Ok(json!({
        "id": "income_overlay",
        "name": "Income & Hedge Overlay",
        "badge": "INCOME · DEFENSIVE",
        "description": "A defensive income sleeve of dividend / covered-call / defensive ETFs (penalized for ROC risk) plus a TLT + gold + cash hedge sleeve that grows when the S&P 500 is below its 100-day trend or losing 3-month momentum.",
        "methodology": "Income candidates: SCHD, JEPI, JEPQ, QYLD, XLP, XLV, XLU. Score = low-vol rank 35% + 6m momentum 30% + shallow 1y drawdown 20% + trend 15% minus a ROC-risk tendency penalty. Hold top 2 inverse-vol within the income sleeve. Risk-on: 65% income, 15% TLT, 10% GLD, 10% cash. Risk-off: 40% income, 35% TLT, 20% GLD, 5% cash. Monthly rebalance; 5 bps turnover cost.",
        "rebalance": "Monthly (21 trading days)",
        "info": income_overlay_info(),
        "universe": universe,
        "allocation": allocation,
        "selected": selected,
        "regime": {
            "label": if risk_on { "Risk-on · base hedges" } else { "Risk-off · larger hedges" },
            "risk_on": risk_on,
            "note": note,
            "roc_note": "ROC risk tags come from the curated Dividend Bank metadata; this model is research/analytics and does not buy or sell options."
        },
        "metrics": strat,
        "benchmark": bench,
    }))
}

/// Build all three core systematic strategy models from public daily bars.
pub fn build(cfg: &Config, http: &HttpClient, now: f64) -> Value {
    let symbols = all_symbols();
    let (bars, mut errors) = fetch_bars(cfg, http, &symbols);
    let mut strategies: Vec<Value> = Vec::new();
    let mut as_of = String::new();

    let factor_req: Vec<&'static str> = FACTOR_UNIVERSE.iter().map(|a| a.symbol).collect();
    match align(&bars, &factor_req, &[FACTOR_UNIVERSE]) {
        Ok(a) => {
            if as_of.is_empty() {
                as_of = a.dates.last().cloned().unwrap_or_default();
            }
            match strategy_factor(&a) {
                Ok(v) => strategies.push(v),
                Err(e) => errors.push(format!("multi_factor: {e}")),
            }
        }
        Err(e) => errors.push(format!("multi_factor: {e}")),
    }

    let rp_req: Vec<&'static str> = RISK_PARITY_UNIVERSE.iter().map(|a| a.symbol).collect();
    match align(&bars, &rp_req, &[RISK_PARITY_UNIVERSE]) {
        Ok(a) => match strategy_risk_parity(&a) {
            Ok(v) => strategies.push(v),
            Err(e) => errors.push(format!("risk_parity: {e}")),
        },
        Err(e) => errors.push(format!("risk_parity: {e}")),
    }

    let mut inc_req: Vec<&'static str> = INCOME_CANDIDATES
        .iter()
        .chain(INCOME_OVERLAY_EXTRA.iter())
        .map(|a| a.symbol)
        .collect();
    inc_req.sort();
    inc_req.dedup();
    match align(&bars, &inc_req, &[INCOME_CANDIDATES, INCOME_OVERLAY_EXTRA]) {
        Ok(a) => match strategy_income_overlay(&a) {
            Ok(v) => strategies.push(v),
            Err(e) => errors.push(format!("income_overlay: {e}")),
        },
        Err(e) => errors.push(format!("income_overlay: {e}")),
    }

    // Market regime card data (SPY) if available.
    let regime = bars.get("SPY").and_then(|b| {
        let closes: Vec<f64> = b.iter().map(|x| x.close).collect();
        let i = closes.len().checked_sub(1)?;
        let sma = sma_at(&closes, i, 100)?;
        let m3 = mom(&closes, i, 63).unwrap_or(0.0);
        let m6 = mom(&closes, i, 126).unwrap_or(0.0);
        let trend = closes[i] / sma - 1.0;
        Some(json!({
            "symbol": "SPY",
            "price": round_to(closes[i], 2),
            "sma100": round_to(sma, 2),
            "trend_pct": round_to(trend * 100.0, 2),
            "mom3_pct": round_to(m3 * 100.0, 2),
            "mom6_pct": round_to(m6 * 100.0, 2),
            "risk_on": trend > 0.0 && m3 > 0.0
        }))
    });

    json!({
        "ok": true,
        "schema_version": CACHE_SCHEMA_VERSION,
        "generated_at": format_iso(now),
        "generated_at_et": format_eastern(now),
        "generated_unix": now,
        "as_of_date": as_of,
        "currency": "USD",
        "fee_bps_per_turnover": FEE_BPS,
        "rebalance_days": REBALANCE_DAYS,
        "warmup_days": WARMUP,
        "benchmark": "SPY",
        "note": "Research models only — long-only ETF proxies, monthly rebalance, daily-close backtest with 5 bps modeled turnover cost, no taxes/dividends/slippage/leverage. These are transparent systematic models in the spirit of institutional factor, risk-parity and hedged-income approaches, not JPMorgan proprietary products or forecasts. No real orders are placed here.",
        "market_regime": regime,
        "strategies": strategies,
        "errors": errors,
        "generated_at_iso": now_iso()
    })
}

const CACHE_TTL_SECS: f64 = 300.0;
/// Bump whenever `allocation` rows gain fields the dashboard depends on, so an
/// upgrade never serves an old-schema snapshot for up to 5 minutes.
const CACHE_SCHEMA_VERSION: u64 = 2;

fn cache_compatible(v: &Value) -> bool {
    v["ok"] == true
        && v["schema_version"].as_u64() == Some(CACHE_SCHEMA_VERSION)
        && v["strategies"].as_array().is_some_and(|a| !a.is_empty())
}

fn cache_path(cfg: &Config) -> std::path::PathBuf {
    crate::performance::strategies_dir(cfg)
        .join(CORE_STRATEGIES_ID)
        .join("latest.json")
}

/// Build with a short-lived per-user disk cache so reloading `/core` is instant
/// and a transient public-data slowdown falls back to the last good snapshot.
pub fn build_cached(cfg: &Config, http: &HttpClient, now: f64) -> Value {
    let path = cache_path(cfg);
    let cached: Option<Value> = std::fs::read_to_string(&path)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .filter(cache_compatible);
    if let Some(v) = &cached {
        if let Some(t) = v["generated_unix"].as_f64() {
            if now - t >= -1.0 && now - t < CACHE_TTL_SECS {
                let mut out = v.clone();
                out["cached"] = json!(true);
                return out;
            }
        }
    }
    let fresh = build(cfg, http, now);
    let has_strategies = fresh["strategies"]
        .as_array()
        .is_some_and(|a| !a.is_empty());
    if has_strategies {
        if let Ok(body) = serde_json::to_string_pretty(&fresh) {
            let _ = write_private_atomic(&path, body.as_bytes());
        }
        return fresh;
    }
    if let Some(mut old) = cached {
        old["stale_cache"] = json!(true);
        old["cache_note"] =
            json!("Live refresh unavailable — showing the last saved Core Strategies snapshot.");
        return old;
    }
    fresh
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_schema_core_cache_is_not_served() {
        let current = json!({
            "ok": true,
            "schema_version": CACHE_SCHEMA_VERSION,
            "strategies": [{"id": "multi_factor", "allocation": [{"symbol": "SPY", "price": 500.0}]}]
        });
        assert!(cache_compatible(&current));
        let mut old = current.clone();
        old["schema_version"] = json!(1);
        assert!(!cache_compatible(&old));
        let mut missing = current.clone();
        missing.as_object_mut().unwrap().remove("schema_version");
        assert!(!cache_compatible(&missing));
        assert!(!cache_compatible(
            &json!({"ok": true, "schema_version": CACHE_SCHEMA_VERSION, "strategies": []})
        ));
    }

    #[test]
    fn percentile_rank_orders_higher_and_lower_correctly() {
        let vals = [1.0, 2.0, 3.0, 4.0];
        assert!((percentile_rank(4.0, &vals, true) - 1.0).abs() < 1e-9);
        assert!((percentile_rank(1.0, &vals, true) - 0.0).abs() < 1e-9);
        assert!((percentile_rank(1.0, &vals, false) - 1.0).abs() < 1e-9);
        assert!((percentile_rank(4.0, &vals, false) - 0.0).abs() < 1e-9);
    }

    #[test]
    fn inverse_vol_weights_respect_cap_and_total() {
        let sel = [(0usize, 0.10), (1, 0.30), (2, 0.50)];
        let w = inv_vol_weights(&sel, 1.0, 0.5, 3);
        let sum: f64 = w.iter().sum();
        assert!((sum - 1.0).abs() < 0.02, "{w:?}");
        assert!(w.iter().all(|x| *x <= 0.5001), "{w:?}");
        assert!(
            w[0] > w[1] && w[1] > w[2],
            "inverse vol should favor lower vol: {w:?}"
        );
    }

    #[test]
    fn roc_penalty_ranks_high_above_low() {
        assert!(roc_penalty("QYLD") > roc_penalty("JEPI"));
        assert!(roc_penalty("JEPI") > roc_penalty("SCHD"));
        assert_eq!(roc_penalty("XLP"), 0.0);
    }
}
