//! Long-only daily backtester with next-open execution (no lookahead) and costs.

use crate::indicators::{max_drawdown, mean, rsi, sma, std_dev, Bar};
use crate::util::round_to;
use serde_json::{json, Value};

#[derive(Clone, Debug)]
pub struct BacktestParams {
    pub strategy: String,
    pub fast: usize,
    pub slow: usize,
    pub rsi_period: usize,
    pub rsi_buy: f64,
    pub rsi_sell: f64,
    pub momentum_lookback: usize,
    pub fee_bps: f64,
    pub initial_cash: f64,
    pub risk_free_rate: f64,
}

impl Default for BacktestParams {
    fn default() -> Self {
        BacktestParams {
            strategy: "sma_cross".into(),
            fast: 20,
            slow: 50,
            rsi_period: 14,
            rsi_buy: 30.0,
            rsi_sell: 70.0,
            momentum_lookback: 60,
            fee_bps: 5.0,
            initial_cash: 100_000.0,
            risk_free_rate: 0.02,
        }
    }
}

fn desired_positions(bars: &[Bar], p: &BacktestParams) -> Result<Vec<bool>, String> {
    let n = bars.len();
    let closes: Vec<f64> = bars.iter().map(|b| b.close).collect();
    match p.strategy.as_str() {
        "buy_and_hold" => Ok(vec![true; n]),
        "sma_cross" => {
            let f = sma(&closes, p.fast);
            let s = sma(&closes, p.slow);
            Ok((0..n)
                .map(|i| match (f[i], s[i]) {
                    (Some(a), Some(b)) => a > b,
                    _ => false,
                })
                .collect())
        }
        "rsi_mean_reversion" => {
            let r = rsi(&closes, p.rsi_period);
            let mut out = vec![false; n];
            let mut state = false;
            for i in 0..n {
                if let Some(value) = r[i] {
                    if !state && value <= p.rsi_buy {
                        state = true;
                    } else if state && value >= p.rsi_sell {
                        state = false;
                    }
                }
                out[i] = state;
            }
            Ok(out)
        }
        "momentum" => Ok((0..n)
            .map(|i| {
                if i < p.momentum_lookback {
                    false
                } else {
                    closes[i] > closes[i - p.momentum_lookback]
                }
            })
            .collect()),
        other => Err(format!(
            "unknown strategy '{other}'; use sma_cross, rsi_mean_reversion, momentum or buy_and_hold"
        )),
    }
}

struct Trade {
    entry_date: String,
    entry_price: f64,
    exit_date: String,
    exit_price: f64,
    quantity: f64,
    pnl: f64,
    return_pct: f64,
    days_held: usize,
    exit_reason: &'static str,
}

pub fn validate_params(p: &BacktestParams, bars_len: usize) -> Result<(), String> {
    if p.initial_cash <= 0.0 || !p.initial_cash.is_finite() {
        return Err("initial_cash must be positive".into());
    }
    if !(0.0..=100.0).contains(&p.fee_bps) {
        return Err("fee_bps must be between 0 and 100".into());
    }
    if !(0.0..=0.25).contains(&p.risk_free_rate) {
        return Err("risk_free_rate must be between 0 and 0.25".into());
    }
    match p.strategy.as_str() {
        "buy_and_hold" => {
            if bars_len < 2 {
                return Err("need at least 2 bars".into());
            }
        }
        "sma_cross" => {
            if p.fast < 2 || p.slow < 3 || p.fast >= p.slow {
                return Err("sma_cross requires 2 <= fast < slow".into());
            }
            if p.slow > 250 {
                return Err("slow moving average must be <= 250".into());
            }
            if bars_len < p.slow + 3 {
                return Err(format!(
                    "not enough bars for sma_cross({fast}/{slow}): got {bars_len}, need at least {}",
                    p.slow + 3,
                    fast = p.fast,
                    slow = p.slow
                ));
            }
        }
        "rsi_mean_reversion" => {
            if !(2..=100).contains(&p.rsi_period) {
                return Err("rsi_period must be between 2 and 100".into());
            }
            if !(1.0..100.0).contains(&p.rsi_buy) || !(1.0..100.0).contains(&p.rsi_sell) {
                return Err("rsi_buy and rsi_sell must be between 1 and 100".into());
            }
            if p.rsi_buy >= p.rsi_sell {
                return Err("rsi_buy must be less than rsi_sell".into());
            }
            if bars_len < p.rsi_period + 3 {
                return Err("not enough bars for the chosen RSI period".into());
            }
        }
        "momentum" => {
            if !(2..=250).contains(&p.momentum_lookback) {
                return Err("momentum_lookback must be between 2 and 250".into());
            }
            if bars_len < p.momentum_lookback + 3 {
                return Err("not enough bars for the chosen momentum lookback".into());
            }
        }
        _ => return Err("unknown strategy".into()),
    }
    Ok(())
}

pub fn run_backtest(bars: &[Bar], p: &BacktestParams) -> Result<Value, String> {
    validate_params(p, bars.len())?;
    let n = bars.len();
    let fee = p.fee_bps / 10_000.0;
    let signals = desired_positions(bars, p)?;

    let mut cash = p.initial_cash;
    let mut qty = 0.0f64;
    let mut entry_idx: Option<usize> = None;
    let mut cost_basis = 0.0f64;
    let mut equity = vec![p.initial_cash; n];
    let mut in_position = vec![false; n];
    let mut trades: Vec<Trade> = Vec::new();
    let mut fees_paid = 0.0f64;

    let buy =
        |price: f64, cash: &mut f64, qty: &mut f64, cost_basis: &mut f64, fees: &mut f64| -> f64 {
            let q = *cash / (price * (1.0 + fee));
            let fee_amount = q * price * fee;
            let spent = q * price + fee_amount;
            *fees += fee_amount;
            *qty = q;
            *cost_basis = spent;
            *cash -= spent;
            q
        };
    let sell = |price: f64,
                qty: &mut f64,
                cost_basis: f64,
                cash: &mut f64,
                fees: &mut f64|
     -> (f64, f64) {
        let gross = *qty * price;
        let fee_amount = gross * fee;
        let proceeds = gross - fee_amount;
        *fees += fee_amount;
        *cash += proceeds;
        *qty = 0.0;
        (proceeds, proceeds - cost_basis)
    };

    if p.strategy == "buy_and_hold" {
        let price = bars[0].open;
        buy(price, &mut cash, &mut qty, &mut cost_basis, &mut fees_paid);
        entry_idx = Some(0);
        in_position[0] = true;
        equity[0] = cash + qty * bars[0].close;
    } else {
        // Day 0: stay in cash; signals from day 0 close execute at day 1 open.
        equity[0] = cash;
    }

    for i in 1..n {
        let want_long = signals[i - 1];
        let held = qty > 0.0;
        if want_long && !held {
            let price = bars[i].open;
            if price > 0.0 {
                buy(price, &mut cash, &mut qty, &mut cost_basis, &mut fees_paid);
                entry_idx = Some(i);
            }
        } else if !want_long && held {
            let price = bars[i].open;
            let sold_qty = qty;
            let (proceeds, pnl) = sell(price, &mut qty, cost_basis, &mut cash, &mut fees_paid);
            if let Some(ei) = entry_idx.take() {
                trades.push(Trade {
                    entry_date: bars[ei].date.clone(),
                    entry_price: bars[ei].open,
                    exit_date: bars[i].date.clone(),
                    exit_price: price,
                    quantity: sold_qty,
                    pnl,
                    return_pct: if cost_basis > 0.0 {
                        (proceeds / cost_basis - 1.0) * 100.0
                    } else {
                        0.0
                    },
                    days_held: i - ei,
                    exit_reason: "signal",
                });
            }
        }
        in_position[i] = qty > 0.0;
        equity[i] = cash + qty * bars[i].close;
    }

    // Liquidate any open position at the last close for reporting.
    if qty > 0.0 {
        let price = bars[n - 1].close;
        let sold_qty = qty;
        let (proceeds, pnl) = sell(price, &mut qty, cost_basis, &mut cash, &mut fees_paid);
        if let Some(ei) = entry_idx.take() {
            trades.push(Trade {
                entry_date: bars[ei].date.clone(),
                entry_price: bars[ei].open,
                exit_date: bars[n - 1].date.clone(),
                exit_price: price,
                quantity: sold_qty,
                pnl,
                return_pct: if cost_basis > 0.0 {
                    (proceeds / cost_basis - 1.0) * 100.0
                } else {
                    0.0
                },
                days_held: (n - 1).saturating_sub(ei),
                exit_reason: "end_of_data",
            });
        }
        equity[n - 1] = cash;
        in_position[n - 1] = false;
    }

    let final_equity = equity[n - 1];
    let total_return = (final_equity / p.initial_cash - 1.0) * 100.0;
    let buy_hold_return = (bars[n - 1].close / bars[0].close - 1.0) * 100.0;
    let daily: Vec<f64> = equity[1..]
        .iter()
        .zip(equity[..n - 1].iter())
        .filter(|(_, prev)| **prev > 0.0)
        .map(|(cur, prev)| cur / prev - 1.0)
        .collect();
    let years = (n - 1) as f64 / 252.0;
    let cagr = if years > 0.0 && final_equity > 0.0 {
        ((final_equity / p.initial_cash).powf(1.0 / years) - 1.0) * 100.0
    } else {
        0.0
    };
    let sd = std_dev(&daily);
    let mean_d = mean(&daily);
    let rf_daily = p.risk_free_rate / 252.0;
    let ann_vol = sd * 252f64.sqrt() * 100.0;
    let sharpe = if sd > 0.0 {
        (mean_d - rf_daily) / sd * 252f64.sqrt()
    } else {
        0.0
    };
    let max_dd = max_drawdown(&equity) * 100.0;
    let exit_count = in_position.iter().filter(|x| **x).count();
    let exposure_pct = if p.strategy == "buy_and_hold" {
        (n.saturating_sub(1)) as f64 / n as f64 * 100.0
    } else if n > 0 {
        exit_count as f64 / n as f64 * 100.0
    } else {
        0.0
    };

    let wins: Vec<&Trade> = trades.iter().filter(|t| t.pnl > 0.0).collect();
    let losses: Vec<&Trade> = trades.iter().filter(|t| t.pnl <= 0.0).collect();
    let gross_profit: f64 = wins.iter().map(|t| t.pnl).sum();
    let gross_loss: f64 = losses.iter().map(|t| -t.pnl).sum();
    let win_rate = if trades.is_empty() {
        0.0
    } else {
        wins.len() as f64 / trades.len() as f64 * 100.0
    };
    let avg_win = if wins.is_empty() {
        0.0
    } else {
        wins.iter().map(|t| t.return_pct).sum::<f64>() / wins.len() as f64
    };
    let avg_loss = if losses.is_empty() {
        0.0
    } else {
        losses.iter().map(|t| t.return_pct).sum::<f64>() / losses.len() as f64
    };
    let avg_trade = if trades.is_empty() {
        0.0
    } else {
        trades.iter().map(|t| t.return_pct).sum::<f64>() / trades.len() as f64
    };
    let profit_factor = if gross_loss > 0.0 {
        json!(round_to(gross_profit / gross_loss, 3))
    } else if gross_profit > 0.0 {
        json!(null)
    } else {
        json!(0.0)
    };
    let avg_days = if trades.is_empty() {
        0.0
    } else {
        trades.iter().map(|t| t.days_held as f64).sum::<f64>() / trades.len() as f64
    };

    let trade_json: Vec<Value> = trades
        .iter()
        .take(200)
        .map(|t| {
            json!({
                "entry_date": t.entry_date,
                "entry_price": round_to(t.entry_price, 4),
                "exit_date": t.exit_date,
                "exit_price": round_to(t.exit_price, 4),
                "quantity": round_to(t.quantity, 4),
                "pnl": round_to(t.pnl, 2),
                "return_pct": round_to(t.return_pct, 2),
                "days_held": t.days_held,
                "exit_reason": t.exit_reason,
            })
        })
        .collect();

    let mut result = json!({
        "strategy": p.strategy,
        "parameters": {
            "fast": if p.strategy == "sma_cross" { json!(p.fast) } else { Value::Null },
            "slow": if p.strategy == "sma_cross" { json!(p.slow) } else { Value::Null },
            "rsi_period": if p.strategy == "rsi_mean_reversion" { json!(p.rsi_period) } else { Value::Null },
            "rsi_buy": if p.strategy == "rsi_mean_reversion" { json!(p.rsi_buy) } else { Value::Null },
            "rsi_sell": if p.strategy == "rsi_mean_reversion" { json!(p.rsi_sell) } else { Value::Null },
            "momentum_lookback": if p.strategy == "momentum" { json!(p.momentum_lookback) } else { Value::Null },
            "fee_bps_per_side": p.fee_bps,
            "initial_cash": p.initial_cash,
            "risk_free_rate": p.risk_free_rate,
        },
        "period": {
            "start_date": bars[0].date,
            "end_date": bars[n - 1].date,
            "bars": n,
            "first_close": round_to(bars[0].close, 4),
            "last_close": round_to(bars[n - 1].close, 4),
        },
        "metrics": {
            "final_equity": round_to(final_equity, 2),
            "total_return_pct": round_to(total_return, 2),
            "cagr_pct": round_to(cagr, 2),
            "buy_and_hold_return_pct": round_to(buy_hold_return, 2),
            "excess_vs_buy_and_hold_pct": round_to(total_return - buy_hold_return, 2),
            "annualized_volatility_pct": round_to(ann_vol, 2),
            "sharpe_ratio": round_to(sharpe, 2),
            "max_drawdown_pct": round_to(max_dd, 2),
            "exposure_pct": round_to(exposure_pct, 1),
            "trades": trades.len(),
            "win_rate_pct": round_to(win_rate, 1),
            "avg_trade_return_pct": round_to(avg_trade, 2),
            "avg_win_return_pct": round_to(avg_win, 2),
            "avg_loss_return_pct": round_to(avg_loss, 2),
            "profit_factor": profit_factor,
            "avg_days_held": round_to(avg_days, 1),
            "fees_paid_total": round_to(fees_paid, 2),
        },
        "trades": trade_json,
        "assumptions": [
            "Long-only; all-in position sizing; fractional shares.",
            "Signals use each day's close; orders execute at the NEXT day's open (no lookahead). Buy-and-hold buys the first open.",
            "fee_bps is charged on both buy and sell notional; no slippage, taxes, or dividends modeled.",
            "Any open position is liquidated at the last close for reporting.",
            "Past simulated performance does not predict future returns; this is not investment advice."
        ],
        "note": "Heuristic demonstration only; backtests are sensitive to the chosen period and costs. Not investment advice.",
    });
    if trades.len() > 200 {
        result["trades_truncated"] = json!(true);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(i: usize, price: f64) -> Bar {
        Bar {
            date: format!("2026-01-{:02}", i + 1),
            open: price,
            high: price * 1.01,
            low: price * 0.99,
            close: price,
            volume: 1_000_000.0,
        }
    }

    #[test]
    fn buy_and_hold_matches_price_return_net_of_fees() {
        let bars: Vec<Bar> = vec![100.0, 110.0, 120.0]
            .into_iter()
            .enumerate()
            .map(|(i, p)| bar(i, p))
            .collect();
        let p = BacktestParams {
            strategy: "buy_and_hold".into(),
            fee_bps: 0.0,
            ..Default::default()
        };
        let r = run_backtest(&bars, &p).unwrap();
        assert!((r["metrics"]["total_return_pct"].as_f64().unwrap() - 20.0).abs() < 1e-6);
        assert_eq!(r["metrics"]["trades"], 1);
        assert!((r["metrics"]["win_rate_pct"].as_f64().unwrap() - 100.0).abs() < 1e-9);
        assert!((r["metrics"]["max_drawdown_pct"].as_f64().unwrap()).abs() < 1e-9);
        let with_fee = run_backtest(&bars, &BacktestParams { fee_bps: 10.0, ..p }).unwrap();
        assert!(with_fee["metrics"]["total_return_pct"].as_f64().unwrap() < 20.0);
    }

    #[test]
    fn sma_cross_enters_late_and_exits_after_fade() {
        let mut prices = vec![100.0; 30];
        prices.extend((1..=40).map(|i| 100.0 + i as f64));
        prices.extend((1..=30).map(|i| 140.0 - i as f64));
        let bars: Vec<Bar> = prices
            .iter()
            .enumerate()
            .map(|(i, p)| Bar {
                date: format!("2026-{:02}-{:02}", 1 + i / 28, 1 + i % 28),
                open: *p,
                high: p + 1.0,
                low: p - 1.0,
                close: *p,
                volume: 1_000.0,
            })
            .collect();
        let p = BacktestParams {
            strategy: "sma_cross".into(),
            fast: 5,
            slow: 15,
            fee_bps: 5.0,
            ..Default::default()
        };
        let r = run_backtest(&bars, &p).unwrap();
        let trades = r["metrics"]["trades"].as_u64().unwrap();
        assert!(trades >= 1, "trades={trades}");
        assert_eq!(r["trades"][0]["exit_reason"], "signal");
        // No lookahead: first entry cannot happen before the slow SMA exists.
        let start = r["period"]["start_date"].as_str().unwrap();
        assert_ne!(r["trades"][0]["entry_date"].as_str(), Some(start));
    }

    #[test]
    fn validation_rejects_bad_settings() {
        let bars: Vec<Bar> = (0..20).map(|i| bar(i, 100.0)).collect();
        let p = BacktestParams {
            strategy: "sma_cross".into(),
            fast: 10,
            slow: 5,
            ..Default::default()
        };
        assert!(run_backtest(&bars, &p).is_err());
        let p2 = BacktestParams {
            strategy: "nope".into(),
            ..Default::default()
        };
        assert!(run_backtest(&bars, &p2).is_err());
    }

    #[test]
    fn momentum_strategy_trades_in_uptrend() {
        let prices: Vec<f64> = (0..90).map(|i| 100.0 + i as f64 * 0.5).collect();
        let bars: Vec<Bar> = prices
            .into_iter()
            .enumerate()
            .map(|(i, p)| bar(i, p))
            .collect();
        let p = BacktestParams {
            strategy: "momentum".into(),
            momentum_lookback: 20,
            fee_bps: 0.0,
            ..Default::default()
        };
        let r = run_backtest(&bars, &p).unwrap();
        assert!(r["metrics"]["total_return_pct"].as_f64().unwrap() > 20.0);
        assert_eq!(r["metrics"]["trades"], 1);
    }
}
