//! Historical replay: walk a bracket plan (entry, target, stop, holding time)
//! through a symbol's own daily bars. Distances are in ATRs, so a plan drawn on
//! today's price is compared like for like with days when the stock was cheaper
//! or calmer.
//!
//! Daily bars cannot show what happened first inside a day, so every ambiguity
//! is resolved against the trade: a stop and target on the same bar is a stop,
//! and a target on the fill day only counts when the bar proves it came later.

use crate::indicators::{atr, rsi, sma, Bar};
use crate::knowledge::{Condition, Setup, Strategy};
use crate::util::round_to;
use serde::Serialize;
use std::collections::HashMap;

/// Per-day market backdrop keyed by date: SPY % above its 50 and 200-day SMA.
pub type Backdrop = HashMap<String, (Option<f64>, Option<f64>)>;

pub struct Series {
    pub bars: Vec<Bar>,
    pub atr: Vec<Option<f64>>,
    sma20: Vec<Option<f64>>,
    sma50: Vec<Option<f64>>,
    sma200: Vec<Option<f64>>,
    rsi14: Vec<Option<f64>>,
    rsi2: Vec<Option<f64>>,
    spy: Vec<(Option<f64>, Option<f64>)>,
}

fn pct_above(x: f64, base: Option<f64>) -> Option<f64> {
    base.filter(|b| *b > 0.0).map(|b| (x / b - 1.0) * 100.0)
}

pub fn backdrop(spy: &[Bar]) -> Backdrop {
    let closes: Vec<f64> = spy.iter().map(|b| b.close).collect();
    let (s50, s200) = (sma(&closes, 50), sma(&closes, 200));
    spy.iter()
        .enumerate()
        .map(|(i, b)| {
            (
                b.date.clone(),
                (pct_above(b.close, s50[i]), pct_above(b.close, s200[i])),
            )
        })
        .collect()
}

impl Series {
    pub fn new(bars: Vec<Bar>, spy: &Backdrop) -> Self {
        let closes: Vec<f64> = bars.iter().map(|b| b.close).collect();
        let spy = bars
            .iter()
            .map(|b| spy.get(&b.date).copied().unwrap_or((None, None)))
            .collect();
        Series {
            atr: atr(&bars, 14),
            sma20: sma(&closes, 20),
            sma50: sma(&closes, 50),
            sma200: sma(&closes, 200),
            rsi14: rsi(&closes, 14),
            rsi2: rsi(&closes, 2),
            spy,
            bars,
        }
    }

    pub fn high20(&self, i: usize) -> Option<f64> {
        (i >= 19).then(|| {
            self.bars[i - 19..=i]
                .iter()
                .map(|b| b.high)
                .fold(f64::MIN, f64::max)
        })
    }

    /// A technical fact as it was knowable at the close of bar `i`.
    pub fn fact(&self, i: usize, name: &str) -> Option<f64> {
        let b = &self.bars[i];
        let c = b.close;
        let a = self.atr[i].filter(|a| *a > 0.0);
        let back = |n: usize| (i >= n).then(|| (c / self.bars[i - n].close - 1.0) * 100.0);
        let last20 = |f: &dyn Fn(&Bar) -> f64| {
            (i >= 19).then(|| self.bars[i - 19..=i].iter().map(f).sum::<f64>() / 20.0)
        };
        match name {
            "price" => Some(c),
            "atr" => a,
            "atr_pct" => a.map(|a| a / c * 100.0),
            "rsi14" => self.rsi14[i],
            "rsi2" => self.rsi2[i],
            "rvol" => last20(&|b| b.volume)
                .filter(|v| *v > 0.0)
                .map(|v| b.volume / v),
            "price_vs_sma20_atr" => Some((c - self.sma20[i]?) / a?),
            "price_vs_sma50_pct" => pct_above(c, self.sma50[i]),
            "price_vs_sma200_pct" => pct_above(c, self.sma200[i]),
            "trend_stacked" => {
                let (x, y, z) = (self.sma20[i]?, self.sma50[i]?, self.sma200[i]?);
                Some(f64::from(u8::from(x > y && y > z)))
            }
            "ret_5d_pct" => back(5),
            "ret_1mo_pct" => back(21),
            "dist_high20_atr" => Some((self.high20(i)? - c) / a?),
            "range_pos_5d" => {
                if i < 4 {
                    return None;
                }
                let w = &self.bars[i - 4..=i];
                let hi = w.iter().map(|b| b.high).fold(f64::MIN, f64::max);
                let lo = w.iter().map(|b| b.low).fold(f64::MAX, f64::min);
                (hi > lo).then_some((c - lo) / (hi - lo))
            }
            "avg_range_20d" => last20(&|b| b.high - b.low),
            "dollar_volume_m" => last20(&|b| b.close * b.volume / 1e6),
            "spy_vs_sma50_pct" => self.spy[i].0,
            "spy_vs_sma200_pct" => self.spy[i].1,
            _ => None,
        }
    }

    pub fn matches(&self, i: usize, when: &[Condition]) -> bool {
        when.iter().all(|c| c.holds(self.fact(i, &c.fact)))
    }
}

/// A plan with every distance in ATRs.
#[derive(Clone, Debug)]
pub struct Bracket {
    pub setup: Setup,
    /// Entry offset from the close (or from the 20-day high).
    pub entry: f64,
    pub from_high20: bool,
    pub stop: f64,
    pub target: f64,
    pub hold: usize,
}

impl Bracket {
    pub fn from_strategy(s: &Strategy) -> Self {
        Bracket {
            setup: s.plan.setup,
            entry: s.plan.entry_atr,
            from_high20: s.plan.from.as_deref() == Some("high20"),
            stop: s.plan.stop_atr,
            target: s.plan.target_atr,
            hold: s.plan.hold,
        }
    }

    pub fn entry_price(&self, s: &Series, i: usize, price: f64, atr: f64) -> f64 {
        let anchor = if self.from_high20 {
            s.high20(i).unwrap_or(price)
        } else {
            price
        };
        anchor + self.entry * atr
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Evidence {
    pub signals: usize,
    pub trades: usize,
    pub win_pct: Option<f64>,
    pub target_hit_pct: Option<f64>,
    pub stop_hit_pct: Option<f64>,
    /// Average result per trade in R, after costs.
    pub avg_r: Option<f64>,
    pub t_score: Option<f64>,
    pub older_half_avg_r: Option<f64>,
    pub newer_half_avg_r: Option<f64>,
    /// Average pulled toward zero for small samples; used only for ranking.
    pub shrunk_r: f64,
    pub label: &'static str,
    pub from: String,
    pub to: String,
}

impl Evidence {
    pub fn both_halves_positive(&self) -> Option<bool> {
        Some(self.older_half_avg_r? > 0.0 && self.newer_half_avg_r? > 0.0)
    }
}

/// Round-trip cost per share: 2 cents or 0.04% of price, whichever is larger.
pub fn round_trip_cost(price: f64) -> f64 {
    (price * 0.0004).max(0.02)
}

enum Exit {
    Target,
    Stop,
    Time,
}

/// Replay `plan` after every bar that satisfies `when` (empty = every day).
/// One position at a time, like a real account. `trials` is how many plans were
/// compared to find this one: the bar for "SUPPORTIVE" rises with it.
pub fn replay(s: &Series, plan: &Bracket, when: &[Condition], trials: usize) -> Evidence {
    replay_on(s, plan, |i| s.matches(i, when), trials)
}

/// [`replay`] for signals that are not knowledge-map conditions, such as the
/// day-by-day output of a slate strategy's own classifier.
pub fn replay_on(
    s: &Series,
    plan: &Bracket,
    signal: impl Fn(usize) -> bool,
    trials: usize,
) -> Evidence {
    let n = s.bars.len();
    // Same warm-up for filtered and unfiltered runs, so they stay comparable.
    let start = 200.min(n / 3).max(20);
    let mid = start + n.saturating_sub(start) / 2;
    let (mut signals, mut targets, mut stops) = (0, 0, 0);
    let mut results: Vec<(usize, f64)> = Vec::new();
    let mut i = start;
    while i + plan.hold < n {
        let atr = match s.atr[i] {
            Some(a) if a > 0.0 && signal(i) => a,
            _ => {
                i += 1;
                continue;
            }
        };
        signals += 1;
        let entry = plan.entry_price(s, i, s.bars[i].close, atr);
        let stop = entry - plan.stop * atr;
        let target = entry + plan.target * atr;
        let first = &s.bars[i + 1];
        let (filled, at_open) = match plan.setup {
            Setup::Limit => (first.low <= entry, first.open <= entry),
            Setup::Breakout => (first.high >= entry, first.open >= entry),
        };
        if !filled || stop <= 0.0 {
            i += 1;
            continue;
        }
        let fill = if at_open { first.open } else { entry };
        let last = i + plan.hold;
        let mut exit = (last, s.bars[last].close, Exit::Time);
        for (j, b) in s.bars.iter().enumerate().take(last + 1).skip(i + 1) {
            let entry_day = j == i + 1;
            if b.low <= stop {
                // A gap below the stop fills at the open, not at the stop.
                let px = if entry_day {
                    stop.min(fill)
                } else {
                    stop.min(b.open)
                };
                exit = (j, px, Exit::Stop);
                break;
            }
            if b.high >= target && (!entry_day || at_open || b.close >= target) {
                let px = if entry_day {
                    target.max(fill)
                } else {
                    target.max(b.open)
                };
                exit = (j, px, Exit::Target);
                break;
            }
        }
        match exit.2 {
            Exit::Target => targets += 1,
            Exit::Stop => stops += 1,
            Exit::Time => {}
        }
        results.push((i, (exit.1 - fill - round_trip_cost(fill)) / (entry - stop)));
        i = exit.0;
    }
    let rs: Vec<f64> = results.iter().map(|x| x.1).collect();
    let k = rs.len();
    let avg = |v: &[f64]| (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64);
    let avg_r = avg(&rs);
    let t = avg_r.filter(|_| k >= 2).and_then(|m| {
        let var = rs.iter().map(|r| (r - m).powi(2)).sum::<f64>() / (k - 1) as f64;
        (var > 1e-12).then(|| m / (var / k as f64).sqrt())
    });
    let half = |newer: bool| {
        let v: Vec<f64> = results
            .iter()
            .filter(|(i, _)| (*i >= mid) == newer)
            .map(|x| x.1)
            .collect();
        avg(&v)
    };
    let (older, newer) = (half(false), half(true));
    let t_needed = (2.0 * (trials.max(1) as f64).ln()).sqrt().max(2.0);
    let label = match avg_r {
        _ if k < 30 => "TOO_FEW_TRADES",
        Some(m) if m <= 0.0 => "NEGATIVE",
        Some(_)
            if t.is_some_and(|t| t >= t_needed)
                && older.is_some_and(|x| x > 0.0)
                && newer.is_some_and(|x| x > 0.0) =>
        {
            "SUPPORTIVE"
        }
        _ => "INCONCLUSIVE",
    };
    let pct = |x: usize| (k > 0).then(|| round_to(x as f64 / k as f64 * 100.0, 1));
    let r3 = |x: Option<f64>| x.map(|x| round_to(x, 3));
    Evidence {
        signals,
        trades: k,
        win_pct: pct(rs.iter().filter(|r| **r > 0.0).count()),
        target_hit_pct: pct(targets),
        stop_hit_pct: pct(stops),
        avg_r: r3(avg_r),
        t_score: t.map(|x| round_to(x, 2)),
        older_half_avg_r: r3(older),
        newer_half_avg_r: r3(newer),
        shrunk_r: round_to(avg_r.unwrap_or(0.0) * k as f64 / (k as f64 + 50.0), 4),
        label,
        from: s
            .bars
            .get(start)
            .map(|b| b.date.clone())
            .unwrap_or_default(),
        to: s.bars.last().map(|b| b.date.clone()).unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(i: usize, o: f64, h: f64, l: f64, c: f64) -> Bar {
        let (y, m, d) = crate::util::civil_from_days(18_000 + i as i64);
        Bar {
            date: format!("{y:04}-{m:02}-{d:02}"),
            open: o,
            high: h,
            low: l,
            close: c,
            volume: 1e6,
        }
    }

    fn plan(setup: Setup, entry: f64, stop: f64, target: f64, hold: usize) -> Bracket {
        Bracket {
            setup,
            entry,
            from_high20: false,
            stop,
            target,
            hold,
        }
    }

    /// Flat history (close 100, ATR 2) with custom bars placed after index 40.
    fn flat_then(tail: &[(f64, f64, f64, f64)]) -> Series {
        let mut bars: Vec<Bar> = (0..41).map(|i| bar(i, 100.0, 101.0, 99.0, 100.0)).collect();
        for (k, t) in tail.iter().enumerate() {
            bars.push(bar(41 + k, t.0, t.1, t.2, t.3));
        }
        Series::new(bars, &Backdrop::new())
    }

    fn only_bar_40(s: &Series, p: &Bracket) -> Evidence {
        // Cut the series so the single signal is the last flat bar.
        let start = 40;
        let mut cut = Series::new(s.bars[start - 20..].to_vec(), &Backdrop::new());
        cut.atr = vec![None; cut.bars.len()];
        cut.atr[20] = Some(2.0);
        replay(&cut, p, &[], 1)
    }

    #[test]
    fn stop_wins_when_both_touch_same_day() {
        let s = flat_then(&[(100.0, 110.0, 90.0, 100.0)]);
        let e = only_bar_40(&s, &plan(Setup::Limit, 0.0, 1.0, 1.0, 1));
        assert_eq!((e.trades, e.stop_hit_pct), (1, Some(100.0)));
        // stop 98, risk 2, cost 0.04
        assert_eq!(e.avg_r, Some(-1.02));
    }

    #[test]
    fn gap_through_stop_loses_more_than_one_r() {
        let s = flat_then(&[(100.0, 100.5, 99.5, 100.0), (94.0, 95.0, 93.0, 94.0)]);
        let e = only_bar_40(&s, &plan(Setup::Limit, 0.0, 1.0, 1.0, 2));
        assert_eq!(e.avg_r, Some(-3.02));
    }

    #[test]
    fn fill_day_target_needs_proof_it_came_after_the_fill() {
        // Limit at 99 fills intraday; the high may have printed first.
        let s = flat_then(&[(100.5, 103.0, 98.9, 99.5)]);
        let e = only_bar_40(&s, &plan(Setup::Limit, -0.5, 1.0, 1.0, 1));
        assert_eq!(e.target_hit_pct, Some(0.0));
        // Opening at the limit proves the high came later.
        let s = flat_then(&[(99.0, 103.0, 98.9, 99.5)]);
        let e = only_bar_40(&s, &plan(Setup::Limit, -0.5, 1.0, 1.0, 1));
        assert_eq!(e.target_hit_pct, Some(100.0));
    }

    #[test]
    fn unfilled_orders_are_not_trades() {
        let s = flat_then(&[(102.0, 103.0, 101.0, 102.0)]);
        let e = only_bar_40(&s, &plan(Setup::Limit, -0.5, 1.0, 1.0, 1));
        assert_eq!((e.signals, e.trades), (1, 0));
        assert_eq!(e.avg_r, None);
        let e = only_bar_40(&s, &plan(Setup::Breakout, 2.0, 1.0, 1.0, 1));
        assert_eq!(e.trades, 0);
    }

    #[test]
    fn a_coin_flip_walk_is_never_called_supportive() {
        // Deterministic pseudo-random walk: no edge exists by construction.
        let mut x: u64 = 12345;
        let mut supportive = 0;
        for _ in 0..40 {
            let mut c = 100.0;
            let mut bars = Vec::new();
            for i in 0..1000 {
                let mut path = [0.0; 13];
                path[0] = c;
                for k in 1..13 {
                    x ^= x << 13;
                    x ^= x >> 7;
                    x ^= x << 17;
                    let up = x % 2 == 0;
                    path[k] = path[k - 1] * if up { 1.004 } else { 1.0 / 1.004 };
                }
                let hi = path.iter().cloned().fold(f64::MIN, f64::max);
                let lo = path.iter().cloned().fold(f64::MAX, f64::min);
                bars.push(bar(i, c, hi, lo, path[12]));
                c = path[12];
            }
            let s = Series::new(bars, &Backdrop::new());
            let e = replay(&s, &plan(Setup::Limit, 0.0, 1.0, 1.0, 2), &[], 40);
            assert!(e.trades > 200);
            supportive += usize::from(e.label == "SUPPORTIVE");
        }
        assert!(supportive <= 1, "{supportive} of 40 random walks");
    }

    #[test]
    fn a_real_edge_is_recognised_and_belongs_to_the_setup() {
        // Noise, except that every tenth day is followed by a steady climb.
        let mut x: u64 = 777;
        let mut c = 100.0;
        let bars: Vec<Bar> = (0..1200)
            .map(|i| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                let noise = (x % 2001) as f64 / 1000.0 - 1.0;
                let lift = if i % 10 == 1 || i % 10 == 2 {
                    0.9
                } else {
                    -0.2
                };
                let o = c;
                c += noise + lift;
                bar(i, o, o.max(c) + 0.3, o.min(c) - 0.3, c)
            })
            .collect();
        let s = Series::new(bars, &Backdrop::new());
        let p = plan(Setup::Limit, 0.2, 1.0, 1.0, 2);
        let on_setup = replay_on(&s, &p, |i| i % 10 == 0, 100);
        let any_day = replay(&s, &p, &[], 1);
        assert_eq!(on_setup.label, "SUPPORTIVE", "{on_setup:?}");
        assert!(on_setup.avg_r > any_day.avg_r);
    }

    #[test]
    fn facts_use_only_data_up_to_the_signal_bar() {
        let bars: Vec<Bar> = (0..300)
            .map(|i| {
                let c = 100.0 + (i as f64 * 0.7).sin() * 5.0 + i as f64 * 0.1;
                bar(i, c - 0.2, c + 1.0, c - 1.0, c)
            })
            .collect();
        let full = Series::new(bars.clone(), &backdrop(&bars));
        let cut = Series::new(bars[..=250].to_vec(), &backdrop(&bars[..=250]));
        for f in crate::knowledge::TECH_FACTS {
            assert_eq!(full.fact(250, f), cut.fact(250, f), "{f} looks ahead");
            assert!(full.fact(250, f).is_some(), "{f} missing");
        }
    }
}
