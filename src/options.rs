//! Black-Scholes-Merton European option pricing, Greeks and implied volatility.
//! US single-name options are American-style; these theoretical values are a
//! reference, not a quote (early exercise and dividends can add value).

use crate::util::{clamp, clean, round_to};
use serde_json::{json, Value};

pub struct BsInput {
    pub spot: f64,
    pub strike: f64,
    pub t: f64,
    pub r: f64,
    pub q: f64,
    pub vol: f64,
    pub is_call: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct BsOutput {
    pub price: f64,
    pub delta: f64,
    pub gamma: f64,
    pub vega: f64,
    pub theta: f64,
    pub rho: f64,
    pub intrinsic: f64,
}

/// Standard normal CDF (Abramowitz & Stegun 7.1.26; |error| < 1e-7).
pub fn norm_cdf(x: f64) -> f64 {
    let t = 1.0 / (1.0 + 0.231_641_9 * x.abs());
    let density = 0.398_942_280_401_432_7 * (-0.5 * x * x).exp();
    let poly = t
        * (0.319_381_530
            + t * (-0.356_563_782
                + t * (1.781_477_937 + t * (-1.821_255_978 + t * 1.330_274_429))));
    let prob = 1.0 - density * poly;
    if x >= 0.0 {
        prob
    } else {
        1.0 - prob
    }
}

pub fn norm_pdf(x: f64) -> f64 {
    0.398_942_280_401_432_7 * (-0.5 * x * x).exp()
}

fn intrinsic(spot: f64, strike: f64, is_call: bool) -> f64 {
    if is_call {
        (spot - strike).max(0.0)
    } else {
        (strike - spot).max(0.0)
    }
}

pub fn bs_european(p: &BsInput) -> BsOutput {
    let intr = intrinsic(p.spot, p.strike, p.is_call);
    if p.t <= 0.0 || p.vol <= 0.0 || p.spot <= 0.0 || p.strike <= 0.0 {
        let delta = if p.t <= 0.0 {
            if p.is_call {
                if p.spot > p.strike {
                    1.0
                } else {
                    0.0
                }
            } else if p.spot < p.strike {
                -1.0
            } else {
                0.0
            }
        } else if p.is_call {
            if p.spot > p.strike {
                1.0
            } else {
                0.0
            }
        } else if p.spot < p.strike {
            -1.0
        } else {
            0.0
        };
        return BsOutput {
            price: intr,
            delta,
            gamma: 0.0,
            vega: 0.0,
            theta: 0.0,
            rho: 0.0,
            intrinsic: intr,
        };
    }
    let sqrt_t = p.t.sqrt();
    let sig_sqrt_t = p.vol * sqrt_t;
    let df_r = (-p.r * p.t).exp();
    let df_q = (-p.q * p.t).exp();
    let d1 = ((p.spot / p.strike).ln() + (p.r - p.q + 0.5 * p.vol * p.vol) * p.t) / sig_sqrt_t;
    let d2 = d1 - sig_sqrt_t;
    let nd1 = norm_cdf(d1);
    let nd2 = norm_cdf(d2);
    let pdf_d1 = norm_pdf(d1);
    let (price, delta, theta, rho) = if p.is_call {
        let price = p.spot * df_q * nd1 - p.strike * df_r * nd2;
        let delta = df_q * nd1;
        let theta = -(p.spot * df_q * pdf_d1 * p.vol) / (2.0 * sqrt_t)
            - p.r * p.strike * df_r * nd2
            + p.q * p.spot * df_q * nd1;
        let rho = p.strike * p.t * df_r * nd2;
        (price, delta, theta, rho)
    } else {
        let price = p.strike * df_r * norm_cdf(-d2) - p.spot * df_q * norm_cdf(-d1);
        let delta = df_q * (nd1 - 1.0);
        let theta = -(p.spot * df_q * pdf_d1 * p.vol) / (2.0 * sqrt_t)
            + p.r * p.strike * df_r * norm_cdf(-d2)
            - p.q * p.spot * df_q * norm_cdf(-d1);
        let rho = -p.strike * p.t * df_r * norm_cdf(-d2);
        (price, delta, theta, rho)
    };
    let gamma = df_q * pdf_d1 / (p.spot * sig_sqrt_t);
    let vega = p.spot * df_q * pdf_d1 * sqrt_t;
    BsOutput {
        price: price.max(intr),
        delta,
        gamma,
        vega,
        theta,
        rho,
        intrinsic: intr,
    }
}

/// Solve for lognormal implied volatility with bisection on [0.01%, 500%].
pub fn implied_volatility(
    market_price: f64,
    spot: f64,
    strike: f64,
    t: f64,
    r: f64,
    q: f64,
    is_call: bool,
) -> Result<f64, String> {
    if t <= 0.0 {
        return Err("cannot solve implied volatility at expiry (T = 0)".into());
    }
    if !(market_price.is_finite() && market_price > 0.0) {
        return Err("market_price must be positive".into());
    }
    let df_r = (-r * t).exp();
    let df_q = (-q * t).exp();
    let lower = if is_call {
        (spot * df_q - strike * df_r).max(0.0)
    } else {
        (strike * df_r - spot * df_q).max(0.0)
    };
    let upper = if is_call { spot * df_q } else { strike * df_r };
    if market_price < lower - 1e-8 || market_price > upper + 1e-8 {
        return Err(format!(
            "market_price {market_price:.4} is outside no-arbitrage bounds [{lower:.4}, {upper:.4}]"
        ));
    }
    let price_at = |vol: f64| {
        bs_european(&BsInput {
            spot,
            strike,
            t,
            r,
            q,
            vol,
            is_call,
        })
        .price
    };
    let mut lo = 0.0001f64;
    let mut hi = 5.0f64;
    if market_price <= price_at(lo) {
        return Ok(lo);
    }
    if market_price > price_at(hi) {
        return Err("market_price implies volatility above the 500% search ceiling".into());
    }
    for _ in 0..120 {
        let mid = 0.5 * (lo + hi);
        if price_at(mid) < market_price {
            lo = mid;
        } else {
            hi = mid;
        }
        if hi - lo < 1e-9 {
            break;
        }
    }
    Ok(0.5 * (lo + hi))
}

pub struct OptionQuery {
    pub spot: f64,
    pub strike: f64,
    pub t_years: f64,
    pub r: f64,
    pub q: f64,
    pub vol: f64,
    pub is_call: bool,
    pub market_price: Option<f64>,
    pub contracts: f64,
}

pub fn evaluate_option(query: &OptionQuery) -> Result<Value, String> {
    let out = bs_european(&BsInput {
        spot: query.spot,
        strike: query.strike,
        t: query.t_years,
        r: query.r,
        q: query.q,
        vol: query.vol,
        is_call: query.is_call,
    });
    let moneyness = query.spot / query.strike;
    let breakeven = if query.is_call {
        query.strike + out.price
    } else {
        query.strike - out.price
    };
    let implied = match query.market_price {
        Some(m) => match implied_volatility(
            m,
            query.spot,
            query.strike,
            query.t_years,
            query.r,
            query.q,
            query.is_call,
        ) {
            Ok(iv) => {
                json!({"implied_volatility": round_to(iv, 4), "implied_volatility_pct": round_to(iv * 100.0, 2)})
            }
            Err(e) => json!({"error": e}),
        },
        None => json!(null),
    };
    let mut o = serde_json::Map::new();
    o.insert(
        "option_type".into(),
        json!(if query.is_call { "call" } else { "put" }),
    );
    o.insert("price_per_share".into(), json!(round_to(out.price, 4)));
    o.insert(
        "price_per_contract".into(),
        json!(round_to(out.price * 100.0 * query.contracts, 2)),
    );
    o.insert("intrinsic_value".into(), json!(round_to(out.intrinsic, 4)));
    o.insert(
        "time_value".into(),
        json!(round_to((out.price - out.intrinsic).max(0.0), 4)),
    );
    o.insert(
        "moneyness_spot_over_strike".into(),
        json!(round_to(moneyness, 4)),
    );
    o.insert("breakeven_at_expiry".into(), json!(round_to(breakeven, 4)));
    o.insert("delta".into(), json!(round_to(out.delta, 4)));
    o.insert("gamma".into(), json!(round_to(out.gamma, 5)));
    o.insert(
        "theta_per_day".into(),
        json!(round_to(out.theta / 365.0, 4)),
    );
    o.insert(
        "vega_per_1pct_vol".into(),
        json!(round_to(out.vega / 100.0, 4)),
    );
    o.insert(
        "rho_per_1pct_rate".into(),
        json!(round_to(out.rho / 100.0, 4)),
    );
    o.insert("implied_volatility_from_market_price".into(), implied);
    Ok(Value::Object(o))
}

/// Convenience helper for tool output header values.
pub fn input_echo(spot: f64, strike: f64, t_years: f64, r: f64, q: f64, vol: f64) -> Value {
    json!({
        "spot": clean(spot),
        "strike": clean(strike),
        "time_to_expiry_years": round_to(t_years, 6),
        "days_to_expiry": round_to(t_years * 365.0, 2),
        "risk_free_rate": round_to(r, 4),
        "dividend_yield": round_to(q, 4),
        "assumed_volatility": round_to(vol, 4),
        "contract_multiplier": 100,
        "model": "Black-Scholes-Merton (European, continuous dividend yield)",
        "note": "Theoretical values for European options. US equity options are American-style; early exercise can be worth more. Not a quote or advice.",
    })
}

/// Clamp helper kept public for callers validating vol inputs.
pub fn valid_vol(v: f64) -> bool {
    (0.0001..=5.0).contains(&v)
}

#[allow(dead_code)]
pub fn clamp_vol(v: f64) -> f64 {
    clamp(v, 0.0001, 5.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normal_cdf_known_values() {
        assert!((norm_cdf(0.0) - 0.5).abs() < 1e-9);
        assert!((norm_cdf(1.96) - 0.975).abs() < 1e-4);
        assert!((norm_cdf(-1.0) - 0.158655).abs() < 1e-4);
    }

    #[test]
    fn textbook_atm_price_and_put_call_parity() {
        let call = bs_european(&BsInput {
            spot: 100.0,
            strike: 100.0,
            t: 1.0,
            r: 0.05,
            q: 0.0,
            vol: 0.2,
            is_call: true,
        });
        let put = bs_european(&BsInput {
            spot: 100.0,
            strike: 100.0,
            t: 1.0,
            r: 0.05,
            q: 0.0,
            vol: 0.2,
            is_call: false,
        });
        assert!((call.price - 10.4506).abs() < 0.002, "{}", call.price);
        assert!((put.price - 5.5735).abs() < 0.002, "{}", put.price);
        assert!((call.delta - 0.6368).abs() < 0.002, "{}", call.delta);
        assert!((call.gamma - 0.01876).abs() < 0.0005, "{}", call.gamma);
        assert!((call.vega - 37.524).abs() < 0.05, "{}", call.vega);
        assert!((call.theta - (-6.414)).abs() < 0.05, "{}", call.theta);
        // Put-call parity: C - P = S - K e^{-rT}
        let rhs = 100.0 - 100.0 * (-0.05f64).exp();
        assert!((call.price - put.price - rhs).abs() < 1e-6);
    }

    #[test]
    fn dividend_yield_lowers_call_and_raises_put() {
        let base = BsInput {
            spot: 100.0,
            strike: 100.0,
            t: 1.0,
            r: 0.04,
            q: 0.0,
            vol: 0.25,
            is_call: true,
        };
        let c0 = bs_european(&base).price;
        let with_div = bs_european(&BsInput { q: 0.03, ..base });
        assert!(with_div.price < c0);
    }

    #[test]
    fn implied_vol_roundtrip() {
        let target = 0.35;
        let price = bs_european(&BsInput {
            spot: 120.0,
            strike: 115.0,
            t: 0.5,
            r: 0.04,
            q: 0.01,
            vol: target,
            is_call: true,
        })
        .price;
        let iv = implied_volatility(price, 120.0, 115.0, 0.5, 0.04, 0.01, true).unwrap();
        assert!((iv - target).abs() < 1e-5, "{iv}");
        let put_price = bs_european(&BsInput {
            spot: 120.0,
            strike: 115.0,
            t: 0.5,
            r: 0.04,
            q: 0.01,
            vol: target,
            is_call: false,
        })
        .price;
        let put_iv = implied_volatility(put_price, 120.0, 115.0, 0.5, 0.04, 0.01, false).unwrap();
        assert!((put_iv - target).abs() < 1e-5, "{put_iv}");
        assert!(implied_volatility(1.0, 120.0, 115.0, 0.5, 0.04, 0.01, true).is_err());
    }

    #[test]
    fn expired_option_is_intrinsic() {
        let q = OptionQuery {
            spot: 105.0,
            strike: 100.0,
            t_years: 0.0,
            r: 0.04,
            q: 0.0,
            vol: 0.3,
            is_call: true,
            market_price: None,
            contracts: 1.0,
        };
        let v = evaluate_option(&q).unwrap();
        assert_eq!(v["price_per_share"], 5.0);
        assert_eq!(v["price_per_contract"], 500.0);
        assert_eq!(v["time_value"], 0.0);
    }
}
