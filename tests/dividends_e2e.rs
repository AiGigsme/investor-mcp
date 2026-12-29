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
        "{method} {path} HTTP/1.1\r\nHost: x\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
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
        assert!(!a["schedule_note"].as_str().unwrap().is_empty());
        assert!(a["error"].is_null(), "{t}: {}", a["error"]);
    }
    let jepq = accounts.iter().find(|a| a["ticker"] == "JEPQ").unwrap();
    assert_eq!(jepq["rank"], 7);
    assert_eq!(jepq["cadence"], "monthly");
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
