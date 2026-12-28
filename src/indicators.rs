//! Deterministic technical indicators. All series are aligned to the input length
//! and hold `None` where there is not enough history yet.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Bar {
    pub date: String,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct MacdPoint {
    pub macd: f64,
    pub signal: f64,
    pub hist: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct BollingerPoint {
    pub mid: f64,
    pub upper: f64,
    pub lower: f64,
}

pub fn sma(values: &[f64], period: usize) -> Vec<Option<f64>> {
    let n = values.len();
    let mut out = vec![None; n];
    if period == 0 || n < period {
        return out;
    }
    let mut sum: f64 = values[..period].iter().sum();
    out[period - 1] = Some(sum / period as f64);
    for i in period..n {
        sum += values[i] - values[i - period];
        out[i] = Some(sum / period as f64);
    }
    out
}

/// Exponential moving average seeded with an SMA at index `period - 1`.
pub fn ema(values: &[f64], period: usize) -> Vec<Option<f64>> {
    let n = values.len();
    let mut out = vec![None; n];
    if period == 0 || n < period {
        return out;
    }
    let k = 2.0 / (period as f64 + 1.0);
    let mut prev: f64 = values[..period].iter().sum::<f64>() / period as f64;
    out[period - 1] = Some(prev);
    for i in period..n {
        prev = values[i] * k + prev * (1.0 - k);
        out[i] = Some(prev);
    }
    out
}

fn ema_contiguous(values: &[f64], period: usize) -> Vec<Option<f64>> {
    let n = values.len();
    let mut out = vec![None; n];
    if period == 0 || n < period {
        return out;
    }
    let k = 2.0 / (period as f64 + 1.0);
    let mut prev: f64 = values[..period].iter().sum::<f64>() / period as f64;
    out[period - 1] = Some(prev);
    for i in period..n {
        prev = values[i] * k + prev * (1.0 - k);
        out[i] = Some(prev);
    }
    out
}

fn rsi_value(avg_gain: f64, avg_loss: f64) -> f64 {
    if avg_loss <= 0.0 {
        if avg_gain <= 0.0 {
            50.0
        } else {
            100.0
        }
    } else {
        let rs = avg_gain / avg_loss;
        100.0 - 100.0 / (1.0 + rs)
    }
}

/// Wilder's RSI.
pub fn rsi(closes: &[f64], period: usize) -> Vec<Option<f64>> {
    let n = closes.len();
    let mut out = vec![None; n];
    if period == 0 || n <= period {
        return out;
    }
    let mut gains = 0.0;
    let mut losses = 0.0;
    for i in 1..=period {
        let d = closes[i] - closes[i - 1];
        if d > 0.0 {
            gains += d;
        } else {
            losses -= d;
        }
    }
    let p = period as f64;
    let mut avg_gain = gains / p;
    let mut avg_loss = losses / p;
    out[period] = Some(rsi_value(avg_gain, avg_loss));
    for i in (period + 1)..n {
        let d = closes[i] - closes[i - 1];
        let (g, l) = if d > 0.0 { (d, 0.0) } else { (0.0, -d) };
        avg_gain = (avg_gain * (p - 1.0) + g) / p;
        avg_loss = (avg_loss * (p - 1.0) + l) / p;
        out[i] = Some(rsi_value(avg_gain, avg_loss));
    }
    out
}

/// Wilder's Average True Range.
pub fn atr(bars: &[Bar], period: usize) -> Vec<Option<f64>> {
    let n = bars.len();
    let mut out = vec![None; n];
    if period == 0 || n <= period {
        return out;
    }
    let mut tr = vec![0.0; n];
    tr[0] = bars[0].high - bars[0].low;
    for i in 1..n {
        let h = bars[i].high;
        let l = bars[i].low;
        let pc = bars[i - 1].close;
        tr[i] = (h - l).max((h - pc).abs()).max((l - pc).abs());
    }
    let p = period as f64;
    let mut prev: f64 = tr[1..=period].iter().sum::<f64>() / p;
    out[period] = Some(prev);
    for i in (period + 1)..n {
        prev = (prev * (p - 1.0) + tr[i]) / p;
        out[i] = Some(prev);
    }
    out
}

/// Bollinger Bands (SMA midline, population standard deviation).
pub fn bollinger(closes: &[f64], period: usize, mult: f64) -> Vec<Option<BollingerPoint>> {
    let n = closes.len();
    let mut out = vec![None; n];
    if period == 0 || n < period {
        return out;
    }
    for i in (period - 1)..n {
        let window = &closes[i + 1 - period..=i];
        let mean = window.iter().sum::<f64>() / period as f64;
        let var = window
            .iter()
            .map(|x| {
                let d = x - mean;
                d * d
            })
            .sum::<f64>()
            / period as f64;
        let sd = var.sqrt();
        out[i] = Some(BollingerPoint {
            mid: mean,
            upper: mean + mult * sd,
            lower: mean - mult * sd,
        });
    }
    out
}

/// MACD line, signal line and histogram.
pub fn macd(
    closes: &[f64],
    fast: usize,
    slow: usize,
    signal_period: usize,
) -> Vec<Option<MacdPoint>> {
    let n = closes.len();
    let mut out = vec![None; n];
    if n == 0 || fast == 0 || slow == 0 || fast >= slow {
        return out;
    }
    let ef = ema(closes, fast);
    let es = ema(closes, slow);
    let start = slow - 1;
    if n <= start {
        return out;
    }
    let mut line = Vec::with_capacity(n - start);
    for i in start..n {
        match (ef[i], es[i]) {
            (Some(a), Some(b)) => line.push(a - b),
            _ => line.push(0.0),
        }
    }
    let sig = ema_contiguous(&line, signal_period);
    for (j, s) in sig.iter().enumerate() {
        if let Some(sv) = s {
            let i = start + j;
            let mv = line[j];
            out[i] = Some(MacdPoint {
                macd: mv,
                signal: *sv,
                hist: mv - *sv,
            });
        }
    }
    out
}

pub fn simple_returns(closes: &[f64]) -> Vec<f64> {
    closes
        .windows(2)
        .filter(|w| w[0] != 0.0)
        .map(|w| w[1] / w[0] - 1.0)
        .collect()
}

pub fn log_returns(closes: &[f64]) -> Vec<f64> {
    closes
        .windows(2)
        .filter(|w| w[0] > 0.0 && w[1] > 0.0)
        .map(|w| (w[1] / w[0]).ln())
        .collect()
}

pub fn mean(values: &[f64]) -> f64 {
    if values.is_empty() {
        0.0
    } else {
        values.iter().sum::<f64>() / values.len() as f64
    }
}

/// Sample standard deviation (n - 1).
pub fn std_dev(values: &[f64]) -> f64 {
    let n = values.len();
    if n < 2 {
        return 0.0;
    }
    let m = mean(values);
    let var = values.iter().map(|x| (x - m).powi(2)).sum::<f64>() / (n - 1) as f64;
    var.sqrt()
}

/// Maximum drawdown of an equity curve as a negative fraction (e.g. -0.2 = -20%).
pub fn max_drawdown(equity: &[f64]) -> f64 {
    let mut peak = f64::MIN;
    let mut worst = 0.0f64;
    for &e in equity {
        if e > peak {
            peak = e;
        }
        if peak > 0.0 {
            let dd = e / peak - 1.0;
            if dd < worst {
                worst = dd;
            }
        }
    }
    worst
}

pub fn annualized_volatility(closes: &[f64]) -> f64 {
    let r = log_returns(closes);
    if r.len() < 2 {
        return 0.0;
    }
    std_dev(&r) * 252f64.sqrt()
}

pub fn last_some<T: Copy>(series: &[Option<T>]) -> Option<T> {
    series.iter().rev().find_map(|x| *x)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bars_from_closes(closes: &[f64]) -> Vec<Bar> {
        closes
            .iter()
            .enumerate()
            .map(|(i, &c)| Bar {
                date: format!("2026-01-{:02}", i + 1),
                open: c - 0.5,
                high: c + 1.0,
                low: c - 1.0,
                close: c,
                volume: 1000.0,
            })
            .collect()
    }

    #[test]
    fn sma_and_ema_basics() {
        let v = [1.0, 2.0, 3.0, 4.0, 5.0];
        let s = sma(&v, 3);
        assert_eq!(s[1], None);
        assert_eq!(s[2], Some(2.0));
        assert_eq!(s[4], Some(4.0));
        let e = ema(&v, 3);
        assert_eq!(e[2], Some(2.0));
        assert!(e[3].unwrap() > 2.0 && e[3].unwrap() < 4.0);
        assert_eq!(sma(&v, 10), vec![None; 5]);
    }

    #[test]
    fn rsi_extremes_and_flat() {
        let up: Vec<f64> = (0..30).map(|i| 100.0 + i as f64).collect();
        let r = rsi(&up, 14);
        assert!((r[29].unwrap() - 100.0).abs() < 1e-9);
        let flat = vec![50.0; 30];
        let rf = rsi(&flat, 14);
        assert!((rf[29].unwrap() - 50.0).abs() < 1e-9);
        let down: Vec<f64> = (0..30).map(|i| 100.0 - i as f64).collect();
        let rd = rsi(&down, 14);
        assert!(rd[29].unwrap() < 1e-9);
    }

    #[test]
    fn atr_and_bollinger_are_positive() {
        let closes: Vec<f64> = (0..40)
            .map(|i| 100.0 + (i as f64 * 0.4).sin() * 3.0)
            .collect();
        let bars = bars_from_closes(&closes);
        let a = atr(&bars, 14);
        assert!(a[13].is_none());
        assert!(a[39].unwrap() > 0.0);
        let b = bollinger(&closes, 20, 2.0);
        let bb = b[39].unwrap();
        assert!(bb.upper > bb.mid && bb.mid > bb.lower);
    }

    #[test]
    fn macd_defined_after_warmup() {
        let closes: Vec<f64> = (0..60).map(|i| 100.0 + i as f64 * 0.5).collect();
        let m = macd(&closes, 12, 26, 9);
        assert!(m[32].is_none());
        assert!(m[33].is_some());
        let p = m[59].unwrap();
        assert!(p.macd > 0.0);
        assert!((p.hist - (p.macd - p.signal)).abs() < 1e-12);
    }

    #[test]
    fn drawdown_and_vol() {
        assert!((max_drawdown(&[100.0, 120.0, 90.0, 110.0]) + 0.25).abs() < 1e-9);
        let closes: Vec<f64> = (0..10).map(|i| 100.0 + i as f64).collect();
        assert!(annualized_volatility(&closes) >= 0.0);
        assert!(std_dev(&[1.0, 2.0, 3.0]) > 0.8);
    }
}
