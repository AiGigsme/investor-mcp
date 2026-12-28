//! Stock technical snapshot and transparent heuristic scoring.
//!
//! The edge score is a momentum/trend/volume composite in [0, 100] inspired by
//! public stock-scanner heuristics (polyedgescanner.com). It is NOT a probability,
//! a forecast, or investment advice.

use crate::indicators::{
    atr, bollinger, ema, last_some, log_returns, macd, max_drawdown, mean, rsi, sma, std_dev, Bar,
};
use crate::robinhood::Quote;
use crate::util::{clamp, clean, round_to};
use serde_json::{json, Map, Value};

pub const MIN_BARS: usize = 35;

fn norm_around(value: f64, bound: f64) -> f64 {
    clamp(50.0 + 50.0 * value / bound, 0.0, 100.0)
}

fn pct_change_over(closes: &[f64], lookback: usize) -> Option<f64> {
    let n = closes.len();
    if n <= lookback || closes[n - 1 - lookback] <= 0.0 {
        return None;
    }
    Some((closes[n - 1] / closes[n - 1 - lookback] - 1.0) * 100.0)
}

fn rsi_score(rsi: f64) -> f64 {
    // Piecewise-linear preference: healthy momentum zone 50-65 scores best,
    // deep oversold and overbought extremes score lower.
    const POINTS: &[(f64, f64)] = &[
        (0.0, 20.0),
        (20.0, 28.0),
        (30.0, 45.0),
        (40.0, 62.0),
        (50.0, 82.0),
        (60.0, 95.0),
        (68.0, 88.0),
        (78.0, 55.0),
        (90.0, 30.0),
        (100.0, 20.0),
    ];
    for w in POINTS.windows(2) {
        let (x0, y0) = w[0];
        let (x1, y1) = w[1];
        if rsi <= x1 {
            let t = if x1 > x0 { (rsi - x0) / (x1 - x0) } else { 0.0 };
            return y0 + (y1 - y0) * clamp(t, 0.0, 1.0);
        }
    }
    20.0
}

fn volume_score(ratio: f64) -> f64 {
    if ratio >= 1.5 {
        90.0
    } else if ratio >= 1.1 {
        75.0
    } else if ratio >= 0.8 {
        55.0
    } else if ratio >= 0.5 {
        40.0
    } else {
        25.0
    }
}

fn opt_num(v: Option<f64>, digits: i32) -> Value {
    match v {
        Some(x) if x.is_finite() => json!(round_to(x, digits)),
        _ => Value::Null,
    }
}

/// The snapshot as it stood at the close of `bars[i]`, from the same year of
/// data the live scan uses. Lets a strategy's rules be run on past days.
pub fn analysis_on_day(symbol: &str, bars: &[Bar], i: usize) -> Option<Value> {
    let window = &bars[(i + 1).saturating_sub(252)..=i];
    let previous = if i > 0 { bars[i - 1].close } else { 0.0 };
    let quote = Quote {
        symbol: symbol.to_string(),
        price: bars[i].close,
        bid: 0.0,
        ask: 0.0,
        previous_close: previous,
        extended_hours_price: None,
        updated_at: String::new(),
        venue_trade_time: None,
        trading_halted: false,
        has_traded: true,
    };
    build_stock_analysis(symbol, &quote, window, None, "").ok()
}

/// Build a full technical + fundamentals snapshot for one symbol.
pub fn build_stock_analysis(
    symbol: &str,
    quote: &Quote,
    bars: &[Bar],
    fundamentals: Option<&Value>,
    now_iso: &str,
) -> Result<Value, String> {
    if bars.len() < MIN_BARS {
        return Err(format!(
            "not enough daily history for {symbol} ({} bars; need at least {MIN_BARS})",
            bars.len()
        ));
    }
    let n = bars.len();
    let closes: Vec<f64> = bars.iter().map(|b| b.close).collect();
    let volumes: Vec<f64> = bars.iter().map(|b| b.volume).collect();
    let price = if quote.price > 0.0 {
        quote.price
    } else {
        closes[n - 1]
    };

    let s20 = sma(&closes, 20);
    let s50 = sma(&closes, 50);
    let s200 = sma(&closes, 200);
    let sma20 = last_some(&s20);
    let sma50 = last_some(&s50);
    let sma200 = last_some(&s200);
    let e12 = last_some(&ema(&closes, 12));
    let e26 = last_some(&ema(&closes, 26));
    let rsi_series = rsi(&closes, 14);
    let rsi14 = last_some(&rsi_series);
    let macd_series = macd(&closes, 12, 26, 9);
    let macd_now = last_some(&macd_series);
    let macd_prev = if n >= 2 { macd_series[n - 2] } else { None };
    let boll = last_some(&bollinger(&closes, 20, 2.0));
    let atr14 = last_some(&atr(bars, 14));

    let ret_1d = if quote.previous_close > 0.0 {
        Some(quote.change_pct())
    } else {
        pct_change_over(&closes, 1)
    };
    let ret_5d = pct_change_over(&closes, 5);
    let ret_1mo = pct_change_over(&closes, 21);
    let ret_3mo = pct_change_over(&closes, 63);
    let ret_6mo = pct_change_over(&closes, 126);

    // Annualized volatility from the last ~year of daily log returns.
    let start = n.saturating_sub(253);
    let log_rets = log_returns(&closes[start..]);
    let volatility = if log_rets.len() >= 2 {
        std_dev(&log_rets) * 252f64.sqrt() * 100.0
    } else {
        0.0
    };

    let last_volume = volumes[n - 1];
    let vol_window_start = n.saturating_sub(20);
    let avg_vol_20 = mean(&volumes[vol_window_start..]);
    let volume_ratio = if avg_vol_20 > 0.0 {
        last_volume / avg_vol_20
    } else {
        0.0
    };

    // 52-week range from up to 252 bars.
    let win_start = n.saturating_sub(252);
    let hi52 = bars[win_start..]
        .iter()
        .map(|b| b.high)
        .fold(f64::MIN, f64::max);
    let lo52 = bars[win_start..]
        .iter()
        .map(|b| b.low)
        .fold(f64::MAX, f64::min);
    let range_pos = if hi52 > lo52 {
        clamp((price - lo52) / (hi52 - lo52), 0.0, 1.0)
    } else {
        0.5
    };

    // Short-term 20-session high/low for breakout and support levels.
    let w20_start = n.saturating_sub(20);
    let hi20 = bars[w20_start..]
        .iter()
        .map(|b| b.high)
        .fold(f64::MIN, f64::max);
    let lo20 = bars[w20_start..]
        .iter()
        .map(|b| b.low)
        .fold(f64::MAX, f64::min);

    // --- Transparent composite score ---
    let trend_conds: Vec<bool> = [
        sma20.map(|s| price > s),
        sma20.zip(sma50).map(|(a, b)| a > b),
        sma50.zip(sma200).map(|(a, b)| a > b),
        sma200.map(|s| price > s),
    ]
    .into_iter()
    .flatten()
    .collect();
    let trend_score = if trend_conds.is_empty() {
        50.0
    } else {
        trend_conds.iter().filter(|b| **b).count() as f64 / trend_conds.len() as f64 * 100.0
    };

    let momentum_score = 0.10 * norm_around(ret_1d.unwrap_or(0.0), 5.0)
        + 0.20 * norm_around(ret_5d.unwrap_or(0.0), 10.0)
        + 0.35 * norm_around(ret_1mo.unwrap_or(0.0), 20.0)
        + 0.35 * norm_around(ret_3mo.unwrap_or(0.0), 35.0);
    let rsi_sc = rsi_score(rsi14.unwrap_or(50.0));
    let vol_sc = volume_score(volume_ratio);
    let range_sc = range_pos * 100.0;
    let macd_sc = match (macd_now, macd_prev) {
        (Some(m), _) if m.hist > 0.0 && m.macd > m.signal => 85.0,
        (Some(m), _) if m.hist > 0.0 => 65.0,
        (Some(m), _) if m.hist < 0.0 && m.macd < m.signal => 30.0,
        (Some(_), _) => 45.0,
        _ => 50.0,
    };
    let edge_score = round_to(
        clamp(
            0.30 * trend_score
                + 0.28 * momentum_score
                + 0.14 * rsi_sc
                + 0.08 * vol_sc
                + 0.10 * range_sc
                + 0.10 * macd_sc,
            0.0,
            100.0,
        ),
        1,
    );
    let signal = if edge_score >= 72.0 {
        "STRONG_BULLISH"
    } else if edge_score >= 58.0 {
        "BULLISH"
    } else if edge_score >= 43.0 {
        "NEUTRAL"
    } else if edge_score >= 30.0 {
        "BEARISH"
    } else {
        "STRONG_BEARISH"
    };
    let direction = if trend_score >= 75.0 {
        "BULLISH"
    } else if trend_score <= 25.0 {
        "BEARISH"
    } else {
        "MIXED"
    };
    let rsi_v = rsi14.unwrap_or(50.0);
    let setup = if rsi_v < 32.0 {
        "OVERSOLD_BOUNCE_WATCH"
    } else if rsi_v > 78.0 {
        "OVERBOUGHT_EXTENDED"
    } else if range_pos >= 0.95 && volume_ratio >= 1.1 && rsi_v <= 78.0 {
        "BREAKOUT_WATCH"
    } else if trend_score >= 75.0 && macd_sc >= 65.0 && (45.0..=70.0).contains(&rsi_v) {
        "TREND_CONTINUATION"
    } else if trend_score <= 25.0 {
        "DOWNTREND_AVOID"
    } else {
        "RANGE_NEUTRAL"
    };

    // --- Events ---
    let mut events: Vec<&str> = Vec::new();
    if n >= 7 {
        if let (Some(a_now), Some(b_now), Some(a_prev), Some(b_prev)) =
            (s50[n - 1], s200[n - 1], s50[n - 6], s200[n - 6])
        {
            if a_now > b_now && a_prev <= b_prev {
                events.push("golden_cross_50_200");
            }
            if a_now < b_now && a_prev >= b_prev {
                events.push("death_cross_50_200");
            }
        }
    }
    if let (Some(m_now), Some(m_prev)) = (macd_series[n - 1], macd_series[n - 2]) {
        if m_now.hist > 0.0 && m_prev.hist <= 0.0 {
            events.push("macd_bullish_cross");
        }
        if m_now.hist < 0.0 && m_prev.hist >= 0.0 {
            events.push("macd_bearish_cross");
        }
    }
    if rsi_v >= 70.0 {
        events.push("rsi_overbought");
    }
    if rsi_v <= 30.0 {
        events.push("rsi_oversold");
    }
    if volume_ratio >= 2.0 {
        events.push("volume_spike");
    }
    if range_pos >= 0.95 {
        events.push("near_52w_high");
    }
    if range_pos <= 0.05 {
        events.push("near_52w_low");
    }

    let momentum_shift = match (macd_now, if n >= 4 { macd_series[n - 4] } else { None }) {
        (Some(now), Some(old)) if now.hist > 0.0 && now.hist > old.hist => "ACCELERATING",
        (Some(now), Some(old)) if now.hist < 0.0 && now.hist < old.hist => "DECELERATING",
        (Some(now), _) if now.hist > 0.0 => "BULLISH",
        (Some(now), _) if now.hist < 0.0 => "BEARISH",
        _ => "NEUTRAL",
    };

    let percent_b = boll.map(|b| {
        let width = b.upper - b.lower;
        if width > 0.0 {
            (price - b.lower) / width
        } else {
            0.5
        }
    });

    let vs_sma = |s: Option<f64>| -> Value {
        match s {
            Some(x) if x > 0.0 => json!(round_to((price / x - 1.0) * 100.0, 2)),
            _ => Value::Null,
        }
    };

    let trend_stack = if trend_conds.is_empty() {
        "MIXED"
    } else if trend_conds.iter().all(|b| *b) && trend_conds.len() >= 3 {
        "BULLISH"
    } else if trend_conds.iter().all(|b| !*b) && trend_conds.len() >= 3 {
        "BEARISH"
    } else {
        "MIXED"
    };

    let mut out = Map::new();
    out.insert("symbol".into(), json!(symbol));
    out.insert("as_of".into(), json!(now_iso));
    out.insert("price".into(), json!(clean(price)));
    out.insert("daily_change_pct".into(), opt_num(ret_1d, 2));
    out.insert("edge_score".into(), json!(edge_score));
    out.insert("signal".into(), json!(signal));
    out.insert("direction".into(), json!(direction));
    out.insert("setup".into(), json!(setup));
    out.insert("momentum_shift".into(), json!(momentum_shift));
    out.insert("events".into(), json!(events));
    out.insert(
        "trend".into(),
        json!({
            "stack": trend_stack,
            "sma20": opt_num(sma20, 3),
            "sma50": opt_num(sma50, 3),
            "sma200": opt_num(sma200, 3),
            "ema12": opt_num(e12, 3),
            "ema26": opt_num(e26, 3),
            "price_vs_sma20_pct": vs_sma(sma20),
            "price_vs_sma50_pct": vs_sma(sma50),
            "price_vs_sma200_pct": vs_sma(sma200),
        }),
    );
    out.insert(
        "momentum".into(),
        json!({
            "return_1d_pct": opt_num(ret_1d, 2),
            "return_5d_pct": opt_num(ret_5d, 2),
            "return_1mo_pct": opt_num(ret_1mo, 2),
            "return_3mo_pct": opt_num(ret_3mo, 2),
            "return_6mo_pct": opt_num(ret_6mo, 2),
        }),
    );
    out.insert("rsi14".into(), opt_num(rsi14, 2));
    out.insert(
        "macd".into(),
        json!({
            "macd": opt_num(macd_now.map(|m| m.macd), 4),
            "signal": opt_num(macd_now.map(|m| m.signal), 4),
            "histogram": opt_num(macd_now.map(|m| m.hist), 4),
            "state": if macd_now.map(|m| m.hist > 0.0).unwrap_or(false) { "BULLISH" } else if macd_now.is_some() { "BEARISH" } else { "UNKNOWN" },
        }),
    );
    out.insert(
        "bollinger".into(),
        json!({
            "mid": opt_num(boll.map(|b| b.mid), 3),
            "upper": opt_num(boll.map(|b| b.upper), 3),
            "lower": opt_num(boll.map(|b| b.lower), 3),
            "percent_b": opt_num(percent_b, 3),
        }),
    );
    out.insert("atr14".into(), opt_num(atr14, 3));
    out.insert(
        "atr_pct".into(),
        opt_num(atr14.map(|a| a / price * 100.0), 2),
    );
    out.insert(
        "volatility_annualized_pct".into(),
        json!(round_to(volatility, 2)),
    );
    out.insert(
        "volume".into(),
        json!({
            "latest": clean(last_volume),
            "avg_20d": round_to(avg_vol_20, 1),
            "ratio": round_to(volume_ratio, 2),
        }),
    );
    out.insert(
        "range_52w".into(),
        json!({
            "low": clean(lo52),
            "high": clean(hi52),
            "position": round_to(range_pos, 3),
        }),
    );
    out.insert(
        "range_20d".into(),
        json!({
            "low": clean(lo20),
            "high": clean(hi20),
        }),
    );
    out.insert(
        "score_breakdown".into(),
        json!({
            "trend": round_to(trend_score, 1),
            "momentum": round_to(momentum_score, 1),
            "rsi": round_to(rsi_sc, 1),
            "volume": round_to(vol_sc, 1),
            "range_position": round_to(range_sc, 1),
            "macd": round_to(macd_sc, 1),
            "weights": {"trend": 0.30, "momentum": 0.28, "rsi": 0.14, "volume": 0.08, "range_position": 0.10, "macd": 0.10},
        }),
    );
    out.insert(
        "max_drawdown_1y_pct".into(),
        opt_num(Some(max_drawdown(&closes[win_start..]) * 100.0), 2),
    );
    out.insert(
        "fundamentals".into(),
        fundamentals.cloned().unwrap_or_else(|| json!({})),
    );
    out.insert(
        "data".into(),
        json!({
            "source": "Robinhood public endpoints",
            "bars": n,
            "last_bar_date": bars[n - 1].date,
            "quote_updated_at": quote.updated_at,
            "extended_hours_price": quote.extended_hours_price.map(clean),
        }),
    );
    out.insert(
        "note".into(),
        json!("Heuristic technical composite and keyword rules; not a forecast, probability, or investment advice."),
    );
    Ok(Value::Object(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uptrend_bars(n: usize) -> Vec<Bar> {
        (0..n)
            .map(|i| {
                let c = 100.0 + i as f64 * 0.5 + (i as f64 * 0.9).sin() * 4.0;
                Bar {
                    date: format!("2026-{:02}-{:02}", 1 + i / 28, 1 + i % 28),
                    open: c - 0.4,
                    high: c + 1.2,
                    low: c - 1.2,
                    close: c,
                    volume: if i == n - 1 { 2_500_000.0 } else { 1_000_000.0 },
                }
            })
            .collect()
    }

    #[test]
    fn uptrend_scores_bullish_and_has_breakdown() {
        let bars = uptrend_bars(240);
        let quote = Quote {
            symbol: "TEST".into(),
            price: bars.last().unwrap().close,
            bid: 0.0,
            ask: 0.0,
            previous_close: bars[bars.len() - 2].close,
            extended_hours_price: None,
            updated_at: "2026-12-26T00:00:00Z".into(),
            venue_trade_time: None,
            trading_halted: false,
            has_traded: true,
        };
        let v = build_stock_analysis("TEST", &quote, &bars, None, "2026-12-26T00:00:00Z").unwrap();
        let edge = v["edge_score"].as_f64().unwrap();
        assert!(edge > 55.0, "edge={edge}");
        assert_eq!(v["score_breakdown"]["weights"]["trend"], 0.30);
        assert!(v["trend"]["sma200"].as_f64().unwrap() > 0.0);
        assert!(v["events"]
            .as_array()
            .unwrap()
            .contains(&json!("volume_spike")));
        assert!(
            v["setup"].as_str().unwrap() == "BREAKOUT_WATCH"
                || v["setup"].as_str().unwrap() == "TREND_CONTINUATION"
        );
    }

    #[test]
    fn short_history_is_rejected() {
        let bars = uptrend_bars(10);
        let quote = Quote {
            symbol: "TEST".into(),
            price: 105.0,
            bid: 0.0,
            ask: 0.0,
            previous_close: 104.0,
            extended_hours_price: None,
            updated_at: String::new(),
            venue_trade_time: None,
            trading_halted: false,
            has_traded: true,
        };
        assert!(build_stock_analysis("TEST", &quote, &bars, None, "").is_err());
    }

    #[test]
    fn rsi_score_peaks_in_healthy_zone() {
        assert!(rsi_score(60.0) > rsi_score(25.0));
        assert!(rsi_score(60.0) > rsi_score(85.0));
        assert!((0.0..=100.0).contains(&rsi_score(0.0)));
    }
}
