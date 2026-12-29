mod common;

use common::{bin_command, market_router, FakeServer};
use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::Stdio;
use tempfile::tempdir;

fn start_dashboard(env: &[(String, String)]) -> (std::process::Child, String) {
    let mut child = bin_command(env)
        .args(["dashboard", "--port", "0"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    out.read_line(&mut line).unwrap();
    let addr = line
        .trim()
        .rsplit("http://")
        .next()
        .unwrap()
        .trim_end_matches('/')
        .to_string();
    (child, addr)
}

fn send(addr: &str, method: &str, path: &str, body: &str) -> (u16, String) {
    let mut s = TcpStream::connect(addr).unwrap();
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    s.write_all(req.as_bytes()).unwrap();
    let mut r = String::new();
    s.read_to_string(&mut r).unwrap();
    let (h, b) = r.split_once("\r\n\r\n").unwrap();
    let code = h
        .split_whitespace()
        .nth(1)
        .and_then(|x| x.parse::<u16>().ok())
        .unwrap_or(0);
    (code, b.to_string())
}

#[test]
fn dividend_bank_top20_tracker_holdings_settings_simulator_and_restrictions() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let env = fake.env(dir.path());
    let (mut child, addr) = start_dashboard(&env);

    // Page + nav have the new tab and controls.
    let (code, page) = send(&addr, "GET", "/dividends", "");
    assert_eq!(code, 200);
    for needle in [
        "Dividend <span>Bank</span>",
        "id=\"db-accounts\"",
        "id=\"db-sim-form\"",
        "id=\"db-settings-form\"",
        "id=\"db-calendar\"",
        "Top 20 dividend accounts",
        "id=\"busy-overlay\"",
        "id=\"busy-text\"",
        "href=\"/dividends\"",
    ] {
        assert!(page.contains(needle), "page missing {needle}");
    }
    let (code, home) = send(&addr, "GET", "/", "");
    assert_eq!(code, 200);
    assert!(home.contains("href=\"/dividends\""));
    assert!(home.contains(">Dividend Bank<"));

    // Top 20 live dividend data.
    let (code, body) = send(&addr, "GET", "/api/dividends", "");
    assert_eq!(code, 200, "{body}");
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["ok"], true);
    let accounts = v["accounts"].as_array().unwrap();
    assert_eq!(accounts.len(), 20);
    let mut seen = std::collections::HashSet::new();
    for (i, a) in accounts.iter().enumerate() {
        assert_eq!(a["rank"].as_u64().unwrap(), (i + 1) as u64);
        let t = a["ticker"].as_str().unwrap();
        assert!(seen.insert(t.to_string()), "duplicate ticker {t}");
        assert!(!a["name"].as_str().unwrap().is_empty());
        assert!(!a["kind"].as_str().unwrap().is_empty());
        assert!(!a["category"].as_str().unwrap().is_empty());
        assert!(["monthly", "quarterly"].contains(&a["cadence"].as_str().unwrap()));
        assert!(a["ttm_dividend"].as_f64().unwrap() > 0.0, "{t}");
        assert!(a["trailing_yield_pct"].as_f64().unwrap() > 0.0, "{t}");
        assert!(a["income_per_1000"].as_f64().unwrap() > 0.0, "{t}");
        assert!(a["payout_months"].as_array().unwrap().len() >= 4, "{t}");
        assert!(!a["payout_month_labels"].as_array().unwrap().is_empty());
        assert!(a.get("last_ex_date").is_some());
        assert!(a.get("next_expected_month").is_some());
        assert!(!a["restrictions"].as_array().unwrap().is_empty(), "{t}");
        assert!(!a["risk_note"].as_str().unwrap().is_empty());
        assert!(!a["tax_note"].as_str().unwrap().is_empty());
        assert!(!a["roc_risk"].as_str().unwrap().is_empty());
        assert!(!a["schedule_note"].as_str().unwrap().is_empty());
        assert!(["Healthy", "Watch", "Caution", "No data"]
            .contains(&a["lifecycle_stage"].as_str().unwrap()));
        assert!(["good", "warn", "bad", "off"].contains(&a["lifecycle_tone"].as_str().unwrap()));
        assert!(a["lifecycle_score"].as_f64().unwrap() >= 0.0);
        assert!(a["estimated_roc_pct"].as_f64().unwrap() >= 0.0);
        assert!(a["price_change_1y_pct"].is_number() && a["price_change_3y_pct"].is_number());
        assert!(a["error"].is_null(), "{t}: {}", a["error"]);
    }
    let jepq = accounts.iter().find(|a| a["ticker"] == "JEPQ").unwrap();
    assert_eq!(jepq["rank"], 7);
    assert_eq!(jepq["cadence"], "monthly");
    assert_eq!(jepq["roc_risk"], "Moderate–High");
    let qyld = accounts.iter().find(|a| a["ticker"] == "QYLD").unwrap();
    assert_eq!(qyld["roc_risk"], "High");
    // Fake QYLD price history trends down while distributions stay high:
    // the lifecycle proxy should flag caution and estimate ROC/erosion.
    assert_eq!(qyld["lifecycle_stage"], "Caution");
    assert_eq!(qyld["lifecycle_tone"], "bad");
    assert!(qyld["estimated_roc_pct"].as_f64().unwrap() > 50.0);
    assert!(qyld["price_change_1y_pct"].as_f64().unwrap() < 0.0);
    let schd = accounts.iter().find(|a| a["ticker"] == "SCHD").unwrap();
    assert_eq!(schd["cadence"], "quarterly");
    assert_eq!(schd["payout_months"].as_array().unwrap().len(), 4);
    let rules = v["restrictions"].as_array().unwrap();
    assert!(rules.len() >= 10);
    let rule_text = serde_json::to_string(rules).unwrap().to_lowercase();
    for needle in [
        "ex-dividend",
        "t+1",
        "wash-sale",
        "qualified",
        "return of capital",
    ] {
        assert!(rule_text.contains(needle), "restriction missing {needle}");
    }
    assert_eq!(v["state"]["drip"], true);
    assert!(v["state"]["holdings"].as_object().unwrap().is_empty());
    assert_eq!(v["bank"]["total_invested"], 0.0);
    assert_eq!(v["bank"]["projected_annual_income"], 0.0);

    // Add a holding in dollars; projections and owner-only state file.
    let (code, body) = send(
        &addr,
        "POST",
        "/api/dividends/holdings",
        r#"{"ticker":"JEPQ","amount":1000}"#,
    );
    assert_eq!(code, 200, "{body}");
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["state"]["holdings"]["JEPQ"], 1000.0);
    assert_eq!(v["bank"]["total_invested"], 1000.0);
    let annual = v["bank"]["projected_annual_income"].as_f64().unwrap();
    assert!(annual > 100.0, "JEPQ income: {annual}");
    assert_eq!(v["bank"]["holdings"].as_array().unwrap().len(), 1);
    assert_eq!(v["bank"]["monthly_calendar"].as_array().unwrap().len(), 12);
    let proj = v["bank"]["projection"].as_array().unwrap();
    assert_eq!(proj.len(), 3);
    assert_eq!(proj[0]["months"], 6);
    assert_eq!(proj[1]["months"], 12);
    assert_eq!(proj[2]["months"], 24);
    assert!(proj[0]["value"].as_f64().unwrap() > 1000.0);
    assert!(proj[0]["dividends_collected"].as_f64().unwrap() > 0.0);
    assert_eq!(proj[0]["drip"], true);
    let file = dir.path().join("dividend_bank.json");
    assert!(file.exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    // Validation errors are clean 400s.
    let (code, body) = send(
        &addr,
        "POST",
        "/api/dividends/holdings",
        r#"{"ticker":"BOGUS","amount":100}"#,
    );
    assert_eq!(code, 400);
    assert!(body.contains("unknown dividend account"), "{body}");
    let (code, body) = send(
        &addr,
        "POST",
        "/api/dividends/holdings",
        r#"{"ticker":"JEPQ","amount":-5}"#,
    );
    assert_eq!(code, 400);
    assert!(body.contains("amount"), "{body}");
    let (code, _) = send(&addr, "POST", "/api/dividends/holdings", "{not json");
    assert_eq!(code, 400);

    // Settings: monthly contribution + DRIP off.
    let (code, body) = send(
        &addr,
        "POST",
        "/api/dividends/settings",
        r#"{"monthly_contribution":100,"drip":false}"#,
    );
    assert_eq!(code, 200, "{body}");
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["state"]["monthly_contribution"], 100.0);
    assert_eq!(v["state"]["drip"], false);
    let p0 = &v["bank"]["projection"][0];
    assert_eq!(p0["drip"], false);
    assert!(p0["contributed"].as_f64().unwrap() >= 1500.0);
    assert!(p0["dividends_collected"].as_f64().unwrap() > 0.0);
    // Persisted across a fresh read.
    let (_, body) = send(&addr, "GET", "/api/dividends", "");
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["state"]["monthly_contribution"], 100.0);
    assert_eq!(v["state"]["drip"], false);
    assert_eq!(v["state"]["holdings"]["JEPQ"], 1000.0);

    // Starter simulator: $3,000 equally across 3 tickers, no saved-state change.
    let before_state = serde_json::to_string(&v["state"]["holdings"]).unwrap();
    let (code, body) = send(
        &addr,
        "POST",
        "/api/dividends/simulate",
        r#"{"amount":3000,"tickers":["SCHD","JEPQ","O"],"monthly_contribution":0,"drip":true}"#,
    );
    assert_eq!(code, 200, "{body}");
    let sim: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(sim["ok"], true);
    assert_eq!(sim["amount"], 3000.0);
    assert_eq!(sim["allocation_each"], 1000.0);
    assert_eq!(sim["tickers"].as_array().unwrap().len(), 3);
    assert!(sim["annual_income_now"].as_f64().unwrap() > 100.0);
    assert_eq!(sim["holdings"].as_array().unwrap().len(), 3);
    assert_eq!(sim["monthly_calendar"].as_array().unwrap().len(), 12);
    let sp = sim["projection"].as_array().unwrap();
    assert_eq!(sp.len(), 3);
    assert_eq!(sp[0]["months"], 6);
    assert!(sp[0]["value"].as_f64().unwrap() > 3000.0);
    assert!(sp[0]["dividends_collected"].as_f64().unwrap() > 0.0);
    // Saved state untouched by simulation.
    let (_, body) = send(&addr, "GET", "/api/dividends", "");
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(
        serde_json::to_string(&v["state"]["holdings"]).unwrap(),
        before_state
    );
    // Invalid simulations.
    let (code, body) = send(
        &addr,
        "POST",
        "/api/dividends/simulate",
        r#"{"amount":3000,"tickers":[]}"#,
    );
    assert_eq!(code, 400);
    assert!(body.contains("choose at least one"), "{body}");
    let (code, body) = send(
        &addr,
        "POST",
        "/api/dividends/simulate",
        r#"{"amount":3000,"tickers":["NOPE"]}"#,
    );
    assert_eq!(code, 400);
    assert!(body.contains("unknown dividend account"), "{body}");
    let (code, body) = send(
        &addr,
        "POST",
        "/api/dividends/simulate",
        r#"{"amount":0,"tickers":["JEPQ"]}"#,
    );
    assert_eq!(code, 400);
    assert!(body.contains("greater than 0"), "{body}");

    // Remove holding with amount 0.
    let (code, body) = send(
        &addr,
        "POST",
        "/api/dividends/holdings",
        r#"{"ticker":"JEPQ","amount":0}"#,
    );
    assert_eq!(code, 200, "{body}");
    let v: Value = serde_json::from_str(&body).unwrap();
    assert!(v["state"]["holdings"].as_object().unwrap().is_empty());
    assert_eq!(v["bank"]["total_invested"], 0.0);

    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn dividend_bank_prefills_robinhood_positions_and_protects_synced_holdings() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let env = fake.env(dir.path());
    // Pre-seed fake Robinhood OAuth tokens so the dashboard's read-only MCP
    // position tools work without launching a browser.
    std::fs::write(
        dir.path().join("site_tokens.json"),
        serde_json::json!({
            "robinhood": {
                "access_token": "test-access-token",
                "refresh_token": "test-refresh-token",
                "expires_at": 9_999_999_999u64,
                "token_endpoint": format!("{}/oauth2/token", fake.base),
                "client_id": "test-client-id",
                "resource": format!("{}/mcp/trading", fake.base)
            }
        })
        .to_string(),
    )
    .unwrap();
    let (mut child, addr) = start_dashboard(&env);

    let (code, body) = send(&addr, "GET", "/api/dividends", "");
    assert_eq!(code, 200, "{body}");
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["robinhood"]["signed_in"], true, "{v:#}");
    let rb = &v["robinhood"]["holdings"]["QYLD"];
    assert_eq!(rb["ticker"], "QYLD");
    assert!((rb["shares"].as_f64().unwrap() - 184.021071).abs() < 1e-6);
    assert!((rb["average_buy_price"].as_f64().unwrap() - 17.09).abs() < 0.001);
    assert!(rb["account_label"].as_str().unwrap().contains("MCP"));
    assert!(
        (rb["market_value"].as_f64().unwrap() - 3144.0).abs() < 0.6,
        "market value: {}",
        rb["market_value"]
    );

    // The bank totals include the automatically synced position; the saved
    // manual state stays separate/empty until the user adds another account.
    let total = v["bank"]["total_invested"].as_f64().unwrap();
    assert!((total - 3144.0).abs() < 0.6, "total: {total}");
    let held = v["bank"]["holdings"].as_array().unwrap();
    assert_eq!(held.len(), 1);
    assert_eq!(held[0]["ticker"], "QYLD");
    assert_eq!(held[0]["source"], "robinhood");
    assert!((held[0]["shares"].as_f64().unwrap() - 184.021071).abs() < 1e-6);
    assert!(held[0]["annual_income"].as_f64().unwrap() > 300.0);
    let dp = &held[0]["drip_projection"];
    assert_eq!(dp["drip"], true);
    assert!((dp["shares_now"].as_f64().unwrap() - 184.021071).abs() < 1e-5);
    assert!(
        dp["shares_after_12m"].as_f64().unwrap() > dp["shares_now"].as_f64().unwrap(),
        "{dp:#}"
    );
    assert!(dp["monthly_share_growth_avg_12m"].as_f64().unwrap() > 0.0);
    assert_eq!(dp["months"].as_array().unwrap().len(), 3);
    assert_eq!(dp["months"][1]["months"], 12);
    assert!(
        dp["annual_income_after_12m"].as_f64().unwrap()
            > held[0]["annual_income"].as_f64().unwrap()
    );
    assert!(v["state"]["holdings"].as_object().unwrap().is_empty());

    // Manual edits to a synced ticker are refused clearly.
    let (code, body) = send(
        &addr,
        "POST",
        "/api/dividends/holdings",
        r#"{"ticker":"QYLD","amount":500}"#,
    );
    assert_eq!(code, 400, "{body}");
    assert!(body.contains("synced automatically"), "{body}");

    // A manual account not held in Robinhood can still be tracked alongside.
    let (code, body) = send(
        &addr,
        "POST",
        "/api/dividends/holdings",
        r#"{"ticker":"SCHD","amount":500}"#,
    );
    assert_eq!(code, 200, "{body}");
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["state"]["holdings"]["SCHD"], 500.0);
    let total = v["bank"]["total_invested"].as_f64().unwrap();
    assert!((total - 3644.0).abs() < 0.7, "total: {total}");
    let hs = v["bank"]["holdings"].as_array().unwrap();
    let q = hs.iter().find(|h| h["ticker"] == "QYLD").unwrap();
    let s = hs.iter().find(|h| h["ticker"] == "SCHD").unwrap();
    assert_eq!(q["source"], "robinhood");
    assert_eq!(s["source"], "manual");
    assert_eq!(s["drip_projection"]["drip"], true);
    assert!(s["drip_projection"]["shares_after_12m"].as_f64().unwrap() > 0.0);
    assert_eq!(v["robinhood"]["holdings"]["QYLD"]["shares"], q["shares"]);

    // Simulator still doesn't mutate manual state or synced data.
    let (code, body) = send(
        &addr,
        "POST",
        "/api/dividends/simulate",
        r#"{"amount":3000,"tickers":["QYLD","SCHD"],"drip":true}"#,
    );
    assert_eq!(code, 200, "{body}");
    let sim: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(sim["allocation_each"], 1500.0);
    assert!(sim["annual_income_now"].as_f64().unwrap() > 100.0);
    let (_, body) = send(&addr, "GET", "/api/dividends", "");
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["state"]["holdings"]["SCHD"], 500.0);
    assert!(v["state"]["holdings"].get("QYLD").is_none());

    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn dividend_bank_manual_holdings_accept_exact_shares_or_dollars() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let env = fake.env(dir.path());
    let (mut child, addr) = start_dashboard(&env);

    let (code, page) = send(&addr, "GET", "/dividends", "");
    assert_eq!(code, 200);
    assert!(page.contains("Shares owned"));
    assert!(page.contains("db-unit"));
    assert!(page.contains("Dollars ($)"));

    // Enter exact shares (as shown by a broker) instead of a dollar amount.
    let (code, body) = send(
        &addr,
        "POST",
        "/api/dividends/holdings",
        r#"{"ticker":"JEPQ","shares":6931.51641}"#,
    );
    assert_eq!(code, 200, "{body}");
    let v: Value = serde_json::from_str(&body).unwrap();
    assert!((v["state"]["shares"]["JEPQ"].as_f64().unwrap() - 6931.51641).abs() < 1e-6);
    assert!(v["state"]["holdings"].as_object().unwrap().is_empty());
    let h = &v["bank"]["holdings"][0];
    assert_eq!(h["ticker"], "JEPQ");
    assert!((h["shares_now"].as_f64().unwrap() - 6931.51641).abs() < 1e-4);
    // Fake JEPQ reference price is $55: dollar value = shares * price.
    assert!((h["amount_invested"].as_f64().unwrap() - 6931.51641 * 55.0).abs() < 2.0);
    assert!((h["drip_projection"]["shares_now"].as_f64().unwrap() - 6931.51641).abs() < 1e-4);
    assert!(h["drip_projection"]["shares_after_12m"].as_f64().unwrap() > 6931.51641);

    // Switching to dollars clears the share entry; shares are derived from price.
    let (code, body) = send(
        &addr,
        "POST",
        "/api/dividends/holdings",
        r#"{"ticker":"JEPQ","amount":1000}"#,
    );
    assert_eq!(code, 200, "{body}");
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["state"]["holdings"]["JEPQ"], 1000.0);
    assert!(v["state"]["shares"].get("JEPQ").is_none());
    let h = &v["bank"]["holdings"][0];
    assert!((h["shares_now"].as_f64().unwrap() - 1000.0 / 55.0).abs() < 0.01);

    // Ambiguous / invalid payloads are rejected cleanly.
    let (code, body) = send(
        &addr,
        "POST",
        "/api/dividends/holdings",
        r#"{"ticker":"JEPQ","shares":10,"amount":100}"#,
    );
    assert_eq!(code, 400);
    assert!(body.contains("either `shares` or `amount`"), "{body}");
    let (code, body) = send(
        &addr,
        "POST",
        "/api/dividends/holdings",
        r#"{"ticker":"JEPQ","shares":-1}"#,
    );
    assert_eq!(code, 400);
    assert!(body.contains("`shares`"), "{body}");
    let (code, body) = send(
        &addr,
        "POST",
        "/api/dividends/holdings",
        r#"{"ticker":"JEPQ"}"#,
    );
    assert_eq!(code, 400);
    assert!(body.contains("provide `shares` or `amount`"), "{body}");

    // Zero shares removes the holding from both stores.
    let (code, body) = send(
        &addr,
        "POST",
        "/api/dividends/holdings",
        r#"{"ticker":"JEPQ","shares":0}"#,
    );
    assert_eq!(code, 200, "{body}");
    let v: Value = serde_json::from_str(&body).unwrap();
    assert!(v["state"]["holdings"].as_object().unwrap().is_empty());
    assert!(v["state"]["shares"].as_object().unwrap().is_empty());

    let _ = child.kill();
    let _ = child.wait();
}
