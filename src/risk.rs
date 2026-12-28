//! Portfolio risk analytics and risk-based position sizing.

use crate::indicators::{max_drawdown, mean, std_dev};
use crate::util::{clamp, round_to};
use serde_json::{json, Value};

fn covariance(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len().min(b.len());
    if n < 2 {
        return 0.0;
    }
    let ma = mean(&a[..n]);
    let mb = mean(&b[..n]);
    let s: f64 = (0..n).map(|i| (a[i] - ma) * (b[i] - mb)).sum();
    s / (n - 1) as f64
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let rank = clamp(p, 0.0, 1.0) * (sorted.len() - 1) as f64;
    let lo = rank.floor() as usize;
    let hi = rank.ceil() as usize;
    if lo == hi {
        sorted[lo]
    } else {
        let t = rank - lo as f64;
        sorted[lo] * (1.0 - t) + sorted[hi] * t
    }
}

fn normal_pdf(x: f64) -> f64 {
    0.398_942_280_401_432_7 * (-0.5 * x * x).exp()
}

pub struct RiskInput<'a> {
    pub symbols: &'a [String],
    /// Relative weights (e.g. market values). Normalized internally after
    /// reserving `cash_weight` of the portfolio.
    pub weights: &'a [f64],
    /// Daily simple returns per asset, aligned to the same calendar.
    pub asset_returns: &'a [Vec<f64>],
    pub benchmark_returns: Option<&'a [f64]>,
    pub benchmark_symbol: &'a str,
    pub cash_weight: f64,
    pub risk_free_rate: f64,
}

/// Analyze aligned daily returns. `weights` are treated as relative allocations
/// among the risky assets; `cash_weight` is the share of the total portfolio in
/// cash (0..1) and earns zero return.
pub fn analyze_returns(input: &RiskInput) -> Result<Value, String> {
    let n_assets = input.symbols.len();
    if n_assets == 0 {
        return Err("at least one asset is required".into());
    }
    if n_assets > 20 {
        return Err("at most 20 assets are supported".into());
    }
    if input.weights.len() != n_assets || input.asset_returns.len() != n_assets {
        return Err("symbols, weights and return series must have the same length".into());
    }
    let m = input.asset_returns[0].len();
    if m < 20 {
        return Err(format!(
            "need at least 20 overlapping daily returns (got {m}); choose a longer lookback or a different mix of symbols"
        ));
    }
    if input.asset_returns.iter().any(|r| r.len() != m) {
        return Err("return series have different lengths (misaligned calendars)".into());
    }
    if let Some(b) = input.benchmark_returns {
        if b.len() != m {
            return Err("benchmark return series length mismatch".into());
        }
    }
    if input.weights.iter().any(|w| !w.is_finite() || *w < 0.0) {
        return Err("weights must be non-negative finite numbers".into());
    }
    let raw_sum: f64 = input.weights.iter().sum();
    if raw_sum <= 0.0 {
        return Err("weights must sum to a positive number".into());
    }
    let cash_weight = clamp(input.cash_weight, 0.0, 1.0);
    let invested_share = 1.0 - cash_weight;
    let w: Vec<f64> = input
        .weights
        .iter()
        .map(|x| x / raw_sum * invested_share)
        .collect();

    // Portfolio daily returns.
    let mut port: Vec<f64> = vec![0.0; m];
    for (i, wi) in w.iter().enumerate() {
        for (t, r) in input.asset_returns[i].iter().enumerate() {
            port[t] += wi * r;
        }
    }
    let mean_p = mean(&port);
    let sd_p = std_dev(&port);
    let var_p = sd_p * sd_p;
    let ann_return = mean_p * 252.0 * 100.0;
    let ann_vol = sd_p * 252f64.sqrt() * 100.0;
    let rf = input.risk_free_rate;
    let sharpe = if sd_p > 0.0 {
        (mean_p * 252.0 - rf) / (sd_p * 252f64.sqrt())
    } else {
        0.0
    };
    let rf_daily = rf / 252.0;
    let downside_sq: f64 = port
        .iter()
        .map(|r| {
            let d = (r - rf_daily).min(0.0);
            d * d
        })
        .sum::<f64>()
        / m as f64;
    let downside_ann = downside_sq.sqrt() * 252f64.sqrt();
    let sortino = if downside_ann > 0.0 {
        (mean_p * 252.0 - rf) / downside_ann
    } else {
        0.0
    };
    // Equity curve and drawdown.
    let mut equity = Vec::with_capacity(m + 1);
    equity.push(1.0);
    for r in &port {
        equity.push(equity.last().copied().unwrap_or(1.0) * (1.0 + r));
    }
    let max_dd = max_drawdown(&equity) * 100.0;
    let mut sorted = port.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let p5 = percentile(&sorted, 0.05);
    let p1 = percentile(&sorted, 0.01);
    let tail: Vec<f64> = port.iter().copied().filter(|r| *r <= p5).collect();
    let cvar95 = if tail.is_empty() { -p5 } else { -mean(&tail) };
    let param_var95 = -((mean_p - 1.644_853_626_951_472_2 * sd_p) * 100.0);
    let param_cvar95 = -(mean_p - sd_p * normal_pdf(1.644_853_626_951_472_2) / 0.05) * 100.0;

    // Benchmark beta and correlation.
    let (beta, corr_bench) = if let Some(b) = input.benchmark_returns {
        let var_b = std_dev(b).powi(2);
        let cov = covariance(&port, b);
        let beta = if var_b > 0.0 { cov / var_b } else { 0.0 };
        let denom = sd_p * std_dev(b);
        let corr = if denom > 0.0 { cov / denom } else { 0.0 };
        (json!(round_to(beta, 3)), json!(round_to(corr, 3)))
    } else {
        (Value::Null, Value::Null)
    };

    // Per-asset statistics and variance contributions.
    let mut assets = Vec::new();
    let mut corr_matrix: Vec<Vec<f64>> = vec![vec![0.0; n_assets]; n_assets];
    for i in 0..n_assets {
        let r_i = &input.asset_returns[i];
        let mean_i = mean(r_i);
        let sd_i = std_dev(r_i);
        let cov_ip = covariance(r_i, &port);
        let risk_contrib = if var_p > 0.0 {
            w[i] * cov_ip / var_p * 100.0
        } else {
            0.0
        };
        for j in 0..n_assets {
            let sd_j = std_dev(&input.asset_returns[j]);
            let denom = sd_i * sd_j;
            corr_matrix[i][j] = if denom > 0.0 {
                round_to(covariance(r_i, &input.asset_returns[j]) / denom, 3)
            } else {
                0.0
            };
        }
        assets.push(json!({
            "symbol": input.symbols[i],
            "weight_pct": round_to(w[i] * 100.0, 2),
            "annualized_return_pct": round_to(mean_i * 252.0 * 100.0, 2),
            "annualized_volatility_pct": round_to(sd_i * 252f64.sqrt() * 100.0, 2),
            "risk_contribution_pct": round_to(risk_contrib, 2),
            "correlation_to_portfolio": round_to(
                if sd_p > 0.0 && sd_i > 0.0 { cov_ip / (sd_i * sd_p) } else { 0.0 }, 3
            ),
        }));
    }

    let mut hhi = cash_weight * cash_weight;
    for wi in &w {
        hhi += wi * wi;
    }
    let effective_assets = if hhi > 0.0 { 1.0 / hhi } else { 0.0 };

    let mut out = json!({
        "symbols": input.symbols,
        "observations": m,
        "risk_free_rate": rf,
        "cash_weight_pct": round_to(cash_weight * 100.0, 2),
        "weights_normalized_pct": w.iter().map(|x| round_to(x * 100.0, 2)).collect::<Vec<_>>(),
        "metrics": {
            "annualized_return_pct": round_to(ann_return, 2),
            "annualized_volatility_pct": round_to(ann_vol, 2),
            "sharpe_ratio": round_to(sharpe, 2),
            "sortino_ratio": round_to(sortino, 2),
            "max_drawdown_pct": round_to(max_dd, 2),
            "daily_var_95_pct": round_to(-p5 * 100.0, 3),
            "daily_cvar_95_pct": round_to(-cvar95 * 100.0, 3),
            "daily_var_99_pct": round_to(-p1 * 100.0, 3),
            "parametric_daily_var_95_pct": round_to(param_var95, 3),
            "parametric_daily_cvar_95_pct": round_to(param_cvar95, 3),
            "beta_vs_benchmark": beta,
            "correlation_vs_benchmark": corr_bench,
            "concentration_hhi": round_to(hhi, 4),
            "effective_assets": round_to(effective_assets, 2),
        },
        "benchmark": input.benchmark_symbol,
        "assets": assets,
        "correlation_matrix": {
            "order": input.symbols,
            "values": corr_matrix,
        },
        "methodology": "Aligned daily simple returns; annualization = 252 trading days; sample standard deviation; historical VaR/CVaR report positive numbers as losses (negative means the tail is still a gain); covariance-based risk contributions sum to ~100% of portfolio variance. Past volatility is not a forecast.",
    });
    if let Some(warn) = risk_warning(m) {
        out["warnings"] = json!([warn]);
    }
    Ok(out)
}

fn risk_warning(m: usize) -> Option<String> {
    if m < 60 {
        Some("Short return sample (<60 days); risk estimates are noisy.".to_string())
    } else {
        None
    }
}

pub struct PositionSizeInput {
    pub account_size: f64,
    pub entry_price: f64,
    pub stop_price: Option<f64>,
    pub atr: Option<f64>,
    pub atr_multiplier: f64,
    pub risk_pct: f64,
    pub take_profit: Option<f64>,
    pub win_rate: Option<f64>,
    pub payoff_ratio: Option<f64>,
    pub direction: String,
}

pub fn position_size(input: &PositionSizeInput) -> Result<Value, String> {
    if !(input.account_size > 0.0 && input.account_size.is_finite()) {
        return Err("account_size must be positive".into());
    }
    if !(input.entry_price > 0.0 && input.entry_price.is_finite()) {
        return Err("entry_price must be positive".into());
    }
    if !(input.risk_pct > 0.0 && input.risk_pct <= 100.0) {
        return Err("risk_pct must be in (0, 100]".into());
    }
    let is_long = match input.direction.as_str() {
        "long" => true,
        "short" => false,
        _ => return Err("direction must be 'long' or 'short'".into()),
    };
    let stop = match (input.stop_price, input.atr, input.atr_multiplier) {
        (Some(s), _, _) => s,
        (None, Some(a), mult) => {
            if !(a.is_finite() && a > 0.0 && mult.is_finite() && mult > 0.0) {
                return Err("atr and atr_multiplier must be positive".into());
            }
            if is_long {
                input.entry_price - a * mult
            } else {
                input.entry_price + a * mult
            }
        }
        _ => {
            return Err("provide stop_price, or provide atr (with optional atr_multiplier)".into())
        }
    };
    if !(stop > 0.0 && stop.is_finite()) {
        return Err("computed stop price must be positive; widen/adjust the ATR stop".into());
    }
    if is_long && stop >= input.entry_price {
        return Err("for a long, stop_price must be below entry_price".into());
    }
    if !is_long && stop <= input.entry_price {
        return Err("for a short, stop_price must be above entry_price".into());
    }
    let risk_per_share = (input.entry_price - stop).abs();
    let risk_amount = input.account_size * input.risk_pct / 100.0;
    let shares = risk_amount / risk_per_share;
    let notional = shares * input.entry_price;
    let position_pct = notional / input.account_size * 100.0;

    let mut out = serde_json::Map::new();
    out.insert("direction".into(), json!(input.direction));
    out.insert(
        "account_size".into(),
        json!(round_to(input.account_size, 2)),
    );
    out.insert("entry_price".into(), json!(round_to(input.entry_price, 4)));
    out.insert("stop_price".into(), json!(round_to(stop, 4)));
    out.insert(
        "stop_distance_pct".into(),
        json!(round_to(risk_per_share / input.entry_price * 100.0, 2)),
    );
    out.insert("risk_per_share".into(), json!(round_to(risk_per_share, 4)));
    out.insert("risk_budget_pct".into(), json!(input.risk_pct));
    out.insert("risk_amount".into(), json!(round_to(risk_amount, 2)));
    out.insert("shares".into(), json!(round_to(shares, 4)));
    out.insert("position_notional".into(), json!(round_to(notional, 2)));
    out.insert(
        "position_pct_of_account".into(),
        json!(round_to(position_pct, 2)),
    );
    out.insert(
        "leverage_required".into(),
        json!(round_to((position_pct / 100.0).max(0.0), 2)),
    );
    let mut warnings: Vec<String> = Vec::new();
    if position_pct > 100.0 {
        warnings.push(format!(
            "Position notional is {:.1}% of the account; this sizing rule would require leverage or a wider stop.",
            position_pct
        ));
    }
    if let Some(tp) = input.take_profit {
        if is_long && tp <= input.entry_price {
            return Err("for a long, take_profit must be above entry_price".into());
        }
        if !is_long && tp >= input.entry_price {
            return Err("for a short, take_profit must be below entry_price".into());
        }
        let reward_per_share = (tp - input.entry_price).abs();
        out.insert("take_profit".into(), json!(round_to(tp, 4)));
        out.insert(
            "reward_per_share".into(),
            json!(round_to(reward_per_share, 4)),
        );
        out.insert(
            "risk_reward_ratio".into(),
            json!(round_to(reward_per_share / risk_per_share, 2)),
        );
        out.insert(
            "potential_profit_at_target".into(),
            json!(round_to(shares * reward_per_share, 2)),
        );
    }
    if let (Some(wr), Some(pr)) = (input.win_rate, input.payoff_ratio) {
        if !(0.0..=1.0).contains(&wr) {
            return Err("win_rate must be a fraction between 0 and 1 (e.g. 0.55)".into());
        }
        if !(pr > 0.0 && pr.is_finite()) {
            return Err("payoff_ratio must be positive (avg win / avg loss)".into());
        }
        let kelly = wr - (1.0 - wr) / pr;
        out.insert("kelly_full_fraction".into(), json!(round_to(kelly, 4)));
        out.insert(
            "kelly_half_fraction".into(),
            json!(round_to(kelly / 2.0, 4)),
        );
        if kelly <= 0.0 {
            warnings.push(
                "Kelly fraction is <= 0: the stated win rate/payoff has no positive edge.".into(),
            );
        }
    }
    out.insert(
        "note".into(),
        json!("Risk-based sizing math only, not a recommendation. Verify stop levels, liquidity, gaps and correlation before trading."),
    );
    if !warnings.is_empty() {
        out.insert("warnings".into(), json!(warnings));
    }
    Ok(Value::Object(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentile_interpolates() {
        let s = [1.0, 2.0, 3.0, 4.0, 5.0];
        assert!((percentile(&s, 0.0) - 1.0).abs() < 1e-12);
        assert!((percentile(&s, 1.0) - 5.0).abs() < 1e-12);
        assert!((percentile(&s, 0.5) - 3.0).abs() < 1e-12);
        assert!((percentile(&s, 0.25) - 2.0).abs() < 1e-12);
    }

    #[test]
    fn identical_assets_are_perfectly_correlated_and_weights_normalize() {
        let rets: Vec<f64> = (0..40)
            .map(|i| if i % 2 == 0 { 0.01 } else { -0.005 } + (i as f64 - 20.0) * 0.00005)
            .collect();
        let symbols = vec!["A".to_string(), "B".to_string()];
        let weights = vec![2.0, 2.0];
        let asset_returns = vec![rets.clone(), rets.clone()];
        let bench = rets.clone();
        let out = analyze_returns(&RiskInput {
            symbols: &symbols,
            weights: &weights,
            asset_returns: &asset_returns,
            benchmark_returns: Some(&bench),
            benchmark_symbol: "SPY",
            cash_weight: 0.2,
            risk_free_rate: 0.02,
        })
        .unwrap();
        assert_eq!(out["weights_normalized_pct"][0], 40.0);
        assert_eq!(out["correlation_matrix"]["values"][0][1], 1.0);
        assert_eq!(out["metrics"]["beta_vs_benchmark"], 0.8);
        let a0 = out["assets"][0]["risk_contribution_pct"].as_f64().unwrap();
        let a1 = out["assets"][1]["risk_contribution_pct"].as_f64().unwrap();
        assert!((a0 + a1 - 100.0).abs() < 0.1, "{a0} {a1}");
        assert!(
            out["metrics"]["annualized_volatility_pct"]
                .as_f64()
                .unwrap()
                > 0.0
        );
    }

    #[test]
    fn rejects_mismatched_or_short_inputs() {
        let symbols = vec!["A".to_string()];
        let weights = vec![1.0];
        let short = vec![vec![0.01; 5]];
        let r = analyze_returns(&RiskInput {
            symbols: &symbols,
            weights: &weights,
            asset_returns: &short,
            benchmark_returns: None,
            benchmark_symbol: "SPY",
            cash_weight: 0.0,
            risk_free_rate: 0.0,
        });
        assert!(r.is_err());
    }

    #[test]
    fn position_size_math() {
        let input = PositionSizeInput {
            account_size: 100_000.0,
            entry_price: 100.0,
            stop_price: Some(95.0),
            atr: None,
            atr_multiplier: 2.0,
            risk_pct: 1.0,
            take_profit: Some(115.0),
            win_rate: Some(0.55),
            payoff_ratio: Some(2.0),
            direction: "long".into(),
        };
        let v = position_size(&input).unwrap();
        assert_eq!(v["risk_amount"], 1000.0);
        assert_eq!(v["shares"], 200.0);
        assert_eq!(v["position_notional"], 20000.0);
        assert_eq!(v["position_pct_of_account"], 20.0);
        assert_eq!(v["risk_reward_ratio"], 3.0);
        assert!((v["kelly_full_fraction"].as_f64().unwrap() - 0.325).abs() < 1e-9);
        assert_eq!(v["kelly_half_fraction"], 0.1625);
    }

    #[test]
    fn atr_stop_and_short_validation() {
        let v = position_size(&PositionSizeInput {
            account_size: 50_000.0,
            entry_price: 100.0,
            stop_price: None,
            atr: Some(2.5),
            atr_multiplier: 2.0,
            risk_pct: 0.5,
            take_profit: None,
            win_rate: None,
            payoff_ratio: None,
            direction: "short".into(),
        })
        .unwrap();
        assert_eq!(v["stop_price"], 105.0);
        // Risk $250 / $5 per share = 50 shares.
        assert_eq!(v["shares"], 50.0);
        assert!(position_size(&PositionSizeInput {
            account_size: 50_000.0,
            entry_price: 100.0,
            stop_price: Some(105.0),
            atr: None,
            atr_multiplier: 2.0,
            risk_pct: 0.5,
            take_profit: None,
            win_rate: None,
            payoff_ratio: None,
            direction: "long".into(),
        })
        .is_err());
    }
}
