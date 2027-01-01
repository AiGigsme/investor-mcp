//! HTML renderer for the Core Strategies page (`/core`).

use crate::playbook_html::{busy_overlay_html, dashboard_links, nav_html, BUSY_JS, CSS};
use serde_json::Value;
use std::collections::HashMap;

const CORE_CSS: &str = r#"
.core-hero-note{font-size:11.5px;color:#c6d4ea;line-height:1.55}
.core-card{border:1px solid var(--line);border-radius:16px;background:linear-gradient(180deg,rgba(18,30,52,.78),rgba(9,14,26,.6));padding:14px 15px;margin-top:12px}
.core-head{display:flex;justify-content:space-between;gap:10px;align-items:flex-start;flex-wrap:wrap;margin-bottom:4px}
.core-head h2{margin:0;font-size:19px;letter-spacing:-.01em}
.core-badge{font-size:9px;font-weight:850;letter-spacing:.08em;text-transform:uppercase;border:1px solid rgba(96,165,250,.45);color:#bfdbfe;background:rgba(96,165,250,.1);border-radius:999px;padding:3px 8px;white-space:nowrap}
.core-badge.ok{color:var(--green);border-color:rgba(52,211,153,.45);background:rgba(52,211,153,.08)}
.core-badge.warn{color:var(--amber);border-color:rgba(251,191,36,.45);background:rgba(251,191,36,.08)}
.core-sub{font-size:12px;color:var(--muted);line-height:1.5;margin:2px 0 8px}
.core-metrics{display:grid;grid-template-columns:repeat(auto-fit,minmax(126px,1fr));gap:7px;margin:8px 0}
.core-metric{border:1px solid var(--line);border-radius:10px;padding:7px 9px;background:rgba(7,11,20,.42)}
.core-metric span{display:block;font-size:9px;text-transform:uppercase;letter-spacing:.08em;color:var(--muted);font-weight:800;margin-bottom:2px}
.core-metric b{font-size:14px;display:block}
.core-metric small{font-size:10px;color:var(--muted)}
.core-alloc{display:grid;grid-template-columns:repeat(auto-fit,minmax(220px,1fr));gap:6px;margin:8px 0}
.core-alloc-row{display:flex;flex-direction:column;gap:3px;font-size:11px}
.core-alloc-top{display:flex;justify-content:space-between;gap:8px}
.core-bar{height:7px;border-radius:999px;background:rgba(148,163,184,.16);overflow:hidden}
.core-bar i{display:block;height:100%;border-radius:999px;background:linear-gradient(90deg,var(--blue),var(--green))}
.core-table-wrap{overflow-x:auto;margin-top:9px}
.core-table{width:100%;border-collapse:collapse;font-size:11px;min-width:700px}
.core-table th{font-size:9px;text-transform:uppercase;letter-spacing:.07em;color:var(--muted);text-align:right;padding:5px 6px;border-bottom:1px solid var(--line);white-space:nowrap}
.core-table th:first-child,.core-table td:first-child{text-align:left}
.core-table td{text-align:right;padding:5px 6px;border-bottom:1px dashed rgba(148,163,184,.13);white-space:nowrap}
.core-table td.l, .core-table th.l{text-align:left}
.core-table tr.sel{background:rgba(52,211,153,.07)}
.core-table .muted{color:var(--muted)}
.core-table .pos{color:var(--green)}
.core-table .neg{color:var(--red)}
.roc-high{color:#fecaca;border-color:rgba(248,113,113,.55);background:rgba(248,113,113,.1)}
.roc-mod{color:#fde68a;border-color:rgba(251,191,36,.5);background:rgba(251,191,36,.08)}
.roc-low{color:#bbf7d0;border-color:rgba(52,211,153,.45);background:rgba(52,211,153,.08)}
.core-regime-row{display:flex;gap:8px;flex-wrap:wrap;align-items:center;margin:8px 0}
.core-note{font-size:11px;color:var(--muted);line-height:1.5;margin-top:7px}
.core-disclaimer{margin-top:14px;border:1px solid var(--line);border-radius:12px;padding:10px 12px;background:rgba(7,11,20,.4);font-size:11px;color:var(--muted);line-height:1.55}
.core-info-btn{display:inline-flex;align-items:center;justify-content:center;width:23px;height:23px;border-radius:50%;padding:0;margin-left:6px;border:1px solid rgba(96,165,250,.55);background:rgba(96,165,250,.12);color:#dbeafe;font-size:12px;font-weight:850;line-height:1;vertical-align:middle}
.core-info-btn:hover{background:rgba(96,165,250,.26);border-color:rgba(96,165,250,.85)}
.core-info-card{max-width:780px}
.core-info-head{display:flex;justify-content:space-between;align-items:center;gap:8px;margin-bottom:8px}
.core-info-content h2{margin:0 0 4px;font-size:21px;letter-spacing:-.01em}
.core-info-content .core-info-meta{font-size:11px;color:var(--muted);margin-bottom:10px;line-height:1.5}
.core-info-sec{border-top:1px solid var(--line);padding-top:9px;margin-top:9px}
.core-info-sec h4{margin:0 0 4px;font-size:11px;text-transform:uppercase;letter-spacing:.08em;color:#bfdbfe}
.core-info-sec p{margin:0 0 5px;font-size:12px;line-height:1.55;color:#d8e4f5}
.core-info-sec ul{margin:3px 0 0;padding-left:18px;font-size:12px;line-height:1.55;color:#d8e4f5}
.core-info-sec li{margin-bottom:4px}
.core-info-sec.risk h4{color:var(--amber)}
.core-walk-btn{display:inline-flex;align-items:center;gap:5px;padding:3px 9px;margin-left:6px;font-size:10px;border-radius:999px;border:1px solid rgba(52,211,153,.55);background:rgba(52,211,153,.12);color:#d1fae5;font-weight:850;vertical-align:middle;white-space:nowrap}
.core-walk-btn:hover{background:rgba(52,211,153,.24);border-color:rgba(52,211,153,.85)}
.core-walk-card{max-width:820px;max-height:calc(100vh - 70px);overflow:auto}
.core-walk-head{display:flex;justify-content:space-between;align-items:flex-start;gap:12px;margin-bottom:8px}
.core-walk-head h2{margin:3px 0 0;font-size:21px;letter-spacing:-.01em}
.core-walk-steps{display:flex;gap:6px;flex-wrap:wrap;margin:8px 0 10px}
.core-walk-dot{font-size:9.5px;font-weight:800;letter-spacing:.03em;padding:3px 8px;border-radius:999px;border:1px solid var(--line);color:var(--muted);background:rgba(148,163,184,.06)}
.core-walk-dot.on{color:#04221a;background:linear-gradient(135deg,var(--green),#22d3ee);border-color:transparent}
.core-walk-body{font-size:12.5px;line-height:1.55;color:#d8e4f5}
.core-walk-body p{margin:0 0 7px}
.core-walk-body ul{margin:4px 0 8px;padding-left:18px}
.core-walk-body li{margin-bottom:4px}
.core-walk-sec{border-top:1px solid var(--line);padding-top:9px;margin-top:9px}
.core-walk-sec h4{margin:0 0 4px;font-size:11px;text-transform:uppercase;letter-spacing:.08em;color:#bfdbfe}
.core-walk-table{width:100%;border-collapse:collapse;font-size:11.5px;margin:8px 0;min-width:560px}
.core-walk-table th{font-size:9px;text-transform:uppercase;letter-spacing:.07em;color:var(--muted);text-align:right;padding:4px 6px;border-bottom:1px solid var(--line)}
.core-walk-table th:first-child,.core-walk-table td:first-child{text-align:left}
.core-walk-table td{text-align:right;padding:6px;border-bottom:1px dashed rgba(148,163,184,.15);vertical-align:top}
.core-walk-table td:first-child{text-align:left}
.core-walk-scroll{overflow-x:auto}
.core-walk-ticket-link{display:inline-block;padding:3px 8px;border-radius:999px;border:1px solid rgba(52,211,153,.55);background:rgba(52,211,153,.12);color:#d1fae5;text-decoration:none;font-size:10.5px;font-weight:800;white-space:nowrap}
.core-walk-ticket-link:hover{background:rgba(52,211,153,.24)}
.core-walk-amount{display:flex;align-items:center;gap:8px;flex-wrap:wrap;margin:7px 0}
.core-walk-amount input{width:140px;background:#070d18;border:1px solid var(--line);color:var(--text);border-radius:9px;padding:7px 9px;font-size:13px}
.core-walk-summary{font-size:11.5px;color:#cbd7ec;margin:5px 0 3px}
.core-walk-nav{display:flex;justify-content:space-between;align-items:center;gap:8px;margin-top:12px;border-top:1px solid var(--line);padding-top:10px}
.core-walk-nav .core-info-meta{margin:0 auto}
@media print{.core-info-btn,.core-walk-btn{display:none}.core-card,.core-disclaimer{border-color:#bbb;background:#fff;color:#111}.core-table th,.core-table td{color:#111}}
"#;

fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

fn s<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(|x| x.as_str()).unwrap_or("")
}

fn f(v: &Value, key: &str) -> f64 {
    v.get(key).and_then(|x| x.as_f64()).unwrap_or(0.0)
}

fn pct(x: f64) -> String {
    format!("{x:+.2}%")
}

fn pct_plain(x: f64) -> String {
    format!("{x:.2}%")
}

fn num2(x: f64) -> String {
    format!("{x:.2}")
}

fn sign_cls(x: f64) -> &'static str {
    if x > 0.0 {
        "pos"
    } else if x < 0.0 {
        "neg"
    } else {
        "muted"
    }
}

fn metric_card(label: &str, main: &str, sub: &str) -> String {
    format!(
        "<div class=\"core-metric\"><span>{}</span><b>{}</b><small>{}</small></div>",
        esc(label),
        esc(main),
        esc(sub)
    )
}

fn render_metrics(st: &Value) -> String {
    let m = &st["metrics"];
    let b = &st["benchmark"];
    let mut h = String::from("<div class=\"core-metrics\">");
    h.push_str(&metric_card(
        "CAGR (model)",
        &pct(f(m, "cagr_pct")),
        &format!("SPY {}", pct(f(b, "cagr_pct"))),
    ));
    h.push_str(&metric_card(
        "Total return",
        &pct(f(m, "total_return_pct")),
        &format!("SPY {}", pct(f(b, "total_return_pct"))),
    ));
    h.push_str(&metric_card(
        "Volatility",
        &pct_plain(f(m, "volatility_pct")),
        &format!("SPY {}", pct_plain(f(b, "volatility_pct"))),
    ));
    h.push_str(&metric_card(
        "Sharpe (rf 0)",
        &num2(f(m, "sharpe")),
        &format!("SPY {}", num2(f(b, "sharpe"))),
    ));
    h.push_str(&metric_card(
        "Max drawdown",
        &pct(f(m, "max_drawdown_pct")),
        &format!("SPY {}", pct(f(b, "max_drawdown_pct"))),
    ));
    h.push_str(&metric_card(
        "Rebalances",
        &format!("{}", f(m, "rebalances") as i64),
        &format!(
            "avg turnover {} · 5 bps",
            pct_plain(f(m, "avg_turnover_pct"))
        ),
    ));
    h.push_str("</div>");
    let start = s(m, "start_date");
    let end = s(m, "end_date");
    let days = m["trading_days"].as_u64().unwrap_or(0);
    h.push_str(&format!(
        "<div class=\"core-note\">Backtest window {} → {} ({} trading days), daily closes, 5 bps modeled cost per unit turnover, no taxes/dividends/slippage/leverage. SPY is the buy-and-hold benchmark over the same window.</div>",
        esc(start), esc(end), days
    ));
    h
}

fn render_allocation(alloc: &Value) -> String {
    let arr = alloc.as_array().cloned().unwrap_or_default();
    if arr.is_empty() {
        return "<div class=\"core-note\">100% cash — no asset passed the model filters.</div>"
            .into();
    }
    let mut h = String::from("<div class=\"core-alloc\">");
    for row in arr {
        let w = f(&row, "weight_pct").clamp(0.0, 100.0);
        let sym = s(&row, "symbol");
        let name = s(&row, "name");
        h.push_str(&format!(
            "<div class=\"core-alloc-row\"><div class=\"core-alloc-top\"><b>{} · {}</b><span>{:.1}%</span></div><div class=\"core-bar\"><i style=\"width:{:.1}%\"></i></div><div class=\"core-note\" style=\"margin-top:0\">{}</div></div>",
            esc(sym), esc(name), w, w, esc(name)
        ));
    }
    h.push_str("</div>");
    h
}

fn roc_badge(tag: &str) -> String {
    let t = tag.trim();
    if t.is_empty() || t == "—" {
        return "<span class=\"core-badge\">n/a</span>".into();
    }
    let low = t.to_ascii_lowercase();
    let cls = if low.contains("high") && !low.contains("moderate") {
        "roc-high"
    } else if low.starts_with("moderate") || low.contains("moderate") {
        if low.starts_with("low") {
            "roc-low"
        } else {
            "roc-mod"
        }
    } else {
        "roc-low"
    };
    format!("<span class=\"core-badge {}\">{}</span>", cls, esc(t))
}

fn render_factor_table(st: &Value) -> String {
    let mut h = String::from("<div class=\"core-table-wrap\"><table class=\"core-table\"><thead><tr><th class=\"l\">ETF</th><th class=\"l\">Role</th><th>3m mom</th><th>6m mom</th><th>Trend vs 100d</th><th>63d vol</th><th>Factor score</th><th class=\"l\">Status</th><th>Weight</th></tr></thead><tbody>");
    for r in st["universe"].as_array().into_iter().flatten() {
        let selected = r["selected"].as_bool().unwrap_or(false);
        let status = if selected {
            "Selected".to_string()
        } else if r["eligible"].as_bool().unwrap_or(false) {
            "Eligible (not top 3)".to_string()
        } else {
            "Filtered out".to_string()
        };
        h.push_str(&format!(
            "<tr class=\"{}\"><td class=\"l\"><b>{}</b><br><span class=\"muted\">{}</span></td><td class=\"l\">{}</td><td class=\"{}\">{}</td><td class=\"{}\">{}</td><td class=\"{}\">{}</td><td>{}</td><td>{:.1}</td><td class=\"l\">{}</td><td>{:.1}%</td></tr>",
            if selected { "sel" } else { "" },
            esc(s(r, "symbol")),
            esc(s(r, "name")),
            esc(s(r, "class")),
            sign_cls(f(r, "mom3_pct")),
            pct(f(r, "mom3_pct")),
            sign_cls(f(r, "mom6_pct")),
            pct(f(r, "mom6_pct")),
            sign_cls(f(r, "trend_pct")),
            pct(f(r, "trend_pct")),
            pct_plain(f(r, "vol_pct")),
            f(r, "score_100"),
            esc(&status),
            f(r, "weight_pct")
        ));
    }
    h.push_str("</tbody></table></div>");
    h
}

fn render_risk_table(st: &Value) -> String {
    let mut h = String::from("<div class=\"core-table-wrap\"><table class=\"core-table\"><thead><tr><th class=\"l\">Asset</th><th class=\"l\">Role</th><th>6m momentum</th><th>Trend vs 100d</th><th>63d vol</th><th class=\"l\">Dual-momentum filter</th><th>Weight</th></tr></thead><tbody>");
    for r in st["universe"].as_array().into_iter().flatten() {
        let selected = r["selected"].as_bool().unwrap_or(false);
        let eligible = r["eligible"].as_bool().unwrap_or(false);
        let status = if selected {
            "Selected · inverse-vol"
        } else if eligible {
            "Eligible (not top 3)"
        } else {
            "Failed trend/momentum"
        };
        h.push_str(&format!(
            "<tr class=\"{}\"><td class=\"l\"><b>{}</b><br><span class=\"muted\">{}</span></td><td class=\"l\">{}</td><td class=\"{}\">{}</td><td class=\"{}\">{}</td><td>{}</td><td class=\"l\">{}</td><td>{:.1}%</td></tr>",
            if selected { "sel" } else { "" },
            esc(s(r, "symbol")),
            esc(s(r, "name")),
            esc(s(r, "class")),
            sign_cls(f(r, "mom6_pct")),
            pct(f(r, "mom6_pct")),
            sign_cls(f(r, "trend_pct")),
            pct(f(r, "trend_pct")),
            pct_plain(f(r, "vol_pct")),
            if eligible { format!("{} · {}", esc(status), "") } else { esc(status) },
            f(r, "weight_pct")
        ));
    }
    h.push_str("</tbody></table></div>");
    h
}

fn render_income_table(st: &Value) -> String {
    let mut h = String::from("<div class=\"core-table-wrap\"><table class=\"core-table\"><thead><tr><th class=\"l\">Income ETF</th><th class=\"l\">Role</th><th class=\"l\">ROC risk</th><th>6m momentum</th><th>63d vol</th><th>1y max DD</th><th>Score</th><th class=\"l\">Sleeve</th><th>Weight</th></tr></thead><tbody>");
    for r in st["universe"].as_array().into_iter().flatten() {
        let selected = r["selected"].as_bool().unwrap_or(false);
        h.push_str(&format!(
            "<tr class=\"{}\"><td class=\"l\"><b>{}</b><br><span class=\"muted\">{}</span></td><td class=\"l\">{}</td><td class=\"l\">{}</td><td class=\"{}\">{}</td><td>{}</td><td>{}</td><td>{:.1}</td><td class=\"l\">{}</td><td>{:.1}%</td></tr>",
            if selected { "sel" } else { "" },
            esc(s(r, "symbol")),
            esc(s(r, "name")),
            esc(s(r, "class")),
            roc_badge(s(r, "roc_risk")),
            sign_cls(f(r, "mom6_pct")),
            pct(f(r, "mom6_pct")),
            pct_plain(f(r, "vol_pct")),
            pct(f(r, "max_dd_1y_pct")),
            f(r, "score_100"),
            if selected { "Selected" } else { "Not selected" },
            f(r, "weight_pct")
        ));
    }
    h.push_str("</tbody></table></div>");
    h
}

fn strategy_table(st: &Value) -> String {
    match s(st, "id") {
        "multi_factor" => render_factor_table(st),
        "risk_parity" => render_risk_table(st),
        "income_overlay" => render_income_table(st),
        _ => String::new(),
    }
}

fn render_strategy(st: &Value) -> String {
    let id = s(st, "id");
    let regime_on = st["regime"]["risk_on"].as_bool();
    let regime_cls = match regime_on {
        Some(true) => "ok",
        Some(false) => "warn",
        None => "",
    };
    let mut h = String::from("<section class=\"core-card\" id=\"core-");
    h.push_str(&esc(id));
    h.push_str("\"><div class=\"core-head\"><div><h2>");
    h.push_str(&esc(s(st, "name")));
    h.push_str("</h2><span class=\"core-badge\">");
    h.push_str(&esc(s(st, "badge")));
    h.push_str("</span><button type=\"button\" class=\"core-info-btn\" onclick=\"openCoreInfo('");
    h.push_str(&esc(id));
    h.push_str("')\" title=\"What is this? How it works / how to use it\" aria-label=\"About ");
    h.push_str(&esc(s(st, "name")));
    h.push_str(
        "\">ⓘ</button><button type=\"button\" class=\"core-walk-btn\" onclick=\"openCoreWalk('",
    );
    h.push_str(&esc(id));
    h.push_str("')\" title=\"Step-by-step walkthrough: what it is, how it works, current holdings, how to put it in play\">🚶 Walk Me Through It</button></div><span class=\"core-badge ");
    h.push_str(regime_cls);
    h.push_str("\">");
    h.push_str(&esc(s(&st["regime"], "label")));
    h.push_str("</span></div><p class=\"core-sub\">");
    h.push_str(&esc(s(st, "description")));
    h.push_str("</p>");
    h.push_str(&format!(
        "<div class=\"core-regime-row\"><span class=\"chip\">Model: {}</span><span class=\"chip\">Rebalance: {}</span><span class=\"chip\">Benchmark: SPY</span></div>",
        esc(s(st, "name")),
        esc(s(st, "rebalance"))
    ));
    h.push_str(&render_metrics(st));
    h.push_str("<div class=\"rh-sec-title\" style=\"font-size:13px;margin:9px 0 2px\">Current target allocation</div>");
    h.push_str(&render_allocation(&st["allocation"]));
    if !s(&st["regime"], "note").is_empty() {
        h.push_str(&format!(
            "<div class=\"banner\" style=\"margin-top:8px\">{} </div>",
            esc(s(&st["regime"], "note"))
        ));
    }
    if !s(&st["regime"], "roc_note").is_empty() {
        h.push_str(&format!(
            "<div class=\"core-note\">{}</div>",
            esc(s(&st["regime"], "roc_note"))
        ));
    }
    h.push_str("<div class=\"rh-sec-title\" style=\"font-size:13px;margin:11px 0 2px\">Factor / allocation detail</div>");
    h.push_str(&strategy_table(st));
    h.push_str("<details style=\"margin-top:10px\"><summary>Method, assumptions &amp; limitations</summary><div class=\"dbody\"><p>");
    h.push_str(&esc(s(st, "methodology")));
    h.push_str("</p><p class=\"muted\">Public daily bars from Robinhood; no look-ahead (signals use closes through the rebalance day, returns start next day close). Survivorship/ETF-proxy bias, dividends not reinvested in price backtest, no taxes or slippage beyond the modeled 5 bps turnover cost. This is a research model, not investment advice and not a JPMorgan product or forecast.</p></div></details>");
    h.push_str("</section>");
    h
}

fn info_items(info: &Value, key: &str, fallback: &str) -> Vec<String> {
    let mut out: Vec<String> = info[key]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    if out.is_empty() && !fallback.trim().is_empty() {
        out.push(fallback.to_string());
    }
    out
}

fn info_list(items: &[String]) -> String {
    if items.is_empty() {
        return String::new();
    }
    let mut h = String::from("<ul>");
    for it in items {
        h.push_str(&format!("<li>{}</li>", esc(it)));
    }
    h.push_str("</ul>");
    h
}

fn render_info_modal(data: &Value) -> String {
    let mut h = String::from("<div class=\"modal\" id=\"core-info-modal\" hidden role=\"dialog\" aria-modal=\"true\" aria-label=\"Core strategy information\"><div class=\"modal-card core-info-card\"><div class=\"core-info-head\"><span class=\"core-badge\">ⓘ Strategy guide · what it is · how it works · how to use it</span><button type=\"button\" class=\"core-info-close\" onclick=\"closeCoreInfo()\">✕ Close</button></div>");
    for st in data["strategies"].as_array().into_iter().flatten() {
        let id = s(st, "id");
        let info = &st["info"];
        let what = s(info, "what");
        let what = if what.is_empty() {
            s(st, "description")
        } else {
            what
        };
        let how = info_items(info, "how", s(st, "methodology"));
        let mut use_items = info_items(info, "use", "");
        if use_items.is_empty() {
            use_items.push("Use this as research only: review current allocation and risk metrics, then decide with your own plan and risk tolerance. Nothing is auto-traded.".into());
        }
        let mut risks = info_items(info, "risks", "");
        if risks.is_empty() {
            risks.push("Backtested model with ETF proxies; not a forecast, not JPMorgan proprietary, no taxes/fund fees/dividends modeled.".into());
        }
        h.push_str(&format!(
            "<div class=\"core-info-content\" data-core-info=\"{}\" hidden>",
            esc(id)
        ));
        h.push_str(&format!(
            "<h2>ⓘ {} <span class=\"core-badge\">{}</span></h2>",
            esc(s(st, "name")),
            esc(s(st, "badge"))
        ));
        h.push_str(&format!(
            "<div class=\"core-info-meta\">Benchmark: SPY · Rebalance: {} · Current regime: {} · No orders placed</div>",
            esc(s(st, "rebalance")),
            esc(s(&st["regime"], "label"))
        ));
        h.push_str(&format!(
            "<div class=\"core-info-sec\"><h4>What it is</h4><p>{}</p></div>",
            esc(what)
        ));
        h.push_str(&format!(
            "<div class=\"core-info-sec\"><h4>How it works</h4>{}</div>",
            info_list(&how)
        ));
        h.push_str(&format!(
            "<div class=\"core-info-sec\"><h4>How to use it</h4>{}</div>",
            info_list(&use_items)
        ));
        h.push_str(&format!(
            "<div class=\"core-info-sec risk\"><h4>Risks &amp; limitations</h4>{}</div>",
            info_list(&risks)
        ));
        h.push_str("</div>");
    }
    h.push_str("</div></div>");
    h
}

fn render_walk_modal() -> String {
    r#"<div class="modal" id="core-walk-modal" hidden role="dialog" aria-modal="true" aria-label="Core strategy walkthrough"><div class="modal-card core-walk-card"><div class="core-walk-head"><div><span class="core-badge">🚶 Walk Me Through It</span><h2 id="core-walk-title">Strategy walkthrough</h2></div><button type="button" class="core-info-close" onclick="closeCoreWalk()">✕ Close</button></div><div id="core-walk-body"></div><div class="core-walk-nav"><button type="button" id="core-walk-back" onclick="walkStep(-1)">← Back</button><span id="core-walk-step" class="core-info-meta"></span><button type="button" class="primary" id="core-walk-next" onclick="walkStep(1)">Next →</button></div></div></div>"#.to_string()
}

pub fn render(data: &Value, dashboard: bool, links: Option<&HashMap<String, String>>) -> String {
    let owned_links;
    let links = match links {
        Some(l) => l,
        None => {
            owned_links = dashboard_links();
            &owned_links
        }
    };
    let mut html = String::with_capacity(80_000);
    html.push_str("<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\">");
    html.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">");
    html.push_str("<meta name=\"color-scheme\" content=\"dark\">");
    html.push_str("<title>Core Strategies — investor-mcp</title><style>");
    html.push_str(CSS);
    html.push_str(CORE_CSS);
    html.push_str("</style></head><body>");
    if dashboard {
        html.push_str(busy_overlay_html());
    }
    html.push_str("<div class=\"wrap\">");
    html.push_str(&nav_html("core", links));

    html.push_str("<header class=\"hero\"><div class=\"topline\"><div class=\"brand\">INVESTOR<span>·</span>MCP<em>CORE STRATEGIES</em></div><div class=\"hero-actions\">");
    if dashboard {
        html.push_str("<button type=\"button\" onclick=\"if(window.__busyShow)window.__busyShow('Refreshing Core Strategies — fetching 5-year ETF history and running monthly rebalances…');location.reload()\">↻ Refresh</button>");
    }
    html.push_str(
        "<button type=\"button\" onclick=\"window.print()\">Print / PDF</button></div></div>",
    );
    html.push_str("<div class=\"hero-main\"><div><p class=\"eyebrow\">Systematic portfolio models · monthly rebalance · long-only ETF proxies</p><h1>Core <span>strategies</span></h1><p class=\"lede\">Three transparent institutional-style models built from public ETF daily bars: multi-factor rotation, risk parity with dual momentum, and an income + hedge overlay. Research only — this page never places orders.</p></div>");
    let reg = &data["market_regime"];
    let reg_on = reg["risk_on"].as_bool().unwrap_or(false);
    let reg_sub = format!(
        "SPY {} · 100d trend {} · 3m {} · 6m {}",
        pct_plain(f(reg, "trend_pct")),
        pct(f(reg, "trend_pct")),
        pct(f(reg, "mom3_pct")),
        pct(f(reg, "mom6_pct"))
    );
    html.push_str(&format!(
        "<div class=\"regime {}\"><span class=\"regime-k\">SPY regime</span><b>{}</b><small>{}</small></div>",
        if reg_on { "regime-risk_on" } else { "regime-cautious" },
        if reg_on { "Risk-on" } else { "Cautious / risk-off" },
        reg_sub
    ));
    html.push_str("</div></div><div class=\"chips\">");
    html.push_str(&format!(
        "<span class=\"chip\">Models <b>{}</b></span>",
        data["strategies"].as_array().map(|a| a.len()).unwrap_or(0)
    ));
    html.push_str(&format!(
        "<span class=\"chip\">As of <b>{}</b></span>",
        esc(s(data, "as_of_date"))
    ));
    html.push_str("<span class=\"chip\">Benchmark <b>SPY</b></span>");
    html.push_str("<span class=\"chip\">Cost model <b>5 bps turnover</b></span>");
    html.push_str("<span class=\"chip\">Orders <b>none — research only</b></span>");
    html.push_str("</div></header>");

    html.push_str("<div class=\"banner\" style=\"margin-top:12px\"><b>What these are:</b> transparent retail-accessible versions of institutional strategy families — <b>factor rotation</b>, <b>risk parity / dual momentum</b>, and <b>hedged income overlay</b>. They are not JPMorgan proprietary strategies, not optimized forecasts, and their backtests use simplified daily closes. Use them as allocation research, not as a guarantee.</div>");

    let errors = data["errors"].as_array().cloned().unwrap_or_default();
    if !errors.is_empty() {
        html.push_str("<details class=\"banner amber\" style=\"margin-top:10px\"><summary><b>Data gaps / skipped inputs</b></summary><ul>");
        for e in errors {
            html.push_str(&format!("<li>{}</li>", esc(e.as_str().unwrap_or(""))));
        }
        html.push_str("</ul></details>");
    }

    let strategies = data["strategies"].as_array().cloned().unwrap_or_default();
    if strategies.is_empty() {
        html.push_str("<div class=\"banner amber\" style=\"margin-top:12px\">No core strategy could be computed — check public market-data connectivity and refresh.</div>");
    }
    for st in &strategies {
        html.push_str(&render_strategy(st));
    }

    html.push_str("<div class=\"core-disclaimer\"><b>Research, not advice.</b> These models use liquid ETF proxies, monthly rebalancing, long-only weights and simplified daily-close backtests. They do not include taxes, fund fees (expense ratios), bid/ask spreads beyond the 5 bps turnover assumption, or dividends reinvested in the price series. Backtests are hypothetical and not achievable returns. ETF proxies can differ from the strategy they represent; covered-call/ROC ETFs can erode NAV. No orders are placed from this page — equity orders go only through the approval-gated AI Stock Manager / Robinhood ticket on <a href=\"/robinhood\">/robinhood</a>.</div>");
    html.push_str("<footer class=\"foot\"><div><b>Method summary:</b> monthly signals from 63/126-day momentum, 100-day trend and 63-day realized volatility; inverse-vol weights capped at 50%; 21-trading-day rebalance; 5 bps turnover cost. See each model’s Method details.</div></footer>");
    html.push_str("</div>");
    html.push_str(&render_info_modal(data));
    html.push_str(&render_walk_modal());
    let walk_data = serde_json::json!({
        "as_of_date": data["as_of_date"],
        "strategies": data["strategies"],
    });
    let walk_json = walk_data.to_string().replace("</", "<\\/");
    html.push_str(&format!(
        "<script type=\"application/json\" id=\"core-walk-data\">{}</script>",
        walk_json
    ));
    if dashboard {
        html.push_str("<script>");
        html.push_str(BUSY_JS);
        html.push_str("</script>");
    }
    html.push_str(r#"<script>
(function(){
  window.openCoreInfo=function(id){
    var m=document.getElementById('core-info-modal'); if(!m) return;
    var panels=m.querySelectorAll('[data-core-info]');
    for(var i=0;i<panels.length;i++){ panels[i].hidden = panels[i].getAttribute('data-core-info')!==id; }
    m.hidden=false; document.body.style.overflow='hidden';
  };
  window.closeCoreInfo=function(){
    var m=document.getElementById('core-info-modal'); if(!m) return;
    m.hidden=true; document.body.style.overflow='';
  };
  document.addEventListener('keydown',function(e){ if(e.key==='Escape'){ window.closeCoreWalk(); window.closeCoreInfo(); } });
  var m=document.getElementById('core-info-modal');
  if(m){ m.addEventListener('click',function(e){ if(e.target===m) window.closeCoreInfo(); }); }
  var wm=document.getElementById('core-walk-modal');
  if(wm){ wm.addEventListener('click',function(e){ if(e.target===wm) window.closeCoreWalk(); }); }
  function walkEsc(v){ return String(v==null?'':v).replace(/[&<>"']/g,function(c){ return {'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]; }); }
  function walkUsd(x){ if(x==null||!isFinite(Number(x))) return '—'; return '$'+Number(x).toLocaleString('en-US',{maximumFractionDigits:2,minimumFractionDigits:2}); }
  function walkList(items){ var a=items||[]; if(!a.length) return ''; return '<ul>'+a.map(function(x){return '<li>'+walkEsc(x)+'</li>';}).join('')+'</ul>'; }
  function walkData(){ try{ return JSON.parse(document.getElementById('core-walk-data').textContent||'{}'); }catch(e){ return {strategies:[]}; } }
  function walkStrategy(id){ var d=walkData(); return (d.strategies||[]).find(function(s){return s.id===id;}); }
  var __walk={id:null,step:0,amount:10000};
  var WALK_LABELS=['What it is','How it works','What it holds now','Put it in play','Keep it on track'];
  window.openCoreWalk=function(id){
    var st=walkStrategy(id); if(!st) return;
    __walk={id:id,step:0,amount:10000};
    var m=document.getElementById('core-walk-modal'); if(!m) return;
    m.hidden=false; document.body.style.overflow='hidden'; renderCoreWalk();
  };
  window.closeCoreWalk=function(){
    var m=document.getElementById('core-walk-modal'); if(!m) return;
    m.hidden=true; document.body.style.overflow=''; __walk.id=null;
  };
  window.walkStep=function(delta){
    if(!__walk.id) return;
    var next=__walk.step+delta;
    if(next>=WALK_LABELS.length){ window.closeCoreWalk(); return; }
    __walk.step=Math.max(0,next); renderCoreWalk();
  };
  window.walkSetAmount=function(v){
    var n=Number(String(v||'').replace(/[^0-9.]/g,''));
    __walk.amount=(isFinite(n)&&n>0)?n:0;
    renderWalkTickets();
  };
  function renderWalkTickets(){
    var box=document.getElementById('core-walk-tickets'); var st=walkStrategy(__walk.id); if(!box||!st) return;
    var alloc=st.allocation||[], amount=__walk.amount||0, data=walkData();
    var linkCount=0;
    var rows=alloc.map(function(a){
      var w=Number(a.weight_pct||0), dollars=amount*w/100, price=Number(a.price||0), sym=a.symbol||'';
      var shares=0;
      if(sym!=='CASH' && price>0){ shares=Math.floor(dollars/price); }
      var action='';
      if(sym!=='CASH'){
        if(price>0 && shares>=1){
          var url='/robinhood?trade=1&source=core_'+encodeURIComponent(st.id)+'&source_label='+encodeURIComponent(st.name)+'&play_id='+encodeURIComponent('core-'+st.id+'-'+sym)+'&symbol='+encodeURIComponent(sym)+'&side=buy&type=limit&qty='+shares+'&limit='+encodeURIComponent(price.toFixed(2));
          action='<a class="core-walk-ticket-link" href="'+url+'">Prefill ticket →</a>';
          linkCount++;
        } else if(price>0){ action='<span class="core-info-meta">below 1 share</span>'; }
      }
      return '<tr><td><b>'+walkEsc(sym)+'</b><div class="core-info-meta">'+walkEsc(a.name||'')+'</div></td><td>'+w.toFixed(1)+'%</td><td>'+walkUsd(dollars)+'</td><td>'+(sym==='CASH'?'—':(price>0?walkUsd(price):'n/a'))+'</td><td>'+(sym==='CASH'?'cash':(shares>=1?(shares+' sh'):'—'))+'</td><td>'+action+'</td></tr>';
    }).join('');
    var none=linkCount===0?'<div class="banner amber" style="margin:6px 0"><b>No ETF ticket to prefill.</b> The model currently wants cash, or this example amount is too small to buy one whole share of any target ETF. If the model is defensive, staying in cash/T-bills is the action — wait for the next monthly rebalance signal.</div>':'';
    box.innerHTML=none+'<div class="core-walk-summary">Model target for <b>'+walkUsd(amount)+'</b> · weights from the current allocation. Whole shares rounded down; uninvested remainder stays cash.</div><div class="core-walk-scroll"><table class="core-walk-table"><thead><tr><th>ETF</th><th>Target</th><th>Dollars</th><th>Ref price</th><th>Whole shares</th><th>Action</th></tr></thead><tbody>'+rows+'</tbody></table></div><div class="core-info-meta">Ref price = last daily close ('+walkEsc(data.as_of_date||'')+'). “Prefill ticket” opens the approval-gated Robinhood ticket with symbol, whole-share quantity and a limit at that close. You must still Preview order and Place order — I approve, and review live prices/your own limit. Core models are research, not advice and not auto-traded.</div>';
  }
  function renderCoreWalk(){
    var st=walkStrategy(__walk.id); var m=document.getElementById('core-walk-modal'); if(!st||!m) return;
    var body=document.getElementById('core-walk-body'); var title=document.getElementById('core-walk-title');
    if(title) title.textContent=st.name+' · Walk Me Through It';
    var info=st.info||{}, reg=st.regime||{}, met=st.metrics||{}, bench=st.benchmark||{};
    var steps='<div class="core-walk-steps">'+WALK_LABELS.map(function(l,i){ return '<span class="core-walk-dot'+(i===__walk.step?' on':'')+'">'+(i+1)+'. '+walkEsc(l)+'</span>'; }).join('')+'</div>';
    var html=steps; var i=__walk.step;
    if(i===0){
      html+='<p><b>'+walkEsc(st.name)+'</b> <span class="core-badge">'+walkEsc(st.badge||'')+'</span></p>';
      html+='<p>'+walkEsc(info.what||st.description||'')+'</p>';
      html+='<div class="core-walk-sec"><h4>Right now</h4><p><b>Regime:</b> '+walkEsc(reg.label||'—')+' · <b>Rebalance:</b> '+walkEsc(st.rebalance||'—')+' · <b>Benchmark:</b> SPY</p><p>'+walkEsc(reg.note||'')+'</p></div>';
      html+='<div class="core-walk-sec"><h4>Quick numbers (backtest vs SPY)</h4><p>CAGR <b>'+Number(met.cagr_pct||0).toFixed(2)+'%</b> vs SPY '+Number(bench.cagr_pct||0).toFixed(2)+'% · volatility '+Number(met.volatility_pct||0).toFixed(2)+'% · Sharpe '+Number(met.sharpe||0).toFixed(2)+' · max drawdown '+Number(met.max_drawdown_pct||0).toFixed(2)+'%.</p></div>';
      html+='<p class="core-info-meta">This is a transparent research model in the style of institutional factor / risk-parity / hedged-income approaches — not a JPMorgan proprietary product, not a forecast, and nothing is auto-traded.</p>';
    } else if(i===1){
      html+='<div class="core-walk-sec"><h4>How the model decides</h4>'+walkList(info.how)+'</div>';
      html+='<div class="core-walk-sec"><h4>Rules &amp; assumptions</h4><p>'+walkEsc(st.methodology||'')+'</p></div>';
      html+='<p class="core-info-meta">Daily closes from public market data; monthly 21-trading-day rebalance; 5 bps modeled turnover cost; no taxes, fund fees, dividends or extra slippage modeled.</p>';
    } else if(i===2){
      var alloc=st.allocation||[];
      html+='<div class="core-walk-sec"><h4>Current target allocation — '+walkEsc(reg.label||'')+'</h4><table class="core-walk-table"><thead><tr><th>Holding</th><th>Target weight</th><th>Ref price</th></tr></thead><tbody>'+alloc.map(function(a){ return '<tr><td><b>'+walkEsc(a.symbol||'')+'</b><div class="core-info-meta">'+walkEsc(a.name||'')+'</div></td><td>'+Number(a.weight_pct||0).toFixed(1)+'%</td><td>'+(a.symbol==='CASH'?'—':walkUsd(a.price))+'</td></tr>'; }).join('')+'</tbody></table><p>'+walkEsc(reg.note||'')+'</p></div>';
      html+='<div class="core-walk-sec"><h4>What the table means</h4><p>The model is long-only and rebalances monthly. Weights are targets, not guaranteed fills. If an asset fails the model filter it is absent or replaced by cash; the model does not short or use leverage.</p></div>';
    } else if(i===3){
      html+='<div class="core-walk-sec"><h4>Put it in play (manual, approval-gated)</h4><p>Enter the amount you want to allocate. The model weights are converted into target dollars and approximate whole shares. This is an allocation example for your own review — not a recommendation or auto-order.</p><div class="core-walk-amount"><label for="core-walk-amount"><b>Amount to allocate $</b></label><input id="core-walk-amount" type="number" min="0" step="100" value="'+Number(__walk.amount||0)+'" oninput="walkSetAmount(this.value)"><span class="core-info-meta">Default $10,000 example</span></div><div id="core-walk-tickets"></div></div>';
      html+='<div class="core-walk-sec"><h4>If you choose to act</h4><ul><li>Click <b>Prefill ticket →</b> for each ETF; it opens the Robinhood tab with symbol, quantity and a limit at the last close.</li><li>Review live quote/limit and click <b>Preview order</b>, then <b>Place order — I approve</b> (Robinhood human approval may also be required).</li><li>Keep the cash remainder in the account; fractional shares and tax lots are not modeled here.</li></ul></div>';
    } else {
      html+='<div class="core-walk-sec"><h4>How to use it month to month</h4>'+walkList(info.use)+'</div>';
      html+='<div class="core-walk-sec"><h4>Risks &amp; limitations</h4>'+walkList(info.risks)+'</div>';
      html+='<div class="core-walk-sec"><h4>Rebalance checklist</h4><ul><li>Refresh the model page; read the regime label and new target weights.</li><li>Compare current portfolio weights with target weights; decide whether drift justifies trading costs/taxes.</li><li>Place any trades manually through the approval-gated Robinhood ticket and keep records.</li><li>If the model holds cash or flips defensive, respect the risk reason — don’t override it with hope.</li></ul></div>';
      html+='<p class="core-info-meta">Research and education only — not investment, tax or legal advice. Past backtests do not predict future results.</p>';
    }
    if(body) body.innerHTML=html;
    if(i===3) renderWalkTickets();
    var back=document.getElementById('core-walk-back'); var next=document.getElementById('core-walk-next'); var stepTxt=document.getElementById('core-walk-step');
    if(back) back.disabled=(i===0);
    if(next) next.textContent=(i===WALK_LABELS.length-1?'Finish ✓':'Next →');
    if(stepTxt) stepTxt.textContent=(i+1)+' of '+WALK_LABELS.length+' · '+WALK_LABELS[i];
  }
})();
</script>
</body></html>"#);
    html
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn core_page_renders_strategies_and_disclaimer() {
        let data = json!({
            "ok": true,
            "as_of_date": "2026-12-30",
            "market_regime": {"risk_on": true, "trend_pct": 2.1, "mom3_pct": 1.0, "mom6_pct": 5.0},
            "strategies": [{
                "id": "multi_factor",
                "name": "Multi-Factor Rotation",
                "badge": "SYSTEMATIC · MONTHLY",
                "description": "test desc",
                "methodology": "test method",
                "rebalance": "Monthly (21 trading days)",
                "regime": {"label": "3 selected", "note": "Current picks: SPY", "risk_on": true},
                "universe": [{"symbol":"SPY","name":"S&P 500 ETF","class":"US large cap","mom3_pct":1.0,"mom6_pct":5.0,"trend_pct":2.0,"vol_pct":10.0,"score_100":80.0,"eligible":true,"selected":true,"weight_pct":60.0}],
                "allocation": [{"symbol":"SPY","name":"S&P 500 ETF","weight_pct":60.0,"price":500.0,"price_date":"2026-12-30"},{"symbol":"CASH","name":"Cash / T-bill reserve","weight_pct":40.0,"price":null,"price_date":null}],
                "info": {"what":"what text","how":["how one","how two"],"use":["use one"],"risks":["risk one"]},
                "metrics": {"cagr_pct": 8.0,"total_return_pct": 20.0,"volatility_pct": 11.0,"sharpe": 0.7,"max_drawdown_pct": -9.0,"start_date":"2023-01-01","end_date":"2026-12-30","trading_days":1000,"rebalances":30,"avg_turnover_pct":25.0},
                "benchmark": {"cagr_pct": 10.0,"total_return_pct": 25.0,"volatility_pct": 15.0,"sharpe": 0.6,"max_drawdown_pct": -12.0}
            }],
            "errors": []
        });
        let html = render(&data, true, None);
        assert!(html.contains("Core <span>strategies</span>"));
        assert!(html.contains("Multi-Factor Rotation"));
        assert!(html.contains("Current target allocation"));
        assert!(html.contains("SPY"));
        assert!(html.contains("Research, not advice."));
        assert!(html.contains("no orders") || html.contains("No orders"));
        assert!(html.contains("id=\"busy-overlay\""));
        assert!(html.contains("class=\"core-info-btn\" onclick=\"openCoreInfo('multi_factor')\""));
        assert!(html.contains("id=\"core-info-modal\""));
        assert!(html.contains("what text"));
        assert!(html.contains("How it works"));
        assert!(html.contains("How to use it"));
        assert!(html.contains("Risks &amp; limitations"));
        assert!(html.contains("openCoreInfo"));
        assert!(html.contains("closeCoreInfo"));
        assert!(html.contains("class=\"core-walk-btn\""));
        assert!(html.contains("openCoreWalk('multi_factor')"));
        assert!(html.contains("Walk Me Through It"));
        assert!(html.contains("id=\"core-walk-modal\""));
        assert!(html.contains("id=\"core-walk-data\""));
        assert!(html.contains("openCoreWalk"));
        assert!(html.contains("walkSetAmount"));
        assert!(html.contains("renderWalkTickets"));
        assert!(html.contains("No ETF ticket to prefill"));
        assert!(html.contains("Keep it on track"));
    }
}
