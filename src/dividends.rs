//! Dividend Bank tracker: top 20 curated US-listed dividend accounts, live
//! trailing distributions from public Yahoo Finance chart data, payout-month
//! calendars, restrictive notes (payout/selling/tax) and a DRIP snowball
//! projection. Research/education only; not investment advice and never places
//! orders.

use crate::config::Config;
use crate::http::HttpClient;
use crate::playbook::parallel_map;
use crate::util::{
    civil_from_days, format_eastern, format_iso, now_unix, round_to, write_private_atomic,
};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Clone, Copy)]
pub struct DividendAccount {
    pub rank: u32,
    pub ticker: &'static str,
    pub name: &'static str,
    pub kind: &'static str,
    pub category: &'static str,
    pub cadence: &'static str,
    pub summary: &'static str,
    pub risk_note: &'static str,
    pub tax_note: &'static str,
    pub roc_risk: &'static str,
    pub schedule_note: &'static str,
    pub restrictions: &'static [&'static str],
}

const R_BUY: &str =
    "Buy before the ex-dividend date to receive the payout; buying on the ex-date does not.";
const R_CUT: &str =
    "Distributions are not guaranteed and can be cut, suspended or vary month to month.";
const R_QUAL: &str = "Qualified dividend tax rates require holding more than 60 days within the 121-day window around ex-date.";
const R_ROC: &str = "Distributions may include return of capital (reduces cost basis; can be ordinary income/ROC, not all qualified).";

/// Top 20 starter dividend-bank candidates: broad dividend ETFs, options-income
/// ETFs, monthly REITs/BDCs and defensive dividend stocks commonly available
/// in US brokerage and IRA accounts. Curated for diversification and clarity,
/// not ranked by yield and not a recommendation.
pub const TOP20: &[DividendAccount] = &[
    DividendAccount {
        rank: 1,
        ticker: "SCHD",
        name: "Schwab US Dividend Equity ETF",
        kind: "Dividend ETF",
        category: "US quality dividend core",
        cadence: "quarterly",
        summary: "Large-cap US dividend payers screened for quality and yield; low-cost core holding.",
        risk_note: "Equity market risk; value/energy/health sector tilt; not a savings account.",
        tax_note: "Quarterly distributions generally qualified dividends; ETF may also distribute capital gains.",
        roc_risk: "Low",
        schedule_note: "Quarterly (typically Mar/Jun/Sep/Dec); check each ex-date.",
        restrictions: &[R_BUY, R_CUT, R_QUAL],
    },
    DividendAccount {
        rank: 2,
        ticker: "VYM",
        name: "Vanguard High Dividend Yield ETF",
        kind: "Dividend ETF",
        category: "Broad US high yield",
        cadence: "quarterly",
        summary: "Broad basket of US large-cap high-dividend stocks; low fee; overlaps SCHD.",
        risk_note: "Value tilt can lag in growth/tech rallies; dividends can be cut.",
        tax_note: "Mostly qualified dividends.",
        roc_risk: "Low",
        schedule_note: "Quarterly (typically Mar/Jun/Sep/Dec).",
        restrictions: &[R_BUY, R_CUT, R_QUAL],
    },
    DividendAccount {
        rank: 3,
        ticker: "VIG",
        name: "Vanguard Dividend Appreciation ETF",
        kind: "Dividend ETF",
        category: "Dividend growth",
        cadence: "quarterly",
        summary: "Companies with a record of raising dividends; lower yield, steadier growth.",
        risk_note: "Lower current yield; growth-stock overlap can dilute income.",
        tax_note: "Mostly qualified dividends.",
        roc_risk: "Low",
        schedule_note: "Quarterly (typically Mar/Jun/Sep/Dec).",
        restrictions: &[R_BUY, R_CUT, R_QUAL],
    },
    DividendAccount {
        rank: 4,
        ticker: "DGRO",
        name: "iShares Core Dividend Growth ETF",
        kind: "Dividend ETF",
        category: "Dividend growth",
        cadence: "quarterly",
        summary: "US dividend-growth companies with a modest yield; overlaps VIG and SCHD.",
        risk_note: "Lower current yield; market risk.",
        tax_note: "Mostly qualified dividends.",
        roc_risk: "Low",
        schedule_note: "Quarterly (typically Mar/Jun/Sep/Dec).",
        restrictions: &[R_BUY, R_CUT, R_QUAL],
    },
    DividendAccount {
        rank: 5,
        ticker: "NOBL",
        name: "ProShares S&P 500 Dividend Aristocrats ETF",
        kind: "Dividend ETF",
        category: "Dividend aristocrats",
        cadence: "quarterly",
        summary: "Equal-weighted S&P 500 companies with 25+ years of dividend growth.",
        risk_note: "Equal-weight tilt toward smaller names; lower yield; sector concentration.",
        tax_note: "Mostly qualified dividends.",
        roc_risk: "Low",
        schedule_note: "Quarterly (typically Mar/Jun/Sep/Dec).",
        restrictions: &[R_BUY, R_CUT, R_QUAL],
    },
    DividendAccount {
        rank: 6,
        ticker: "JEPI",
        name: "JPMorgan Equity Premium Income ETF",
        kind: "Options-income ETF",
        category: "Covered-call equity income",
        cadence: "monthly",
        summary: "Defensive US equity portfolio plus options overlay targeting monthly income.",
        risk_note: "Options overlay caps upside; distributions vary and can fall; equity risk remains.",
        tax_note: "Often ordinary income/return of capital; not all qualified dividends.",
        roc_risk: "Moderate–High",
        schedule_note: "Monthly (usually around month start; confirm each ex-date).",
        restrictions: &[R_BUY, R_CUT, R_ROC],
    },
    DividendAccount {
        rank: 7,
        ticker: "JEPQ",
        name: "JPMorgan Nasdaq Equity Premium Income ETF",
        kind: "Options-income ETF",
        category: "Covered-call Nasdaq income",
        cadence: "monthly",
        summary: "Nasdaq equity portfolio plus options overlay; higher yield and more volatility than JEPI.",
        risk_note: "Concentrated Nasdaq risk; capped upside; monthly amount varies and may include return of capital.",
        tax_note: "Often ordinary income/ROC; review 19a/1099-DIV; not a bond or money market.",
        roc_risk: "Moderate–High",
        schedule_note: "Monthly, usually first business day of the month, with extra year-end dates possible.",
        restrictions: &[
            R_BUY,
            R_CUT,
            R_ROC,
            "Monthly ex-dates are often near month start but can include extra year-end distributions.",
        ],
    },
    DividendAccount {
        rank: 8,
        ticker: "DIVO",
        name: "Amplify CWP Enhanced Dividend Income ETF",
        kind: "Options-income ETF",
        category: "Dividend + covered calls",
        cadence: "monthly",
        summary: "US large-cap dividend stocks plus selective covered calls for monthly income.",
        risk_note: "Options overlay caps upside; distributions vary; return of capital possible.",
        tax_note: "May include ordinary income/ROC; review tax documents.",
        roc_risk: "Moderate–High",
        schedule_note: "Monthly.",
        restrictions: &[R_BUY, R_CUT, R_ROC],
    },
    DividendAccount {
        rank: 9,
        ticker: "SPHD",
        name: "Invesco S&P 500 High Dividend Low Volatility ETF",
        kind: "Dividend ETF",
        category: "High yield low volatility",
        cadence: "monthly",
        summary: "50 high-yield, lower-volatility US stocks with monthly distributions.",
        risk_note: "Sector concentration (utilities/REITs/staples); value/rate risk.",
        tax_note: "Distributions may include ordinary income/qualified mix; check tax documents.",
        roc_risk: "Low–Moderate",
        schedule_note: "Monthly.",
        restrictions: &[R_BUY, R_CUT],
    },
    DividendAccount {
        rank: 10,
        ticker: "HDV",
        name: "iShares Core High Dividend ETF",
        kind: "Dividend ETF",
        category: "High yield core",
        cadence: "quarterly",
        summary: "Large-cap high-dividend US stocks; concentrated in energy, health and staples.",
        risk_note: "Concentrated sectors; value tilt; dividends can be cut.",
        tax_note: "Mostly qualified dividends.",
        roc_risk: "Low",
        schedule_note: "Quarterly.",
        restrictions: &[R_BUY, R_CUT, R_QUAL],
    },
    DividendAccount {
        rank: 11,
        ticker: "SDY",
        name: "SPDR S&P Dividend ETF",
        kind: "Dividend ETF",
        category: "Dividend growth value",
        cadence: "quarterly",
        summary: "S&P High Yield Dividend Aristocrats: companies with 20+ years of dividend growth.",
        risk_note: "Value/industrial tilt; lower tech weight; dividends can change.",
        tax_note: "Mostly qualified dividends.",
        roc_risk: "Low",
        schedule_note: "Quarterly.",
        restrictions: &[R_BUY, R_CUT, R_QUAL],
    },
    DividendAccount {
        rank: 12,
        ticker: "FDVV",
        name: "Fidelity High Dividend ETF",
        kind: "Dividend ETF",
        category: "US high yield",
        cadence: "quarterly",
        summary: "Large-cap US high-dividend stocks; low fee; overlaps VYM/SCHD.",
        risk_note: "Sector concentration; value risk.",
        tax_note: "Mostly qualified dividends.",
        roc_risk: "Low",
        schedule_note: "Quarterly.",
        restrictions: &[R_BUY, R_CUT, R_QUAL],
    },
    DividendAccount {
        rank: 13,
        ticker: "QYLD",
        name: "Global X Nasdaq 100 Covered Call ETF",
        kind: "Covered-call ETF",
        category: "High-yield options income (cautious)",
        cadence: "monthly",
        summary: "Nasdaq 100 stocks plus covered calls; very high monthly distribution with capped upside.",
        risk_note: "High yield is not free: limited upside, NAV erosion risk, and return of capital common.",
        tax_note: "Often return of capital/ordinary income; review 19a/1099-DIV.",
        roc_risk: "High",
        schedule_note: "Monthly.",
        restrictions: &[
            R_BUY,
            R_CUT,
            R_ROC,
            "High distribution rate can mask NAV decline; do not treat as safe principal.",
        ],
    },
    DividendAccount {
        rank: 14,
        ticker: "O",
        name: "Realty Income Corp",
        kind: "REIT",
        category: "Monthly net-lease REIT",
        cadence: "monthly",
        summary: "Real estate net-lease REIT known for monthly distributions.",
        risk_note: "Rate sensitivity; tenant/real-estate risk; distributions not guaranteed.",
        tax_note: "REIT distributions generally non-qualified; may include return of capital.",
        roc_risk: "Moderate–High (REIT)",
        schedule_note: "Monthly.",
        restrictions: &[
            R_BUY,
            R_CUT,
            "REIT distributions are generally not qualified dividends and may include return of capital.",
        ],
    },
    DividendAccount {
        rank: 15,
        ticker: "MAIN",
        name: "Main Street Capital",
        kind: "BDC",
        category: "Monthly BDC income",
        cadence: "monthly",
        summary: "Business development company paying monthly regular plus supplemental distributions.",
        risk_note: "Private-credit/small-business risk; supplemental dividends vary; distributions may include ROC.",
        tax_note: "Often ordinary income/ROC; review 1099-DIV.",
        roc_risk: "Moderate–High (BDC)",
        schedule_note: "Monthly regular; supplemental distributions vary.",
        restrictions: &[
            R_BUY,
            R_CUT,
            R_ROC,
            "BDC distributions can vary and may include return of capital.",
        ],
    },
    DividendAccount {
        rank: 16,
        ticker: "STAG",
        name: "STAG Industrial",
        kind: "REIT",
        category: "Monthly industrial REIT",
        cadence: "monthly",
        summary: "Industrial real estate REIT paying monthly distributions.",
        risk_note: "Industrial real estate/rate risk; monthly amount can vary.",
        tax_note: "REIT distributions generally non-qualified; may include return of capital.",
        roc_risk: "Moderate–High (REIT)",
        schedule_note: "Monthly.",
        restrictions: &[
            R_BUY,
            R_CUT,
            "REIT distributions are generally not qualified dividends and may include return of capital.",
        ],
    },
    DividendAccount {
        rank: 17,
        ticker: "ABBV",
        name: "AbbVie Inc",
        kind: "Dividend stock",
        category: "Pharma dividend",
        cadence: "quarterly",
        summary: "Large biopharma with a growing dividend; declared quarterly.",
        risk_note: "Drug pricing/patent cycle; single-company risk; dividend can change.",
        tax_note: "Qualified dividend treatment requires the 60-day holding window.",
        roc_risk: "Low",
        schedule_note: "Quarterly.",
        restrictions: &[R_BUY, R_CUT, R_QUAL],
    },
    DividendAccount {
        rank: 18,
        ticker: "JNJ",
        name: "Johnson & Johnson",
        kind: "Dividend stock",
        category: "Defensive healthcare",
        cadence: "quarterly",
        summary: "Healthcare conglomerate with a long dividend history.",
        risk_note: "Litigation and pharma patent risk; single-company risk.",
        tax_note: "Qualified dividend treatment requires the 60-day holding window.",
        roc_risk: "Low",
        schedule_note: "Quarterly.",
        restrictions: &[R_BUY, R_CUT, R_QUAL],
    },
    DividendAccount {
        rank: 19,
        ticker: "KO",
        name: "The Coca-Cola Company",
        kind: "Dividend stock",
        category: "Defensive consumer staple",
        cadence: "quarterly",
        summary: "Global beverage franchise and long-standing dividend grower.",
        risk_note: "FX/consumer trends; single-company risk.",
        tax_note: "Qualified dividend treatment requires the 60-day holding window.",
        roc_risk: "Low",
        schedule_note: "Quarterly.",
        restrictions: &[R_BUY, R_CUT, R_QUAL],
    },
    DividendAccount {
        rank: 20,
        ticker: "PG",
        name: "Procter & Gamble",
        kind: "Dividend stock",
        category: "Defensive consumer staple",
        cadence: "quarterly",
        summary: "Consumer staples dividend grower with quarterly distributions.",
        risk_note: "FX/input costs; single-company risk.",
        tax_note: "Qualified dividend treatment requires the 60-day holding window.",
        roc_risk: "Low",
        schedule_note: "Quarterly.",
        restrictions: &[R_BUY, R_CUT, R_QUAL],
    },
];

pub fn account_by_ticker(ticker: &str) -> Option<&'static DividendAccount> {
    TOP20.iter().find(|a| a.ticker == ticker)
}

/// Global payout / selling / tax / broker rules shown on the page.
pub fn global_restrictions() -> Value {
    json!([
        {"topic":"Ex-dividend date","rule":"Own before the ex-dividend date to get the payout. Buying on or after the ex-date means no distribution for that period."},
        {"topic":"Price adjustment","rule":"On the ex-date the share/ETF price usually drops by roughly the distribution. Dividends are part of total return, not free extra money."},
        {"topic":"Payable date lag","rule":"Ex-date, record date and payable date are different. Cash can arrive days or weeks after the ex-date (monthly ETFs are usually quick; stocks can take weeks)."},
        {"topic":"Selling after ex-date","rule":"Once you own through the ex-date, selling on or after the ex-date does not cancel a declared distribution. Selling before the ex-date cancels it."},
        {"topic":"Settlement (T+1)","rule":"US stock/ETF trades settle T+1. Selling proceeds are not available to withdraw immediately; frequent buys/sells with unsettled cash can trigger good-faith violations in cash accounts."},
        {"topic":"Holding period & taxes","rule":"Qualified dividend rates require holding more than 60 days inside the 121-day window around ex-date. Short flips are taxed at ordinary rates in taxable accounts; IRA distributions are tax-deferred/tax-free while inside (Roth rules apply)."},
        {"topic":"Wash-sale rule","rule":"Selling at a loss and rebuying the same security within 30 days can disallow the loss for taxes in taxable accounts."},
        {"topic":"Return of capital (ROC)","rule":"Part of a distribution that is effectively your own money coming back, not fund earnings. Instead of being taxed as dividend income now, ROC reduces your cost basis (so a future sale shows a larger gain). It is tax-deferred, not free — persistent ROC can mean the fund is paying out more than it earns and eroding NAV. Review 19a/1099-DIV."},
        {"topic":"No lockups for these","rule":"All 20 are US-listed ETFs/stocks/REITs/BDCs: no redemption lockup, sell during market hours. Dividends are not guaranteed and can be cut or suspended."},
        {"topic":"DRIP & fractional shares","rule":"Automatic dividend reinvestment depends on your broker/IRS account type. Some brokers only reinvest whole shares or only mutual funds; check your credit-union IRA brokerage."},
        {"topic":"IRA notes","rule":"IRA contribution limits and early-withdrawal penalties apply. Keep emergency cash outside the market in an insured credit-union account; investments are not FDIC/NCUA insured."},
        {"topic":"Not advice","rule":"Tracker for education/research only. It estimates from trailing distributions at a constant yield; it is not a promise of income, a recommendation, or tax advice."}
    ])
}

fn f(v: &Value, key: &str) -> f64 {
    v.get(key).and_then(|x| x.as_f64()).unwrap_or(0.0)
}

fn ts_month(ts: i64) -> u32 {
    let (_, m, _) = civil_from_days(ts.div_euclid(86_400));
    m
}

fn ts_date(ts: i64) -> String {
    let (y, m, d) = civil_from_days(ts.div_euclid(86_400));
    format!("{y:04}-{m:02}-{d:02}")
}

const MONTH_LABELS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

#[derive(Clone)]
struct LiveAccount {
    meta: &'static DividendAccount,
    price: f64,
    ttm_dps: f64,
    yield_rate: f64,
    payout_months: Vec<u32>,
    schedule_months: Vec<u32>,
    month_amounts: [f64; 12],
    last_ex_date: String,
    last_amount: f64,
    observed_payments: usize,
    estimate_basis: &'static str,
    price_change_1y_pct: f64,
    price_change_3y_pct: f64,
    price_change_5y_pct: f64,
    total_return_1y_pct: f64,
    estimated_roc_pct: f64,
    lifecycle_score: f64,
    lifecycle_stage: &'static str,
    lifecycle_tone: &'static str,
    error: Option<String>,
}

impl LiveAccount {
    fn json(&self) -> Value {
        let cadence = if self.payout_months.len() >= 11 {
            "monthly"
        } else if self.payout_months.len() >= 4 {
            "quarterly"
        } else {
            self.meta.cadence
        };
        let next_month = next_expected_month(&self.schedule_months, now_unix());
        json!({
            "rank": self.meta.rank,
            "ticker": self.meta.ticker,
            "name": self.meta.name,
            "kind": self.meta.kind,
            "category": self.meta.category,
            "cadence": cadence,
            "expected_cadence": self.meta.cadence,
            "summary": self.meta.summary,
            "schedule_note": self.meta.schedule_note,
            "risk_note": self.meta.risk_note,
            "tax_note": self.meta.tax_note,
            "roc_risk": self.meta.roc_risk,
            "restrictions": self.meta.restrictions,
            "price_reference": round_to(self.price, 2),
            "ttm_dividend": round_to(self.ttm_dps, 4),
            "trailing_yield_pct": round_to(self.yield_rate * 100.0, 2),
            "income_per_1000": round_to(self.yield_rate * 1000.0, 2),
            "payout_months": self.schedule_months,
            "payout_month_labels": self.schedule_months.iter().map(|m| MONTH_LABELS[(*m - 1) as usize]).collect::<Vec<_>>(),
            "observed_payout_months": self.payout_months,
            "observed_payments_12m": self.observed_payments,
            "estimate_basis": self.estimate_basis,
            "last_ex_date": self.last_ex_date,
            "last_amount": round_to(self.last_amount, 4),
            "next_expected_month": next_month.0,
            "next_expected_month_label": next_month.1,
            "price_change_1y_pct": round_to(self.price_change_1y_pct, 2),
            "price_change_3y_pct": round_to(self.price_change_3y_pct, 2),
            "price_change_5y_pct": round_to(self.price_change_5y_pct, 2),
            "total_return_1y_pct": round_to(self.total_return_1y_pct, 2),
            "estimated_roc_pct": round_to(self.estimated_roc_pct, 2),
            "lifecycle_score": round_to(self.lifecycle_score, 0),
            "lifecycle_stage": self.lifecycle_stage,
            "lifecycle_tone": self.lifecycle_tone,
            "error": self.error,
        })
    }
}

fn next_expected_month(months: &[u32], now: f64) -> (u32, &'static str) {
    if months.is_empty() {
        return (0, "—");
    }
    let (_, cur_m, _) = civil_from_days((now as i64).div_euclid(86_400));
    let mut best: Option<(u32, u32)> = None;
    for m in months {
        let delta = (*m + 12 - cur_m) % 12;
        let delta = if delta == 0 { 12 } else { delta };
        if best.map_or(true, |(bd, _)| delta < bd) {
            best = Some((delta, *m));
        }
    }
    match best {
        Some((_, m)) => (m, MONTH_LABELS[(m - 1) as usize]),
        None => (0, "—"),
    }
}

fn fetch_live(
    cfg: &Config,
    http: &HttpClient,
    meta: &'static DividendAccount,
    now: f64,
) -> LiveAccount {
    let mut out = LiveAccount {
        meta,
        price: 0.0,
        ttm_dps: 0.0,
        yield_rate: 0.0,
        payout_months: Vec::new(),
        schedule_months: (1..=12).collect(),
        month_amounts: [0.0; 12],
        last_ex_date: String::new(),
        last_amount: 0.0,
        observed_payments: 0,
        estimate_basis: "trailing 12-month distributions",
        price_change_1y_pct: 0.0,
        price_change_3y_pct: 0.0,
        price_change_5y_pct: 0.0,
        total_return_1y_pct: 0.0,
        estimated_roc_pct: 0.0,
        lifecycle_score: 0.0,
        lifecycle_stage: "No data",
        lifecycle_tone: "off",
        error: None,
    };
    let url = format!(
        "{}/v8/finance/chart/{}?range=5y&interval=1mo&events=div",
        cfg.yahoo_base, meta.ticker
    );
    let data = match http.get_json(&url, Duration::from_secs(30)) {
        Ok(d) => d,
        Err(e) => {
            out.error = Some(e);
            return out;
        }
    };
    let res = &data["chart"]["result"][0];
    let price = res["meta"]
        .get("regularMarketPrice")
        .and_then(|x| x.as_f64())
        .unwrap_or(0.0);
    if price <= 0.0 {
        out.error = Some("no current price in dividend data".into());
        return out;
    }
    let mut closes: Vec<(i64, f64)> = Vec::new();
    if let (Some(ts_arr), Some(close_arr)) = (
        res["timestamp"].as_array(),
        res["indicators"]["quote"][0]["close"].as_array(),
    ) {
        for (t, c) in ts_arr.iter().zip(close_arr.iter()) {
            if let (Some(ts), Some(close)) = (t.as_i64(), c.as_f64()) {
                if close > 0.0 && ts > 0 {
                    closes.push((ts, close));
                }
            }
        }
    }
    closes.sort_by_key(|x| x.0);
    let mut events: Vec<(i64, f64)> = Vec::new();
    if let Some(map) = res["events"]["dividends"].as_object() {
        for d in map.values() {
            let ts = d
                .get("date")
                .and_then(|x| x.as_i64())
                .or_else(|| d.get("date").and_then(|x| x.as_f64()).map(|x| x as i64))
                .unwrap_or(0);
            let amount = f(d, "amount");
            if ts > 0 && amount > 0.0 && amount.is_finite() {
                events.push((ts, amount));
            }
        }
    }
    events.sort_by_key(|x| x.0);
    let now_ts = now as i64;
    let cutoff = now_ts - 365 * 86_400;
    let ttm_events: Vec<(i64, f64)> = events
        .iter()
        .copied()
        .filter(|(ts, _)| *ts > cutoff && *ts <= now_ts + 86_400)
        .collect();
    let use_events: Vec<(i64, f64)> = if ttm_events.is_empty() {
        events
            .iter()
            .copied()
            .filter(|(ts, _)| *ts > now_ts - 400 * 86_400 && *ts <= now_ts + 86_400)
            .collect()
    } else {
        ttm_events
    };
    let mut ttm = 0.0;
    for (ts, amount) in &use_events {
        ttm += *amount;
        let m = ts_month(*ts);
        if (1..=12).contains(&m) {
            out.month_amounts[(m - 1) as usize] += *amount;
        }
    }
    out.observed_payments = use_events.len();
    let mut months: Vec<u32> = use_events
        .iter()
        .map(|(ts, _)| ts_month(*ts))
        .filter(|m| (1..=12).contains(m))
        .collect();
    months.sort_unstable();
    months.dedup();
    out.payout_months = months;
    // Normalized forward payout schedule used for the calendar and displayed
    // month chips: monthly payers -> all 12 months (avoid double-counting
    // year-end/catch-up ex-dates or holiday shifts); quarterly -> the latest
    // observed quarter-end months.
    out.schedule_months = if meta.cadence == "monthly" || out.payout_months.len() >= 10 {
        (1..=12).collect()
    } else {
        let mut ms: Vec<u32> = events
            .iter()
            .rev()
            .take(4)
            .map(|(ts, _)| ts_month(*ts))
            .filter(|m| (1..=12).contains(m))
            .collect();
        ms.sort_unstable();
        ms.dedup();
        if ms.is_empty() {
            out.payout_months.clone()
        } else {
            ms
        }
    };
    if let Some((ts, amount)) = events.last() {
        out.last_ex_date = ts_date(*ts);
        out.last_amount = *amount;
    }
    // Some public dividend feeds occasionally skip months (calendar/source
    // gaps). If the last 12 months show fewer payments than the natural
    // cadence, annualize the most recent regular payments instead of showing
    // a misleadingly tiny trailing sum.
    let expected_months = if use_events.len() >= 10 {
        12usize
    } else if use_events.len() >= 4 {
        4usize
    } else if meta.cadence == "monthly" {
        12usize
    } else {
        4usize
    };
    if use_events.len() < expected_months && !events.is_empty() {
        let recent: Vec<(i64, f64)> = events.iter().rev().take(expected_months).copied().collect();
        if !recent.is_empty() {
            let avg = recent.iter().map(|x| x.1).sum::<f64>() / recent.len() as f64;
            let annualized = avg * expected_months as f64;
            if annualized > ttm {
                ttm = annualized;
                out.estimate_basis = "annualized recent regular payments";
            }
        }
    }
    out.price = price;
    out.ttm_dps = ttm;
    out.yield_rate = if price > 0.0 { ttm / price } else { 0.0 };
    // ROC / lifecycle health proxy from price history + trailing yield:
    // if the trailing distribution rate is larger than the roughly-computed
    // 1-year total return, the gap is likely partly return of capital / NAV
    // erosion. This is an estimate, not tax-reported ROC.
    let price_ago = |target: i64| -> Option<f64> {
        closes
            .iter()
            .min_by_key(|(ts, _)| (*ts - target).abs())
            .map(|(_, c)| *c)
            .filter(|_| (target - now_ts).abs() > 0)
    };
    let p1 = price_ago(now_ts - 365 * 86_400);
    let p3 = price_ago(now_ts - 3 * 365 * 86_400);
    let p5 = price_ago(now_ts - 5 * 365 * 86_400);
    let chg = |p: Option<f64>| -> f64 {
        p.filter(|x| *x > 0.0)
            .map(|x| (price / x - 1.0) * 100.0)
            .unwrap_or(0.0)
    };
    out.price_change_1y_pct = chg(p1);
    out.price_change_3y_pct = chg(p3);
    out.price_change_5y_pct = chg(p5);
    let tr1 = match p1.filter(|x| *x > 0.0) {
        Some(x) => (price - x + ttm) / x * 100.0,
        None => out.yield_rate * 100.0,
    };
    out.total_return_1y_pct = tr1;
    let yield_pct = out.yield_rate * 100.0;
    let est_roc = if yield_pct > 0.0 {
        ((yield_pct - tr1) / yield_pct * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    };
    out.estimated_roc_pct = est_roc;
    let mut score = 100.0_f64;
    score -= est_roc * 1.2;
    if out.price_change_3y_pct < 0.0 {
        score += out.price_change_3y_pct.min(0.0) * 0.7;
    }
    if out.price_change_1y_pct < 0.0 {
        score += out.price_change_1y_pct.min(0.0) * 0.8;
    }
    let score = score.clamp(0.0, 100.0);
    out.lifecycle_score = score;
    let (stage, tone) = if closes.len() < 6 {
        ("No data", "off")
    } else if score >= 70.0 {
        ("Healthy", "good")
    } else if score >= 40.0 {
        ("Watch", "warn")
    } else {
        ("Caution", "bad")
    };
    out.lifecycle_stage = stage;
    out.lifecycle_tone = tone;
    out
}

fn fetch_all(cfg: &Config, http: &HttpClient, now: f64) -> Vec<LiveAccount> {
    parallel_map(TOP20, 4, |meta| match account_by_ticker(meta.ticker) {
        Some(m) => fetch_live(cfg, http, m, now),
        None => fetch_live(cfg, http, &TOP20[0], now),
    })
}

pub fn dividend_state_path(cfg: &Config) -> PathBuf {
    cfg.home.join("dividend_bank.json")
}

#[derive(Clone)]
struct BankState {
    /// Manual holdings entered as dollar amounts.
    holdings: BTreeMap<String, f64>,
    /// Manual holdings entered as share counts (exact starting shares).
    shares: BTreeMap<String, f64>,
    monthly_contribution: f64,
    drip: bool,
    updated_at: Option<String>,
}

impl Default for BankState {
    fn default() -> Self {
        Self {
            holdings: BTreeMap::new(),
            shares: BTreeMap::new(),
            monthly_contribution: 0.0,
            drip: true,
            updated_at: None,
        }
    }
}

impl BankState {
    fn to_json(&self) -> Value {
        json!({
            "holdings": self.holdings,
            "shares": self.shares,
            "monthly_contribution": round_to(self.monthly_contribution, 2),
            "drip": self.drip,
            "updated_at": self.updated_at,
        })
    }
}

fn read_state(cfg: &Config) -> BankState {
    let Ok(text) = fs::read_to_string(dividend_state_path(cfg)) else {
        return BankState::default();
    };
    let Ok(v) = serde_json::from_str::<Value>(&text) else {
        return BankState::default();
    };
    let mut st = BankState::default();
    if let Some(obj) = v["holdings"].as_object() {
        for (k, val) in obj {
            let sym = k.trim().to_ascii_uppercase();
            let amount = val.as_f64().unwrap_or(0.0);
            if account_by_ticker(&sym).is_some() && amount.is_finite() && amount > 0.0 {
                st.holdings.insert(sym, round_to(amount, 2));
            }
        }
    }
    if let Some(obj) = v["shares"].as_object() {
        for (k, val) in obj {
            let sym = k.trim().to_ascii_uppercase();
            let sh = val.as_f64().unwrap_or(0.0);
            if account_by_ticker(&sym).is_some() && sh.is_finite() && sh > 0.0 {
                st.shares.insert(sym.clone(), round_to(sh, 6));
                st.holdings.remove(&sym);
            }
        }
    }
    st.monthly_contribution = v["monthly_contribution"]
        .as_f64()
        .filter(|x| x.is_finite() && *x >= 0.0)
        .unwrap_or(0.0);
    st.drip = v["drip"].as_bool().unwrap_or(true);
    st.updated_at = v["updated_at"].as_str().map(|x| x.to_string());
    st
}

fn write_state(cfg: &Config, st: &mut BankState) -> Result<(), String> {
    st.updated_at = Some(format_iso(now_unix()));
    let body = serde_json::to_string_pretty(&st.to_json())
        .map_err(|e| format!("could not serialize dividend bank: {e}"))?;
    write_private_atomic(&dividend_state_path(cfg), body.as_bytes())
}

fn holdings_map(state: &BankState) -> HashMap<String, f64> {
    state
        .holdings
        .iter()
        .map(|(k, v)| (k.clone(), *v))
        .collect()
}

/// Read-only Robinhood MCP positions matching the top 20, valued at current
/// market value for the tracker. Never errors the tracker if signed out or if
/// Robinhood is unavailable; falls back to manual amounts.
fn synced_robinhood_holdings(cfg: &Config, http: &HttpClient) -> Value {
    let ov = crate::sites::robinhood_overview(cfg, http);
    let connected = ov["connected"].as_bool().unwrap_or(false);
    let signed_in = ov["connection"]["signed_in"].as_bool().unwrap_or(false);
    let mut acc: BTreeMap<String, (f64, f64, f64, f64, Vec<String>)> = BTreeMap::new();
    for p in ov["positions"].as_array().into_iter().flatten() {
        let sym = p["symbol"]
            .as_str()
            .unwrap_or("")
            .trim()
            .to_ascii_uppercase();
        if account_by_ticker(&sym).is_none() {
            continue;
        }
        let qty = p["quantity"].as_f64().unwrap_or(0.0);
        if !qty.is_finite() || qty <= 0.0 {
            continue;
        }
        let avg = p["average_buy_price"].as_f64().unwrap_or(0.0);
        let last = p["last_price"].as_f64().unwrap_or(avg);
        let mv = p["market_value"]
            .as_f64()
            .unwrap_or(qty * if last > 0.0 { last } else { avg });
        let label = p["account_label"].as_str().unwrap_or("").to_string();
        let e = acc
            .entry(sym)
            .or_insert_with(|| (0.0, 0.0, 0.0, 0.0, Vec::new()));
        e.0 += qty;
        e.1 += avg * qty;
        e.2 += mv;
        if last > 0.0 {
            e.3 = last;
        }
        if !label.is_empty() && !e.4.contains(&label) {
            e.4.push(label);
        }
    }
    let mut holdings = serde_json::Map::new();
    let mut total = 0.0;
    for (sym, (qty, cost, mv, last, labels)) in acc {
        if qty <= 0.0 {
            continue;
        }
        total += mv;
        holdings.insert(
            sym.clone(),
            json!({
                "ticker": sym,
                "shares": round_to(qty, 6),
                "average_buy_price": round_to(if qty > 0.0 { cost / qty } else { 0.0 }, 4),
                "last_price": round_to(last, 4),
                "market_value": round_to(mv, 2),
                "cost_basis": round_to(cost, 2),
                "account_label": labels.join(", "),
                "account_labels": labels,
            }),
        );
    }
    json!({
        "connected": connected,
        "signed_in": signed_in,
        "holdings": holdings,
        "total_market_value": round_to(total, 2),
        "warnings": ov["warnings"],
        "accounts_error": ov.get("accounts_error"),
    })
}

/// Per-account DRIP snowball: monthly compounding shares at constant price
/// and trailing yield, with optional cash accumulation when DRIP is off.
fn single_ticker_projection(a: &LiveAccount, shares_now: f64, drip: bool) -> Value {
    let price = a.price.max(0.0);
    let ttm = a.ttm_dps;
    let mut shares = shares_now.max(0.0);
    let mut cash = 0.0f64;
    let mut cum = 0.0f64;
    let mut months = Vec::new();
    let mut shares_after_12 = shares;
    let mut annual_after_12 = shares * ttm;
    for m in 1..=24usize {
        let div = shares * ttm / 12.0;
        cum += div;
        if drip {
            if price > 0.0 {
                shares += div / price;
            }
        } else {
            cash += div;
        }
        if m == 6 || m == 12 || m == 24 {
            if m == 12 {
                shares_after_12 = shares;
                annual_after_12 = shares * ttm;
            }
            months.push(json!({
                "months": m,
                "shares": round_to(shares, 6),
                "securities_value": round_to(shares * price, 2),
                "cash_collected": round_to(cash, 2),
                "total_value": round_to(shares * price + cash, 2),
                "annual_income": round_to(shares * ttm, 2),
                "monthly_income": round_to(shares * ttm / 12.0, 2),
                "dividends_collected": round_to(cum, 2),
            }));
        }
    }
    json!({
        "drip": drip,
        "shares_now": round_to(shares_now.max(0.0), 6),
        "price_reference": round_to(price, 2),
        "ttm_dividend": round_to(ttm, 4),
        "trailing_yield_pct": round_to(if price > 0.0 { ttm / price * 100.0 } else { 0.0 }, 2),
        "monthly_dividend_now": round_to(shares_now * ttm / 12.0, 2),
        "annual_dividend_now": round_to(shares_now * ttm, 2),
        "monthly_share_growth_avg_12m": round_to((shares_after_12 - shares_now.max(0.0)) / 12.0, 4),
        "shares_after_12m": round_to(shares_after_12, 6),
        "shares_change_12m": round_to(shares_after_12 - shares_now.max(0.0), 6),
        "annual_income_after_12m": round_to(annual_after_12, 2),
        "months": months,
    })
}

fn bank_calc(
    live: &[LiveAccount],
    holdings: &HashMap<String, f64>,
    monthly_contribution: f64,
    drip: bool,
    robinhood_holdings: &serde_json::Map<String, Value>,
    manual_shares: &BTreeMap<String, f64>,
) -> Value {
    let by_ticker: HashMap<&str, &LiveAccount> = live.iter().map(|a| (a.meta.ticker, a)).collect();
    let mut holdings_summary: Vec<Value> = Vec::new();
    let mut total_invested = 0.0;
    let mut annual_income = 0.0;
    let mut calendar = [0.0f64; 12];
    let mut balances: BTreeMap<String, f64> = BTreeMap::new();
    for (ticker, amount) in holdings {
        if *amount <= 0.0 {
            continue;
        }
        let Some(a) = by_ticker.get(ticker.as_str()) else {
            continue;
        };
        let yr = if a.price > 0.0 {
            a.ttm_dps / a.price
        } else {
            0.0
        };
        let inc = *amount * yr;
        total_invested += *amount;
        annual_income += inc;
        let schedule = if a.schedule_months.is_empty() {
            &a.payout_months
        } else {
            &a.schedule_months
        };
        if !schedule.is_empty() {
            let share = inc / schedule.len() as f64;
            for m in schedule {
                if (1..=12).contains(m) {
                    calendar[(*m - 1) as usize] += share;
                }
            }
        } else {
            for x in calendar.iter_mut() {
                *x += inc / 12.0;
            }
        }
        balances.insert(ticker.clone(), *amount);
        let rb = robinhood_holdings.get(ticker);
        let mut row = json!({
            "ticker": a.meta.ticker,
            "name": a.meta.name,
            "kind": a.meta.kind,
            "amount_invested": round_to(*amount, 2),
            "price_reference": round_to(a.price, 2),
            "shares_equivalent": if a.price > 0.0 { round_to(*amount / a.price, 4) } else { 0.0 },
            "ttm_dividend": round_to(a.ttm_dps, 4),
            "trailing_yield_pct": round_to(yr * 100.0, 2),
            "annual_income": round_to(inc, 2),
            "monthly_average_income": round_to(inc / 12.0, 2),
            "payout_months": a.schedule_months,
            "payout_month_labels": a.schedule_months.iter().map(|m| MONTH_LABELS[(*m - 1) as usize]).collect::<Vec<_>>(),
            "next_expected_month": next_expected_month(&a.schedule_months, now_unix()).0,
            "source": if rb.is_some() { "robinhood" } else { "manual" },
        });
        let shares_now = if let Some(r) = rb {
            row["shares"] = r["shares"].clone();
            row["average_buy_price"] = r["average_buy_price"].clone();
            row["market_value"] = r["market_value"].clone();
            row["account_label"] = r["account_label"].clone();
            r["shares"].as_f64().unwrap_or(if a.price > 0.0 {
                *amount / a.price
            } else {
                0.0
            })
        } else if let Some(sh) = manual_shares.get(ticker) {
            row["manual_shares"] = json!(round_to(*sh, 6));
            *sh
        } else if a.price > 0.0 {
            *amount / a.price
        } else {
            0.0
        };
        row["shares_now"] = json!(round_to(shares_now, 6));
        row["drip_projection"] = single_ticker_projection(a, shares_now, drip);
        holdings_summary.push(row);
    }
    let calendar_json: Vec<Value> = (0..12)
        .map(|m| {
            json!({
                "month": m + 1,
                "label": MONTH_LABELS[m],
                "amount": round_to(calendar[m], 2),
            })
        })
        .collect();
    let projection = project_snowball(live, &balances, monthly_contribution, drip);
    let top_month = calendar
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
        .map(|(i, _)| MONTH_LABELS[i])
        .unwrap_or("—");
    json!({
        "holdings": holdings_summary,
        "total_invested": round_to(total_invested, 2),
        "projected_annual_income": round_to(annual_income, 2),
        "avg_monthly_income": round_to(annual_income / 12.0, 2),
        "monthly_calendar": calendar_json,
        "projection": projection,
        "monthly_contribution": round_to(monthly_contribution, 2),
        "drip": drip,
        "biggest_income_month": top_month,
        "notes": [
            "Income estimates use each account's trailing 12-month distributions and its latest reference price (constant, not a forecast).",
            "Projections assume distributions are reinvested at the same yield (DRIP) and prices stay flat; actual amounts vary and can be cut.",
            "Monthly calendar spreads trailing distributions across the months those accounts actually paid in the last 12 months.",
            "Tracker is local-only and never places orders; keep emergency cash in an insured credit-union account."
        ]
    })
}

fn project_snowball(
    live: &[LiveAccount],
    start_balances: &BTreeMap<String, f64>,
    monthly_contribution: f64,
    drip: bool,
) -> Vec<Value> {
    let by_ticker: HashMap<&str, &LiveAccount> = live.iter().map(|a| (a.meta.ticker, a)).collect();
    let mut balances: BTreeMap<String, f64> = start_balances
        .iter()
        .filter(|(t, v)| **v > 0.0 && by_ticker.contains_key(t.as_str()))
        .map(|(t, v)| (t.clone(), *v))
        .collect();
    let start_total: f64 = balances.values().sum();
    let start_annual: f64 = balances
        .iter()
        .filter_map(|(t, b)| {
            by_ticker.get(t.as_str()).map(|a| {
                let yr = if a.price > 0.0 {
                    a.ttm_dps / a.price
                } else {
                    0.0
                };
                *b * yr
            })
        })
        .sum();
    let mut cash_income = 0.0;
    let mut cumulative_dividends = 0.0;
    let mut out = Vec::new();
    let marks = [6usize, 12, 24];
    if balances.is_empty() {
        return marks
            .iter()
            .map(|m| {
                json!({
                    "months": m,
                    "contributed": round_to(monthly_contribution * *m as f64, 2),
                    "value": 0.0,
                    "annual_income": 0.0,
                    "dividends_collected": 0.0,
                    "drip": drip
                })
            })
            .collect();
    }
    for month in 1..=36usize {
        let total_now: f64 = balances.values().sum();
        if monthly_contribution > 0.0 && total_now > 0.0 {
            for b in balances.values_mut() {
                *b += monthly_contribution * (*b / total_now);
            }
        }
        let mut this_month = 0.0;
        for (t, b) in balances.iter_mut() {
            if let Some(a) = by_ticker.get(t.as_str()) {
                let yr = if a.price > 0.0 {
                    a.ttm_dps / a.price
                } else {
                    0.0
                };
                let div = *b * yr / 12.0;
                this_month += div;
                if drip {
                    *b += div;
                }
            }
        }
        cumulative_dividends += this_month;
        if !drip {
            cash_income += this_month;
        }
        if marks.contains(&month) {
            let total_bal: f64 = balances.values().sum();
            let annual: f64 = balances
                .iter()
                .filter_map(|(t, b)| {
                    by_ticker.get(t.as_str()).map(|a| {
                        let yr = if a.price > 0.0 {
                            a.ttm_dps / a.price
                        } else {
                            0.0
                        };
                        *b * yr
                    })
                })
                .sum();
            let value = total_bal + if drip { 0.0 } else { cash_income };
            let contributed = start_total + monthly_contribution * month as f64;
            out.push(json!({
                "months": month,
                "contributed": round_to(contributed, 2),
                "value": round_to(value, 2),
                "dividends_collected": round_to(cumulative_dividends, 2),
                "annual_income": round_to(annual, 2),
                "income_growth_from_start_pct": if start_annual > 0.0 { round_to((annual / start_annual - 1.0) * 100.0, 1) } else { 0.0 },
                "drip": drip
            }));
        }
    }
    out
}

fn accounts_json(live: &[LiveAccount]) -> Vec<Value> {
    live.iter().map(|a| a.json()).collect()
}

/// Full tracker data: top 20 live dividend metrics, saved bank state, income
/// calendar, snowball projections and payout/selling/tax rules. Read-only
/// except local state read.
/// ROC-risk tendency for a curated ticker (None if not in the top-20 list).
pub fn roc_risk_for(ticker: &str) -> Option<&'static str> {
    TOP20
        .iter()
        .find(|a| a.ticker.eq_ignore_ascii_case(ticker.trim()))
        .map(|a| a.roc_risk)
}

pub fn bank_json(cfg: &Config, http: &HttpClient, now: f64) -> Value {
    let live = fetch_all(cfg, http, now);
    let st = read_state(cfg);
    let robinhood = synced_robinhood_holdings(cfg, http);
    let mut effective = holdings_map(&st);
    for (ticker, shares) in &st.shares {
        if let Some(a) = live.iter().find(|a| a.meta.ticker == ticker.as_str()) {
            if a.price > 0.0 {
                effective.insert(ticker.clone(), shares * a.price);
            }
        }
    }
    let empty_map = serde_json::Map::new();
    let rb_map = robinhood["holdings"].as_object().unwrap_or(&empty_map);
    for (ticker, v) in rb_map {
        let mv = v["market_value"].as_f64().unwrap_or(0.0);
        if mv > 0.0 {
            effective.insert(ticker.clone(), mv);
        }
    }
    let bank = bank_calc(
        &live,
        &effective,
        st.monthly_contribution,
        st.drip,
        rb_map,
        &st.shares,
    );
    let errors: Vec<Value> = live
        .iter()
        .filter(|a| a.error.is_some())
        .map(|a| json!({"ticker": a.meta.ticker, "error": a.error}))
        .collect();
    json!({
        "ok": true,
        "kind": "investor-mcp/dividend-bank",
        "as_of": format_iso(now),
        "as_of_et": format_eastern(now),
        "accounts": accounts_json(&live),
        "state": st.to_json(),
        "robinhood": robinhood,
        "bank": bank,
        "restrictions": global_restrictions(),
        "errors": errors,
        "disclaimer": "Research/education only — not investment advice or tax advice. Dividend estimates use trailing distributions at a constant yield; distributions are not guaranteed and can be cut. Dividend Bank never places orders. Keep emergency cash in an insured credit-union account; investments can lose value.",
    })
}

fn parse_bank_body(body: &str) -> Result<Value, String> {
    if body.trim().is_empty() {
        return Ok(json!({}));
    }
    serde_json::from_str::<Value>(body).map_err(|_| "request body must be JSON".to_string())
}

/// Update one holding amount (dollars invested) and return fresh tracker data.
pub fn set_holding(cfg: &Config, http: &HttpClient, body: &str, now: f64) -> Result<Value, String> {
    let v = parse_bank_body(body)?;
    let ticker = v["ticker"]
        .as_str()
        .unwrap_or("")
        .trim()
        .to_ascii_uppercase();
    if account_by_ticker(&ticker).is_none() {
        return Err(format!(
            "unknown dividend account `{ticker}`; choose one of the top 20 listed tickers"
        ));
    }
    let parse_num = |key: &str| -> Result<Option<f64>, String> {
        match v.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(x) => x
                .as_f64()
                .or_else(|| {
                    x.as_str()
                        .and_then(|s| s.replace(['$', ','], "").parse::<f64>().ok())
                })
                .map(Some)
                .ok_or_else(|| format!("`{key}` must be a number")),
        }
    };
    let amount = parse_num("amount")?;
    let shares = parse_num("shares")?;
    if amount.is_some() && shares.is_some() {
        return Err("provide either `shares` or `amount`, not both".into());
    }
    if amount.is_none() && shares.is_none() {
        return Err("provide `shares` or `amount` (0 removes the holding)".into());
    }
    if let Some(a) = amount {
        if !a.is_finite() || !(0.0..=1e9).contains(&a) {
            return Err("`amount` must be between 0 and 1,000,000,000".into());
        }
    }
    if let Some(sh) = shares {
        if !sh.is_finite() || !(0.0..=1e12).contains(&sh) {
            return Err("`shares` must be between 0 and 1,000,000,000,000".into());
        }
    }
    let rb = synced_robinhood_holdings(cfg, http);
    if rb["holdings"].get(&ticker).is_some() {
        return Err(format!(
            "{ticker} is synced automatically from your Robinhood MCP position and cannot be edited manually while you hold it there"
        ));
    }
    let mut st = read_state(cfg);
    if let Some(sh) = shares {
        if sh == 0.0 {
            st.shares.remove(&ticker);
        } else {
            st.shares.insert(ticker.clone(), round_to(sh, 6));
        }
        st.holdings.remove(&ticker);
    } else if let Some(amount) = amount {
        if amount == 0.0 {
            st.holdings.remove(&ticker);
        } else {
            st.holdings.insert(ticker.clone(), round_to(amount, 2));
        }
        st.shares.remove(&ticker);
    }
    write_state(cfg, &mut st)?;
    Ok(bank_json(cfg, http, now))
}

/// Update monthly contribution and/or DRIP setting; return fresh tracker data.
pub fn set_settings(
    cfg: &Config,
    http: &HttpClient,
    body: &str,
    now: f64,
) -> Result<Value, String> {
    let v = parse_bank_body(body)?;
    let mut st = read_state(cfg);
    if let Some(x) = v.get("monthly_contribution") {
        let amount = x
            .as_f64()
            .or_else(|| {
                x.as_str()
                    .and_then(|s| s.replace(['$', ','], "").parse::<f64>().ok())
            })
            .ok_or_else(|| "`monthly_contribution` must be a number".to_string())?;
        if !amount.is_finite() || !(0.0..=1e8).contains(&amount) {
            return Err("`monthly_contribution` must be between 0 and 100,000,000".into());
        }
        st.monthly_contribution = round_to(amount, 2);
    }
    if let Some(d) = v.get("drip") {
        st.drip = d
            .as_bool()
            .ok_or_else(|| "`drip` must be true or false".to_string())?;
    }
    write_state(cfg, &mut st)?;
    Ok(bank_json(cfg, http, now))
}

/// Simulate a starter bank: split `amount` equally across selected top-20
/// tickers, optionally add monthly contributions and DRIP. Does not change the
/// saved bank state.
pub fn simulate_bank(
    cfg: &Config,
    http: &HttpClient,
    body: &str,
    now: f64,
) -> Result<Value, String> {
    let v = parse_bank_body(body)?;
    let amount_raw = v.get("amount").cloned().unwrap_or(json!(3000.0));
    let amount = amount_raw
        .as_f64()
        .or_else(|| {
            amount_raw
                .as_str()
                .and_then(|s| s.replace(['$', ','], "").parse::<f64>().ok())
        })
        .ok_or_else(|| "`amount` must be a number".to_string())?;
    if !amount.is_finite() || amount <= 0.0 || amount > 1e9 {
        return Err("`amount` must be greater than 0".into());
    }
    let mut tickers: Vec<String> = Vec::new();
    if let Some(arr) = v["tickers"].as_array() {
        for x in arr {
            if let Some(t) = x.as_str() {
                let sym = t.trim().to_ascii_uppercase();
                if sym.is_empty() || tickers.contains(&sym) {
                    continue;
                }
                if account_by_ticker(&sym).is_none() {
                    return Err(format!(
                        "unknown dividend account `{sym}`; choose top-20 tickers"
                    ));
                }
                tickers.push(sym);
            }
        }
    }
    if tickers.is_empty() {
        return Err("choose at least one ticker from the top 20 to simulate".into());
    }
    if tickers.len() > 20 {
        return Err("at most 20 tickers can be simulated".into());
    }
    let monthly_contribution = v["monthly_contribution"]
        .as_f64()
        .or_else(|| {
            v["monthly_contribution"]
                .as_str()
                .and_then(|s| s.replace(['$', ','], "").parse::<f64>().ok())
        })
        .unwrap_or(0.0);
    if !monthly_contribution.is_finite() || !(0.0..=1e8).contains(&monthly_contribution) {
        return Err("`monthly_contribution` must be between 0 and 100,000,000".into());
    }
    let drip = v["drip"].as_bool().unwrap_or(true);
    let live = fetch_all(cfg, http, now);
    let each = amount / tickers.len() as f64;
    let mut holdings = HashMap::new();
    for t in &tickers {
        holdings.insert(t.clone(), each);
    }
    let empty_rb = serde_json::Map::new();
    let empty_shares = BTreeMap::new();
    let bank = bank_calc(
        &live,
        &holdings,
        monthly_contribution,
        drip,
        &empty_rb,
        &empty_shares,
    );
    let mut out = json!({
        "ok": true,
        "kind": "investor-mcp/dividend-simulation",
        "amount": round_to(amount, 2),
        "monthly_contribution": round_to(monthly_contribution, 2),
        "drip": drip,
        "tickers": tickers,
        "allocation_each": round_to(each, 2),
        "annual_income_now": bank["projected_annual_income"],
        "avg_monthly_income_now": bank["avg_monthly_income"],
        "monthly_calendar": bank["monthly_calendar"],
        "projection": bank["projection"],
        "holdings": bank["holdings"],
        "notes": [
            "Equal split across selected tickers, fractional shares assumed, constant price and trailing yield; not a forecast or recommendation.",
            "Does not change your saved Dividend Bank holdings.",
            "Check restriction/tax notes for covered-call ETFs, REITs and BDCs before investing."
        ]
    });
    if let Some(o) = out.as_object_mut() {
        o.insert("as_of".into(), json!(format_iso(now)));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_cfg(home: &std::path::Path) -> Config {
        Config {
            home: home.to_path_buf(),
            ..Config::from_env()
        }
    }

    fn live_fixture(ticker: &str, price: f64, ttm: f64, months: &[u32]) -> LiveAccount {
        let meta = account_by_ticker(ticker).expect("top20 ticker");
        let mut month_amounts = [0.0; 12];
        let each = ttm / months.len() as f64;
        for m in months {
            month_amounts[(*m - 1) as usize] = each;
        }
        LiveAccount {
            meta,
            price,
            ttm_dps: ttm,
            yield_rate: ttm / price,
            payout_months: months.to_vec(),
            schedule_months: if months.len() >= 10 {
                (1..=12).collect()
            } else {
                months.to_vec()
            },
            month_amounts,
            last_ex_date: "2026-12-01".into(),
            last_amount: each,
            observed_payments: months.len(),
            estimate_basis: "trailing 12-month distributions",
            price_change_1y_pct: 0.0,
            price_change_3y_pct: 0.0,
            price_change_5y_pct: 0.0,
            total_return_1y_pct: 0.0,
            estimated_roc_pct: 0.0,
            lifecycle_score: 100.0,
            lifecycle_stage: "Healthy",
            lifecycle_tone: "good",
            error: None,
        }
    }

    #[test]
    fn top20_is_complete_unique_and_covers_dividend_styles() {
        assert_eq!(TOP20.len(), 20);
        let mut seen = std::collections::HashSet::new();
        for (i, a) in TOP20.iter().enumerate() {
            assert_eq!(a.rank as usize, i + 1, "{}", a.ticker);
            assert!(seen.insert(a.ticker), "duplicate {}", a.ticker);
            assert!(!a.restrictions.is_empty(), "{} has restrictions", a.ticker);
            assert!(!a.tax_note.is_empty() && !a.risk_note.is_empty());
            assert!(!a.roc_risk.is_empty(), "{} ROC risk", a.ticker);
        }
        assert!(TOP20.iter().any(|a| a.ticker == "JEPQ"));
        assert!(TOP20.iter().filter(|a| a.cadence == "monthly").count() >= 8);
        let rules = global_restrictions();
        assert!(rules.as_array().unwrap().len() >= 8);
    }

    #[test]
    fn bank_calc_projects_drip_and_contributions_and_dividend_calendar() {
        let live = vec![
            live_fixture("JEPQ", 50.0, 6.0, &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]),
            live_fixture("SCHD", 25.0, 1.0, &[3, 6, 9, 12]),
        ];
        let mut holdings = HashMap::new();
        holdings.insert("JEPQ".to_string(), 1000.0);
        holdings.insert("SCHD".to_string(), 1000.0);
        let empty_rb = serde_json::Map::new();
        let empty_shares = BTreeMap::new();
        let bank = bank_calc(&live, &holdings, 100.0, true, &empty_rb, &empty_shares);
        assert_eq!(bank["total_invested"], 2000.0);
        // 1000*0.12 + 1000*0.04 = 160
        assert_eq!(bank["projected_annual_income"], 160.0);
        assert_eq!(bank["avg_monthly_income"], 13.33);
        let cal = bank["monthly_calendar"].as_array().unwrap();
        assert_eq!(cal.len(), 12);
        // January has JEPQ only: 120/12 = 10; March has both: 10 + 40/4 = 20.
        assert_eq!(cal[0]["amount"], 10.0);
        assert_eq!(cal[2]["amount"], 20.0);
        let proj = bank["projection"].as_array().unwrap();
        assert_eq!(proj.len(), 3);
        assert_eq!(proj[0]["months"], 6);
        assert_eq!(proj[1]["months"], 12);
        assert_eq!(proj[2]["months"], 24);
        let v6 = proj[0]["value"].as_f64().unwrap();
        assert!(v6 > 2600.0, "DRIP + contributions should grow value: {v6}");
        let v24 = proj[2]["value"].as_f64().unwrap();
        assert!(v24 > proj[1]["value"].as_f64().unwrap());

        // DRIP off: dividends collect as cash instead of growing positions.
        let no_drip = bank_calc(&live, &holdings, 0.0, false, &empty_rb, &empty_shares);
        let p6 = no_drip["projection"][0].as_object().unwrap();
        assert!(p6["dividends_collected"].as_f64().unwrap() > 70.0);
        assert_eq!(
            p6["value"].as_f64().unwrap(),
            2000.0 + p6["dividends_collected"].as_f64().unwrap()
        );
    }

    #[test]
    fn monthly_calendar_smooths_missing_or_double_months() {
        let live = vec![live_fixture(
            "JEPQ",
            50.0,
            6.0,
            &[2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12],
        )];
        let mut holdings = HashMap::new();
        holdings.insert("JEPQ".to_string(), 500.0);
        let bank = bank_calc(
            &live,
            &holdings,
            0.0,
            true,
            &serde_json::Map::new(),
            &BTreeMap::new(),
        );
        // $500 x 12% = $60/year -> $5/month, evenly across all 12 months
        // (January is not zero and December is not doubled).
        let cal = bank["monthly_calendar"].as_array().unwrap();
        assert_eq!(cal.len(), 12);
        for m in cal {
            assert!((m["amount"].as_f64().unwrap() - 5.0).abs() < 0.01, "{m}");
        }
    }

    #[test]
    fn single_ticker_projection_compounds_drip_and_respects_drip_off() {
        let a = live_fixture("JEPQ", 50.0, 6.0, &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
        let p = single_ticker_projection(&a, 100.0, true);
        assert_eq!(p["shares_now"], 100.0);
        let m12 = p["months"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["months"] == 12)
            .unwrap();
        assert!(m12["shares"].as_f64().unwrap() > 112.0, "{m12:#}");
        assert_eq!(m12["cash_collected"], 0.0);
        assert!(p["monthly_share_growth_avg_12m"].as_f64().unwrap() > 1.0);
        assert!(
            p["annual_income_after_12m"].as_f64().unwrap()
                > p["annual_dividend_now"].as_f64().unwrap()
        );

        let off = single_ticker_projection(&a, 100.0, false);
        assert_eq!(off["drip"], false);
        assert_eq!(off["shares_after_12m"], 100.0);
        let o12 = off["months"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["months"] == 12)
            .unwrap();
        assert!((o12["cash_collected"].as_f64().unwrap() - 600.0).abs() < 0.01);
        assert_eq!(o12["securities_value"], 5000.0);
    }

    #[test]
    fn state_roundtrip_is_owner_only_and_rejects_bad_input() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = test_cfg(dir.path());
        let mut st = BankState::default();
        assert!(st.drip);
        st.holdings.insert("JEPQ".into(), 500.0);
        st.monthly_contribution = 50.0;
        write_state(&cfg, &mut st).unwrap();
        let back = read_state(&cfg);
        assert_eq!(back.holdings.get("JEPQ"), Some(&500.0));
        assert_eq!(back.monthly_contribution, 50.0);
        assert!(back.drip);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(dividend_state_path(&cfg))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }
        // Invalid JSON body / amounts fail clearly.
        assert!(parse_bank_body("{").is_err());
    }
}
