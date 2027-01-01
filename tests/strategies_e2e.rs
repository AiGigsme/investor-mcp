mod common;

use common::{bar_close, bin_command, market_router, run_bin, run_json, FakeServer};
use investor_mcp::util::{civil_from_days, date_add_days};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use tempfile::tempdir;

fn s<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("")
}

fn fake_date(i: i64) -> String {
    let (y, m, d) = civil_from_days(20_000 + i);
    format!("{y:04}-{m:02}-{d:02}")
}

fn req(id: u64, method: &str, params: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string()
}

fn call(id: u64, name: &str, args: Value) -> String {
    req(id, "tools/call", json!({"name": name, "arguments": args}))
}

fn http_req(addr: &str, method: &str, path: &str) -> (u16, String, String) {
    let mut stream = TcpStream::connect(addr).expect("connect dashboard");
    stream
        .set_read_timeout(Some(Duration::from_secs(60)))
        .unwrap();
    stream
        .set_write_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: 0\r\n\r\n"
    );
    stream.write_all(req.as_bytes()).unwrap();
    let mut buf = String::new();
    stream.read_to_string(&mut buf).unwrap();
    let (head, body) = buf.split_once("\r\n\r\n").unwrap_or(("", buf.as_str()));
    let status = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let ctype = head
        .lines()
        .find_map(|l| {
            let (k, v) = l.split_once(':')?;
            if k.eq_ignore_ascii_case("content-type") {
                Some(v.trim().to_string())
            } else {
                None
            }
        })
        .unwrap_or_default();
    (status, ctype, body.to_string())
}

// ---------- Daily Mover ----------

#[test]
fn daily_mover_cli_slate_schema_saved_files_and_ledger() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let env = fake.env(dir.path());

    let v = run_json(&["daily-mover", "--json"], &env, None);
    assert_eq!(v["strategy_id"], "daily_mover");
    assert_eq!(v["strategy_name"], "Daily Mover");
    assert_eq!(v["generated_now"], true);
    assert_eq!(v["slate"]["strategy_id"], "daily_mover");
    let session_date = s(&v, "session_date");
    assert_eq!(s(&v["slate"], "session_date"), session_date);
    assert!(!["Saturday", "Sunday"].contains(&s(&v["slate"], "session_weekday")));
    assert!(s(&v["slate"], "title").contains("Daily Mover"));

    // Same-session exit policy.
    assert_eq!(s(&v["slate"]["exit_policy"], "hard_time_stop_et"), "15:50");
    let plays = v["slate"]["plays"].as_array().expect("plays");
    assert!(
        !plays.is_empty(),
        "expected Daily Mover plays from fixtures"
    );
    assert!(plays.len() <= 7);
    let etfs = ["SPY", "QQQ", "IWM", "DIA", "GLD", "TLT", "XLK", "XLE"];
    let mut seen = HashSet::new();
    let mut last_slot = 0usize;
    for (i, p) in plays.iter().enumerate() {
        let sym = s(p, "symbol");
        assert!(seen.insert(sym.to_string()), "duplicate symbol {sym}");
        assert!(
            !etfs.contains(&sym),
            "ETFs should not appear in Daily Mover: {sym}"
        );
        assert_eq!(p["rank"], (i + 1) as u64);
        assert_eq!(s(p, "id"), format!("{session_date}-{:02}", i + 1));
        assert_eq!(s(p, "direction"), "LONG");
        assert_eq!(s(p, "asset_type"), "STOCK");
        let style = s(p, "style");
        assert!(
            ["BREAKOUT_POP", "DIP_BUY", "RANGE_SCALP"].contains(&style),
            "unexpected style {style}"
        );
        let slot = s(p, "slot");
        let idx = match slot {
            "MORNING" => 0,
            "MIDDAY" => 1,
            "AFTERNOON" => 2,
            other => panic!("unexpected slot {other}"),
        };
        assert!(idx >= last_slot, "slots grouped morning→afternoon");
        last_slot = idx;
        // Same-session hard exit.
        assert_eq!(s(p, "exit_by"), session_date);
        assert_eq!(p["horizon_days"], 1);
        assert!(s(p, "hard_time_stop").contains("15:50"));
        // Levels.
        let entry = &p["entry"];
        let low = entry["low"].as_f64().unwrap();
        let high = entry["high"].as_f64().unwrap();
        let reference = entry["reference"].as_f64().unwrap();
        let stop = p["stop"].as_f64().unwrap();
        let t1 = p["target_1"].as_f64().unwrap();
        let t2 = p["target_2"].as_f64().unwrap();
        assert!(low < high && low > 0.0);
        assert!(
            stop < low,
            "stop {stop} must sit below entry zone {low}-{high}"
        );
        assert!(reference > stop);
        assert!(
            t1 > reference && t2 > t1,
            "targets must be ordered above reference"
        );
        let rr1 = p["reward_risk_t1"].as_f64().unwrap();
        assert!(rr1 > 1.0, "reward/risk should be sensible, got {rr1}");
        // Mover metrics present for the shadow tracker.
        let mm = &p["mover_metrics"];
        assert!(mm["avg_daily_range_usd_20d"].as_f64().unwrap() >= 1.0);
        assert!(mm["days_over_1usd_20d"].as_i64().unwrap() >= 7);
        assert!(mm["avg_dollar_volume_20d"].as_f64().unwrap() >= 20_000_000.0);
        // One whole-share size, inside both the risk and position limits.
        let size = &p["sizing_example"];
        let shares = size["shares"].as_f64().unwrap();
        assert_eq!(shares.fract(), 0.0);
        assert!(shares * p["risk_per_share"].as_f64().unwrap() <= 100.5);
        assert!(size["position_value"].as_f64().unwrap() <= 2_500.0);
        assert_eq!(p["account_fit"]["suggested_shares"], size["shares"]);
        assert!(!s(p, "thesis").is_empty());
        assert!(!s(p, "paper_hint").is_empty());
        assert!(p["management"]
            .as_array()
            .map(|a| !a.is_empty())
            .unwrap_or(false));
    }
    assert!(
        v["review"]["plays"]
            .as_array()
            .map(|a| a.len())
            .unwrap_or(0)
            == plays.len()
    );

    // Saved files and append-only shadow ledger.
    let json_path = s(&v["paths"], "json");
    let html_path = s(&v["paths"], "html");
    assert!(Path::new(json_path).exists());
    assert!(Path::new(html_path).exists());
    assert!(json_path.contains("strategies/daily_mover"));
    assert!(json_path.ends_with(&format!("{session_date}.json")));
    let html = std::fs::read_to_string(html_path).unwrap();
    assert!(html.contains("DAILY MOVER"));
    assert!(html.contains("Shadow performance"));
    assert!(html.contains("not investment advice"));
    let latest = Path::new(html_path).with_file_name("latest.html");
    assert!(latest.exists());

    let ledger = Path::new(json_path).with_file_name("ledger.jsonl");
    let text = std::fs::read_to_string(&ledger).expect("ledger exists");
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(lines.len(), plays.len());
    let first: Value = serde_json::from_str(lines[0]).unwrap();
    assert_eq!(s(&first, "strategy"), "daily_mover");
    assert_eq!(s(&first, "session_date"), session_date);
    assert_eq!(s(&first, "play_id"), s(&plays[0], "id"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&ledger).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "ledger must be owner-only");
    }

    // Saved slate is reused (not regenerated) on the next call.
    let v2 = run_json(&["daily-mover", "--json"], &env, None);
    assert_eq!(v2["generated_now"], false);
    assert_eq!(v2["slate"]["plays"], v["slate"]["plays"]);
    // Ledger not duplicated when the saved slate is reloaded.
    let text2 = std::fs::read_to_string(&ledger).unwrap();
    assert_eq!(
        text2.lines().filter(|l| !l.trim().is_empty()).count(),
        plays.len()
    );

    // --refresh regenerates.
    let v3 = run_json(&["daily-mover", "--json", "--refresh"], &env, None);
    assert_eq!(v3["generated_now"], true);
    // Still no duplicate ledger records for the same session_date + play id.
    let text3 = std::fs::read_to_string(&ledger).unwrap();
    assert_eq!(
        text3.lines().filter(|l| !l.trim().is_empty()).count(),
        plays.len()
    );

    // Human-readable output.
    let (code, out, err) = run_bin(&["daily-mover"], &env, None);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("DAILY MOVER"));
    assert!(out.contains("15:50 ET"));
    assert!(out.contains("Shadow performance covers every generated play"));

    // Bad option -> exit code 2.
    let (code, _, err) = run_bin(&["daily-mover", "--nope"], &env, None);
    assert_eq!(code, 2);
    assert!(err.contains("unknown option"));
}

// ---------- Ride & Sell ----------

#[test]
fn ride_sell_cli_slate_schema_exit_rule_and_ledger() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let env = fake.env(dir.path());

    let v = run_json(&["ride-sell", "--json"], &env, None);
    assert_eq!(v["strategy_id"], "ride_sell");
    assert_eq!(v["strategy_name"], "Ride & Sell");
    assert_eq!(v["generated_now"], true);
    let session_date = s(&v, "session_date");
    let plays = v["slate"]["plays"].as_array().expect("plays");
    assert!(
        !plays.is_empty(),
        "expected Ride & Sell plays from fixtures"
    );
    assert!(plays.len() <= 7);
    assert_eq!(s(&v["slate"]["exit_policy"], "hard_time_stop_et"), "15:40");

    let mut seen = HashSet::new();
    for (i, p) in plays.iter().enumerate() {
        let sym = s(p, "symbol");
        assert!(seen.insert(sym.to_string()), "duplicate symbol {sym}");
        assert_eq!(p["rank"], (i + 1) as u64);
        assert_eq!(s(p, "id"), format!("{session_date}-{:02}", i + 1));
        assert_eq!(s(p, "direction"), "LONG");
        assert_eq!(s(p, "style"), "EARNINGS_RUNUP");
        let entry = &p["entry"];
        assert_eq!(s(entry, "type"), "BUY_LIMIT");
        let low = entry["low"].as_f64().unwrap();
        let high = entry["high"].as_f64().unwrap();
        let reference = entry["reference"].as_f64().unwrap();
        let stop = p["stop"].as_f64().unwrap();
        let t1 = p["target_1"].as_f64().unwrap();
        let t2 = p["target_2"].as_f64().unwrap();
        assert!(low < high && low > 0.0);
        assert!(stop < low);
        assert!(t1 > reference && t2 > t1);

        let e = &p["earnings"];
        let edate = s(e, "earnings_date");
        let timing = s(e, "timing");
        assert!(edate.len() == 10);
        assert!(["BMO", "AMC", "UNKNOWN"].contains(&timing));
        let days = e["days_to_earnings"].as_i64().unwrap();
        assert!(
            (2..=21).contains(&days),
            "earnings must be 2-21 days out, got {days} for {sym}"
        );
        // Exit rule: AMC allows earnings-day close; BMO/UNKNOWN require the
        // previous trading weekday. Always strictly after the entry session.
        let exit_by = s(p, "exit_by");
        assert_eq!(exit_by, s(e, "sell_by_session"));
        assert!(exit_by > session_date);
        if timing == "AMC" && matches!(investor_mcp::util::date_weekday(edate), Some(1..=5)) {
            assert_eq!(exit_by, edate);
        } else {
            assert!(exit_by < edate, "must exit before {edate}");
        }
        let expected_horizon = investor_mcp::util::days_between(session_date, exit_by)
            .unwrap()
            .max(1);
        assert_eq!(p["horizon_days"].as_i64().unwrap(), expected_horizon);
        assert!(expected_horizon <= days);
        assert!(s(p, "hard_time_stop").contains("15:40"));
        assert!(s(p, "hard_time_stop").contains("Do not hold through"));
        // Management plan has a pre-event exit step and a no-hold warning.
        let mgmt = p["management"].as_array().unwrap();
        assert!(mgmt.len() >= 4);
        let mgmt_text = serde_json::to_string(mgmt).unwrap();
        assert!(mgmt_text.contains("15:40 ET"));
        assert!(mgmt_text.contains("earnings"));
        // Conviction factors carry earnings and pre-run-up diagnostics.
        let cf = &p["conviction_factors"];
        assert_eq!(cf["days_to_earnings"].as_i64().unwrap(), days);
        assert!(cf["days_up_last_10"].as_i64().unwrap() >= 4);
        assert!(cf["pre_runup_10d_pct"].is_number());
        assert!(!s(p, "paper_hint").is_empty());
        assert!(s(p, "paper_hint").contains("ride-sell"));
    }

    let json_path = s(&v["paths"], "json");
    let html_path = s(&v["paths"], "html");
    assert!(Path::new(json_path).exists());
    assert!(Path::new(html_path).exists());
    assert!(json_path.contains("strategies/ride_sell"));
    let html = std::fs::read_to_string(html_path).unwrap();
    assert!(html.contains("RIDE &amp; SELL") || html.contains("RIDE & SELL"));
    assert!(html.contains("Shadow performance"));
    let ledger = Path::new(json_path).with_file_name("ledger.jsonl");
    let text = std::fs::read_to_string(&ledger).expect("ledger exists");
    assert_eq!(
        text.lines().filter(|l| !l.trim().is_empty()).count(),
        plays.len()
    );

    // Reuse saved slate.
    let v2 = run_json(&["ride-sell", "--json"], &env, None);
    assert_eq!(v2["generated_now"], false);
    let (code, out, err) = run_bin(&["ride-sell"], &env, None);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("RIDE & SELL"));
    assert!(out.contains("Earnings:"));
    assert!(out.contains("15:40 ET"));
}

// ---------- Smalls ----------

#[test]
fn smalls_cli_slate_risk_caps_schema_and_ledger() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let env = fake.env(dir.path());

    let v = run_json(&["smalls", "--json"], &env, None);
    assert_eq!(v["strategy_id"], "smalls");
    assert_eq!(v["strategy_name"], "Smalls");
    assert_eq!(v["generated_now"], true);
    let session_date = s(&v, "session_date");
    let sl = &v["slate"];
    assert_eq!(sl["strategy_id"], "smalls");
    assert_eq!(sl["exit_policy"]["hard_time_stop_et"], "15:50");
    assert_eq!(sl["exit_policy"]["max_risk_usd_per_play"], 50.0);
    assert_eq!(sl["exit_policy"]["max_position_usd_per_play"], 100.0);
    assert_eq!(sl["universe"]["account"]["max_risk_usd"], 50.0);
    assert_eq!(sl["universe"]["account"]["max_position_usd"], 100.0);
    assert_eq!(sl["universe"]["criteria"]["min_price"], 1.0);
    assert_eq!(sl["universe"]["criteria"]["max_price"], 5.0);
    let plays = sl["plays"].as_array().expect("plays");
    assert!(!plays.is_empty(), "expected Smalls plays from fixtures");
    assert!(plays.len() <= 5);
    let mut seen = HashSet::new();
    for (i, p) in plays.iter().enumerate() {
        let sym = s(p, "symbol");
        assert!(seen.insert(sym.to_string()), "duplicate symbol {sym}");
        assert_eq!(p["rank"], (i + 1) as u64);
        assert_eq!(s(p, "id"), format!("{session_date}-{:02}", i + 1));
        assert_eq!(s(p, "asset_type"), "STOCK");
        assert_eq!(s(p, "direction"), "LONG");
        let style = s(p, "style");
        assert!(
            ["DIP_BUY", "BREAKOUT_POP", "RANGE_SCALP"].contains(&style),
            "unexpected style {style}"
        );
        let price = p["snapshot"]["price"].as_f64().unwrap();
        assert!(
            (1.0..=5.0).contains(&price),
            "smalls must be $1–$5: {sym} ${price}"
        );
        let entry = &p["entry"];
        let low = entry["low"].as_f64().unwrap();
        let high = entry["high"].as_f64().unwrap();
        let reference = entry["reference"].as_f64().unwrap();
        let stop = p["stop"].as_f64().unwrap();
        let t1 = p["target_1"].as_f64().unwrap();
        let t2 = p["target_2"].as_f64().unwrap();
        assert!(low > 0.0 && low < high, "{sym}: {low}/{high}");
        assert!(stop < low, "{sym}: stop {stop} vs low {low}");
        assert!(reference > stop);
        assert!(t1 > reference && t2 > t1, "{sym}: targets {t1}/{t2}");
        assert!(p["reward_risk_t1"].as_f64().unwrap() > 1.0);
        // Hard caps: <= $50 risk at the stop, <= $100 position value.
        let sizing = &p["sizing_example"];
        let shares = sizing["shares"].as_f64().unwrap();
        assert!(shares >= 1.0 && shares.fract() == 0.0, "{sym}: {shares}");
        assert!(
            sizing["risk_dollars"].as_f64().unwrap() <= 50.5,
            "{sym}: {}",
            sizing["risk_dollars"]
        );
        assert!(
            sizing["position_value"].as_f64().unwrap() <= 100.5,
            "{sym}: {}",
            sizing["position_value"]
        );
        assert_eq!(sizing["risk_cap_usd"], 50.0);
        assert_eq!(sizing["position_cap_usd"], 100.0);
        assert_eq!(p["account_fit"]["suggested_shares"], sizing["shares"]);
        assert!(
            p["account_fit"]["position_pct_of_account"]
                .as_f64()
                .unwrap()
                <= 25.0
        );
        // 24-hour cycle: next session exit by 15:50 ET.
        let exit_by = s(p, "exit_by");
        assert!(
            exit_by > session_date,
            "{sym}: exit {exit_by} vs {session_date}"
        );
        assert!(exit_by == investor_mcp::util::next_trading_session(session_date).unwrap());
        assert_eq!(p["horizon_days"], 2);
        assert!(s(p, "hard_time_stop").contains("15:50 ET"));
        assert!(s(p, "hard_time_stop").contains("24-hour"));
        assert!(p["management"].as_array().unwrap().len() >= 3);
        assert!(
            p["smalls_metrics"]["avg_dollar_volume_20d"]
                .as_f64()
                .unwrap()
                >= 1_000_000.0
        );
        assert!(!s(p, "thesis").is_empty());
        assert!(s(p, "paper_hint").contains("smalls"));
    }

    // Files, ledger, shadow summary and reuse.
    let json_path = s(&v["paths"], "json");
    let html_path = s(&v["paths"], "html");
    assert!(Path::new(json_path).exists());
    assert!(Path::new(html_path).exists());
    assert!(json_path.contains("strategies/smalls"));
    let html = std::fs::read_to_string(html_path).unwrap();
    assert!(html.contains("SMALLS"));
    assert!(html.contains("Shadow performance"));
    let ledger = Path::new(json_path).with_file_name("ledger.jsonl");
    let ltext = std::fs::read_to_string(&ledger).expect("smalls ledger");
    assert_eq!(
        ltext.lines().filter(|l| !l.trim().is_empty()).count(),
        plays.len()
    );
    let sum = run_json(&["summary", "--json"], &env, None);
    let sm_st = sum["strategies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["id"] == "smalls")
        .unwrap();
    assert!(sm_st["metrics"]["plays_tracked"].as_i64().unwrap() >= plays.len() as i64);

    let v2 = run_json(&["smalls", "--json"], &env, None);
    assert_eq!(v2["generated_now"], false);
    let (code, out, err) = run_bin(&["smalls"], &env, None);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("SMALLS"));
}

// ---------- Mind Move ----------

#[test]
fn mind_move_falls_back_to_mind_map_and_uses_ai_picks_when_available() {
    // 1) No AI keys: the local knowledge-map mind fills the daily cycle.
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let env = fake.env(dir.path());
    let v = run_json(&["mind-move", "--json"], &env, None);
    assert_eq!(v["strategy_id"], "mind_move");
    assert_eq!(v["strategy_name"], "Mind Move");
    assert_eq!(v["generated_now"], true);
    let session_date = s(&v, "session_date");
    let sl = &v["slate"];
    assert_eq!(sl["strategy_id"], "mind_move");
    assert!(s(sl, "title").contains("Mind Move"));
    assert_eq!(sl["exit_policy"]["hard_time_stop_et"], "15:50");
    assert_eq!(sl["mind"]["fallback_used"], true);
    assert_eq!(sl["mind"]["providers_ok"], 0);
    assert!(
        sl["mind"]["summary"].as_str().unwrap().contains("mind map"),
        "mind: {}\nplays: {}",
        sl["mind"],
        sl["plays"]
    );
    let plays = sl["plays"].as_array().expect("plays");
    assert!(
        !plays.is_empty(),
        "mind-map fallback should produce ideas: {sl:#}"
    );
    assert!(plays.len() <= 3);
    let max_price = sl["universe"]["account"]["max_share_price"]
        .as_f64()
        .unwrap();
    let mut seen = HashSet::new();
    for (i, p) in plays.iter().enumerate() {
        let sym = s(p, "symbol");
        assert!(seen.insert(sym.to_string()), "duplicate {sym}");
        assert_eq!(p["rank"], (i + 1) as u64);
        assert_eq!(s(p, "id"), format!("{session_date}-{:02}", i + 1));
        assert_eq!(s(p, "direction"), "LONG");
        assert_eq!(s(&p["entry"], "type"), "BUY_LIMIT");
        assert_eq!(s(&p["pick"], "source"), "mind_fallback");
        assert_eq!(s(&p["pick"], "provider"), "mind-map");
        assert!(!s(&p["pick"], "why").is_empty());
        assert!(p["snapshot"]["price"].as_f64().unwrap() <= max_price);
        let entry = &p["entry"];
        assert!(entry["low"].as_f64().unwrap() < entry["high"].as_f64().unwrap());
        assert!(p["stop"].as_f64().unwrap() < entry["low"].as_f64().unwrap());
        assert!(p["target_1"].as_f64().unwrap() > entry["reference"].as_f64().unwrap());
        assert!(p["target_2"].as_f64().unwrap() > p["target_1"].as_f64().unwrap());
        assert_eq!(
            p["sizing_example"]["shares"],
            p["account_fit"]["suggested_shares"]
        );
        // Mind review is off in the base fixture env: visible, never GO.
        assert_eq!(s(&p["mind"], "verdict"), "ADJUST");
        assert_eq!(s(p, "grade"), "C");
        assert!(s(p, "hard_time_stop").contains("15:50 ET"));
        assert!(s(p, "paper_hint").contains("mind-move"));
        let exit_by = s(p, "exit_by");
        assert!(exit_by >= session_date);
    }
    let json_path = s(&v["paths"], "json");
    let html_path = s(&v["paths"], "html");
    assert!(Path::new(json_path).exists());
    assert!(Path::new(html_path).exists());
    assert!(json_path.contains("strategies/mind_move"));
    let html = std::fs::read_to_string(html_path).unwrap();
    assert!(html.contains("MIND MOVE"));
    assert!(html.contains("Shadow performance"));
    let ledger = Path::new(json_path).with_file_name("ledger.jsonl");
    let ltext = std::fs::read_to_string(&ledger).expect("mind move ledger");
    assert_eq!(
        ltext.lines().filter(|l| !l.trim().is_empty()).count(),
        plays.len()
    );
    let (code, out, err) = run_bin(&["mind-move"], &env, None);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("MIND MOVE"));
    // Saved slate is reused without paying again.
    let v2 = run_json(&["mind-move", "--json"], &env, None);
    assert_eq!(v2["generated_now"], false);

    // 2) With model keys: configured providers pick the stocks; mind review
    // (rules + own-history replay, AI check off) grades each pick.
    let fake2 = FakeServer::start(market_router());
    let dir2 = tempdir().unwrap();
    let mut env2 = common::model_env(&fake2, dir2.path());
    env2.retain(|(k, _)| k != "INVESTOR_TRADE_MIND" && k != "INVESTOR_TRADE_MIND_AI");
    env2.push(("INVESTOR_TRADE_MIND".into(), "on".into()));
    env2.push(("INVESTOR_TRADE_MIND_AI".into(), "0".into()));
    let v = run_json(&["mind-move", "--json", "--refresh"], &env2, None);
    let sl = &v["slate"];
    assert_eq!(sl["mind"]["fallback_used"], false);
    assert!(sl["mind"]["providers_ok"].as_u64().unwrap() >= 1);
    let providers = sl["mind"]["providers"].as_array().unwrap();
    assert!(providers
        .iter()
        .any(|p| p["ok"] == true && !p["picks"].as_array().unwrap().is_empty()));
    let plays = sl["plays"].as_array().unwrap();
    let symbols: Vec<&str> = plays.iter().map(|p| s(p, "symbol")).collect();
    assert!(
        symbols.contains(&"F") && symbols.contains(&"SOFI"),
        "{symbols:?}"
    );
    for p in plays {
        assert_eq!(s(&p["pick"], "source"), "ai");
        assert!(!s(&p["pick"], "provider").is_empty());
        assert!(s(&p["pick"], "why").contains("fixture AI pick"));
        let verdict = s(&p["mind"], "verdict");
        assert!(["GO", "ADJUST", "NO_GO"].contains(&verdict), "{verdict}");
        assert!(["A", "B", "C"].contains(&s(p, "grade")));
        assert!(p["mind"]["checks"].is_array());
        assert!(p["mind"]["evidence_text"].is_string());
    }
    assert!(sl["mind"]["summary"].as_str().unwrap().contains("AI model"));
    // No fake secrets ever appear in the slate or the error list.
    let text = serde_json::to_string(&v).unwrap();
    for secret in [
        "sk-test-xai-secret-0001",
        "pplx-test-secret-0002",
        "muse-test-secret-0003",
    ] {
        assert!(!text.contains(secret), "secret leaked: {secret}");
    }
    let sum = run_json(&["summary", "--json"], &env2, None);
    let mm_st = sum["strategies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["id"] == "mind_move")
        .unwrap();
    assert!(mm_st["metrics"]["plays_tracked"].as_i64().unwrap() >= plays.len() as i64);
}

// ---------- Summary & shadow performance ----------

fn write_seeded_past_slates(home: &Path) {
    // Fake bars span civil days 20_000..=20_259; use day 20_100 as a past session.
    let session = fake_date(100);
    let exit_by = date_add_days(&session, 60).unwrap();
    let c0 = bar_close("AAPL", 100);
    // Filled play: entry zone around the session bar; stop far below (never
    // touched), targets modestly above so the shadow closes in profit.
    let filled = json!({
        "id": format!("{session}-01"),
        "rank": 1,
        "symbol": "AAPL",
        "asset_type": "STOCK",
        "direction": "LONG",
        "style": "DIP_BUY",
        "slot": "MIDDAY",
        "timing": "11:00–14:00 ET",
        "conviction": 72.0,
        "grade": "B",
        "thesis": "seeded historical shadow play",
        "entry": {
            "type": "BUY_LIMIT",
            "low": c0 - 2.0,
            "high": c0 + 2.0,
            "trigger": null,
            "reference": c0
        },
        "stop": c0 - 10.0,
        "target_1": c0 + 0.5,
        "target_2": c0 + 4.0,
        "exit_by": exit_by,
        "horizon_days": 1
    });
    // No-entry play: buy-limit far below the market never fills.
    let no_entry = json!({
        "id": format!("{session}-02"),
        "rank": 2,
        "symbol": "MSFT",
        "asset_type": "STOCK",
        "direction": "LONG",
        "style": "DIP_BUY",
        "slot": "AFTERNOON",
        "timing": "14:00–15:45 ET",
        "conviction": 60.0,
        "grade": "C",
        "thesis": "seeded never-filled play",
        "entry": {
            "type": "BUY_LIMIT",
            "low": 1.0,
            "high": 2.0,
            "trigger": null,
            "reference": 1.5
        },
        "stop": 0.5,
        "target_1": 2.5,
        "target_2": 3.5,
        "exit_by": exit_by,
        "horizon_days": 1
    });
    let slate = json!({
        "kind": "investor-mcp/daily-mover",
        "strategy_id": "daily_mover",
        "strategy_name": "Daily Mover",
        "session_date": session,
        "session_weekday": "Monday",
        "generated_at": format!("{session}T13:00:00Z"),
        "generated_at_et": format!("{session} 08:00 ET"),
        "title": format!("Daily Mover · {session}"),
        "plays": [filled, no_entry]
    });
    let dm_dir = home.join("strategies/daily_mover");
    std::fs::create_dir_all(&dm_dir).unwrap();
    std::fs::write(
        dm_dir.join(format!("{session}.json")),
        serde_json::to_string_pretty(&slate).unwrap(),
    )
    .unwrap();

    // Legacy 7 Plays snapshot in playbooks/YYYY-MM-DD.json, backfilled into the
    // seven_plays ledger when summary runs.
    let legacy_dir = home.join("playbooks");
    std::fs::create_dir_all(&legacy_dir).unwrap();
    let legacy = json!({
        "session_date": session,
        "session_weekday": "Monday",
        "generated_at": format!("{session}T13:00:00Z"),
        "generated_at_et": format!("{session} 08:00 ET"),
        "plays": [{
            "id": format!("{session}-01"),
            "rank": 1,
            "symbol": "NVDA",
            "asset_type": "STOCK",
            "direction": "LONG",
            "style": "PULLBACK",
            "slot": "MORNING",
            "timing": "09:30–11:00 ET",
            "conviction": 66.0,
            "grade": "B",
            "thesis": "seeded legacy 7 Plays shadow play",
            "entry": {"type": "BUY_LIMIT", "low": 1.0, "high": 2.0, "trigger": null, "reference": 1.5},
            "stop": 0.5,
            "target_1": 2.5,
            "target_2": 3.5,
            "exit_by": exit_by,
            "horizon_days": 1
        }]
    });
    std::fs::write(
        legacy_dir.join(format!("{session}.json")),
        serde_json::to_string_pretty(&legacy).unwrap(),
    )
    .unwrap();
}

#[test]
fn summary_tracks_every_play_shadow_even_if_not_taken_and_dedupes() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let env = fake.env(dir.path());

    // Generate current slates for two strategies via CLI (future session ->
    // shadow status PENDING, but still recorded in the ledger).
    let dm = run_json(&["daily-mover", "--json"], &env, None);
    let rs = run_json(&["ride-sell", "--json"], &env, None);
    let dm_n = dm["slate"]["plays"].as_array().unwrap().len() as i64;
    let rs_n = rs["slate"]["plays"].as_array().unwrap().len() as i64;
    assert!(dm_n > 0 && rs_n > 0);

    write_seeded_past_slates(dir.path());

    let sum = run_json(&["summary", "--json"], &env, None);
    assert_eq!(sum["as_of_date"].as_str().unwrap().len(), 10);
    let strategies = sum["strategies"].as_array().unwrap();
    assert_eq!(strategies.len(), 6);
    let ids: Vec<&str> = strategies.iter().map(|x| s(x, "id")).collect();
    assert_eq!(
        ids,
        vec![
            "seven_plays",
            "daily_mover",
            "ride_sell",
            "smalls",
            "mind_move",
            "orchestrator"
        ]
    );
    for st in strategies {
        // Trade Intelligence only records ideas the user asks for, and the
        // two new tabs only record once their slate has been generated.
        let at_least = i64::from(matches!(
            s(st, "id"),
            "seven_plays" | "daily_mover" | "ride_sell"
        ));
        assert!(st["metrics"]["plays_tracked"].as_i64().unwrap() >= at_least);
        assert!(st["current_slate"].is_object());
        assert!(!s(st, "description").is_empty());
    }

    let dm_st = &strategies[1];
    let dm_m = &dm_st["metrics"];
    // Current session's dm_n plays (pending) + seeded filled + seeded no-entry.
    assert_eq!(dm_m["plays_tracked"].as_i64().unwrap(), dm_n + 2);
    assert!(dm_m["pending"].as_i64().unwrap() >= dm_n);
    assert_eq!(dm_m["no_entry"].as_i64().unwrap(), 1);
    assert!(dm_m["entered"].as_i64().unwrap() >= 1);
    assert!(dm_m["closed"].as_i64().unwrap() >= 1);
    // Filled seeded play closed in profit (stop never touched, targets above).
    assert!(dm_m["wins"].as_i64().unwrap() >= 1, "metrics: {dm_m}");
    assert!(dm_m["win_rate_pct"].as_f64().unwrap() > 0.0);
    assert!(dm_m["avg_r"].as_f64().unwrap() > 0.0);
    assert!(
        dm_m["hypothetical_account_pct_at_1pct_risk"]
            .as_f64()
            .unwrap()
            > 0.0
    );
    assert!(dm_m["hypothetical_usd_on_10k"].as_f64().unwrap() > 0.0);
    // Pending plays are excluded from closed stats; no_entry excluded from win rate.
    assert_eq!(dm_m["win_rate_pct"].as_f64().unwrap(), 100.0);
    let recent = dm_st["recent_plays"].as_array().unwrap();
    assert!(recent.iter().any(|r| s(r, "status") == "NO_ENTRY"));
    assert!(recent
        .iter()
        .any(|r| s(r, "status").starts_with("CLOSED_") && r["r_multiple"].as_f64().unwrap() > 0.0));

    // Legacy playbooks/ file was backfilled into the seven_plays ledger.
    let seven = &strategies[0];
    assert!(seven["metrics"]["plays_tracked"].as_i64().unwrap() >= 1);
    assert!(seven["metrics"]["no_entry"].as_i64().unwrap() >= 1);

    // Overall aggregates the strategies.
    let overall = &sum["overall"];
    let overall_tracked = overall["plays_tracked"].as_i64().unwrap();
    let sum_tracked: i64 = strategies
        .iter()
        .map(|x| x["metrics"]["plays_tracked"].as_i64().unwrap())
        .sum();
    assert_eq!(overall_tracked, sum_tracked);
    assert_eq!(sum["risk_model"]["risk_per_play_pct"], 1.0);

    // Static summary HTML is saved and links every strategy page.
    let summary_html = dir.path().join("strategies/summary.html");
    assert!(summary_html.exists());
    let html = std::fs::read_to_string(&summary_html).unwrap();
    assert!(html.contains("Strategy"));
    assert!(html.contains("performance"));
    assert!(html.contains("7 Plays"));
    assert!(html.contains("Daily Mover"));
    assert!(html.contains("Ride &amp; Sell"));
    assert!(html.contains("../playbooks/latest.html"));
    assert!(html.contains("daily_mover/latest.html"));
    assert!(html.contains("ride_sell/latest.html"));
    assert!(html.contains("Shadow"));
    assert!(html.contains("not investment advice"));

    // Calling summary again does not duplicate ledger records.
    let sum2 = run_json(&["summary", "--json"], &env, None);
    assert_eq!(sum2["overall"]["plays_tracked"], overall_tracked);
    let dm_ledger =
        std::fs::read_to_string(dir.path().join("strategies/daily_mover/ledger.jsonl")).unwrap();
    assert_eq!(
        dm_ledger.lines().filter(|l| !l.trim().is_empty()).count() as i64,
        dm_n + 2
    );

    // Text output.
    let (code, out, err) = run_bin(&["summary"], &env, None);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("STRATEGY SUMMARY"));
    assert!(out.contains("Daily Mover"));
    assert!(out.contains("Ride & Sell"));
    assert!(out.contains("Shadow performance only"));
    let (code, _, err) = run_bin(&["summary", "--nope"], &env, None);
    assert_eq!(code, 2);
    assert!(err.contains("unknown summary option"));
}

// ---------- MCP tools ----------

#[test]
fn mcp_strategy_tools_generate_and_summarize() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let env = fake.env(dir.path());
    let lines = vec![
        req(
            1,
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "0"}}),
        ),
        req(2, "tools/list", json!({})),
        call(3, "daily_mover_playbook", json!({"refresh": false})),
        call(4, "daily_mover_playbook", json!({"refresh": true})),
        call(5, "ride_sell_playbook", json!({})),
        call(6, "strategy_summary", json!({})),
        call(7, "daily_mover_playbook", json!({"refresh": "not-a-bool"})),
        call(8, "smalls_playbook", json!({})),
        call(9, "mind_move_playbook", json!({})),
    ];
    let stdout = lines.join("\n") + "\n";
    let (code, out, err) = run_bin(&["serve", "--quiet"], &env, Some(&stdout));
    assert_eq!(code, 0, "{err}");
    let by_id: std::collections::HashMap<u64, Value> = out
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .map(|v| (v["id"].as_u64().unwrap(), v))
        .collect();
    let names: Vec<&str> = by_id[&2]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    for n in [
        "daily_mover_playbook",
        "ride_sell_playbook",
        "smalls_playbook",
        "mind_move_playbook",
        "strategy_summary",
    ] {
        assert!(names.contains(&n), "missing MCP tool {n}");
    }
    assert_eq!(names.len(), 37);

    let dm = &by_id[&3]["result"]["structuredContent"];
    assert_eq!(by_id[&3]["result"]["isError"], false);
    assert_eq!(dm["strategy_id"], "daily_mover");
    assert_eq!(dm["generated_now"], true);
    assert!(!dm["slate"]["plays"].as_array().unwrap().is_empty());
    assert!(
        dm["performance"]["metrics"]["plays_tracked"]
            .as_i64()
            .unwrap()
            >= 1
    );
    // Refresh returns generated_now true; the saved slate itself is reused
    // only when refresh is false.
    let dm_refresh = &by_id[&4]["result"]["structuredContent"];
    assert_eq!(dm_refresh["generated_now"], true);

    let rs = &by_id[&5]["result"]["structuredContent"];
    assert_eq!(by_id[&5]["result"]["isError"], false);
    assert_eq!(rs["strategy_id"], "ride_sell");
    assert!(!rs["slate"]["plays"].as_array().unwrap().is_empty());
    assert_eq!(rs["performance"]["id"], "ride_sell");

    let sum = &by_id[&6]["result"]["structuredContent"];
    assert_eq!(by_id[&6]["result"]["isError"], false);
    assert_eq!(sum["strategies"].as_array().unwrap().len(), 6);
    assert!(sum["overall"]["plays_tracked"].as_i64().unwrap() >= 2);
    assert!(sum["summary_html"]
        .as_str()
        .unwrap()
        .ends_with("summary.html"));
    assert!(Path::new(sum["summary_html"].as_str().unwrap()).exists());

    assert_eq!(by_id[&7]["result"]["isError"], true);
    let sm = &by_id[&8]["result"]["structuredContent"];
    assert_eq!(by_id[&8]["result"]["isError"], false);
    assert_eq!(sm["strategy_id"], "smalls");
    assert!(!sm["slate"]["plays"].as_array().unwrap().is_empty());
    let mm = &by_id[&9]["result"]["structuredContent"];
    assert_eq!(by_id[&9]["result"]["isError"], false);
    assert_eq!(mm["strategy_id"], "mind_move");
    assert!(!mm["slate"]["plays"].as_array().unwrap().is_empty());
    assert_eq!(mm["slate"]["mind"]["fallback_used"], true);
    let _ = lines;
}

// ---------- Dashboard ----------

#[test]
fn dashboard_strategy_pages_nav_and_apis() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let env = fake.env(dir.path());
    let mut cmd = bin_command(&env);
    cmd.args(["dashboard", "--port", "0"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().expect("spawn dashboard");
    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);
    let mut url = String::new();
    for _ in 0..10 {
        let mut line = String::new();
        let n = reader.read_line(&mut line).expect("read dashboard stdout");
        assert!(n > 0, "dashboard exited before printing its URL");
        if let Some(u) = line.trim().strip_prefix("7 Plays dashboard: ") {
            url = u.to_string();
            break;
        }
    }
    assert!(url.starts_with("http://127.0.0.1:"), "unexpected URL {url}");
    let addr = url
        .trim_start_matches("http://")
        .trim_end_matches('/')
        .to_string();

    // 7 Plays page keeps the existing content and now has navigation.
    let (status, ctype, body) = http_req(&addr, "GET", "/");
    assert_eq!(status, 200);
    assert!(ctype.contains("text/html"));
    assert!(body.contains("Your <span>7 plays</span>"));
    assert_eq!(body.matches("data-play=").count(), 7);
    assert!(body.contains("href=\"/daily-mover\""));
    assert!(body.contains("href=\"/ride-sell\""));
    assert!(body.contains("href=\"/smalls\""));
    assert!(body.contains("href=\"/mind-move\""));
    assert!(body.contains("href=\"/summary\""));
    assert!(body.contains("Shadow performance"));
    assert!(body.contains("nav-active") || body.contains("class=\"active\""));

    // Daily Mover page.
    let (status, _, body) = http_req(&addr, "GET", "/daily-mover");
    assert_eq!(status, 200);
    assert!(body.contains("Daily <span>Mover</span>"));
    assert!(body.contains("15:50 ET"));
    assert!(body.contains("Shadow performance — Daily Mover"));
    assert!(body.contains("class=\"active\">Daily Mover"));
    assert!(body.contains("data-play="));

    // Ride & Sell page.
    let (status, _, body) = http_req(&addr, "GET", "/ride-sell");
    assert_eq!(status, 200);
    assert!(body.contains("Ride <span>&amp; Sell</span>"));
    assert!(body.contains("15:40 ET"));
    assert!(body.contains("Shadow performance — Ride &amp; Sell"));
    assert!(body.contains("class=\"active\">Ride &amp; Sell"));
    assert!(body.contains("data-play="));

    // Smalls page.
    let (status, _, body) = http_req(&addr, "GET", "/smalls");
    assert_eq!(status, 200);
    assert!(body.contains("Smalls") && body.contains("$50") && body.contains("$100"));
    assert!(body.contains("class=\"active\">Smalls"));
    assert!(body.contains("data-play="));

    // Mind Move page.
    let (status, _, body) = http_req(&addr, "GET", "/mind-move");
    assert_eq!(status, 200);
    assert!(body.contains("Mind") && body.contains("Move"));
    assert!(body.contains("class=\"active\">Mind Move"));
    assert!(body.contains("data-play="));

    // Strategy summary page.
    let (status, _, body) = http_req(&addr, "GET", "/summary");
    assert_eq!(status, 200);
    assert!(body.contains("Strategy <span>performance</span>"));
    assert!(body.contains("id=\"busy-overlay\""));
    assert!(body.contains("__busyShow"));
    assert!(body.contains("All strategies combined"));
    assert!(body.contains("Daily Mover"));
    assert!(body.contains("Ride &amp; Sell"));
    assert!(body.contains("Smalls"));
    assert!(body.contains("Mind Move"));
    assert!(body.contains("7 Plays"));
    assert!(body.contains("href=\"/daily-mover\""));
    assert!(body.contains("class=\"active\">Strategy Summary"));

    // JSON APIs.
    let (status, ctype, body) = http_req(&addr, "GET", "/api/daily-mover");
    assert_eq!(status, 200);
    assert!(ctype.contains("application/json"));
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["ok"], true);
    assert_eq!(v["strategy_id"], "daily_mover");
    assert!(!v["slate"]["plays"].as_array().unwrap().is_empty());
    assert!(v["review"]["plays"].is_array());
    assert!(v["performance"]["metrics"].is_object());

    let (status, _, body) = http_req(&addr, "GET", "/api/ride-sell");
    assert_eq!(status, 200);
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["ok"], true);
    assert_eq!(v["strategy_id"], "ride_sell");
    assert!(!v["slate"]["plays"].as_array().unwrap().is_empty());

    let (status, _, body) = http_req(&addr, "GET", "/api/smalls");
    assert_eq!(status, 200);
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["ok"], true);
    assert_eq!(v["strategy_id"], "smalls");
    assert!(!v["slate"]["plays"].as_array().unwrap().is_empty());
    assert!(v["performance"]["metrics"].is_object());

    let (status, _, body) = http_req(&addr, "GET", "/api/mind-move");
    assert_eq!(status, 200);
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["ok"], true);
    assert_eq!(v["strategy_id"], "mind_move");
    assert!(!v["slate"]["plays"].as_array().unwrap().is_empty());
    assert_eq!(v["slate"]["mind"]["fallback_used"], true);

    let (status, _, body) = http_req(&addr, "GET", "/api/summary");
    assert_eq!(status, 200);
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["strategies"].as_array().unwrap().len(), 6);
    assert!(v["overall"]["plays_tracked"].as_i64().unwrap() >= 2);

    // POST /refresh regenerates all five strategies.
    let (status, _, body) = http_req(&addr, "POST", "/refresh");
    assert_eq!(status, 200, "refresh body: {body}");
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["ok"], true);
    assert_eq!(v["plays"], 7);
    assert!(v["strategies"]["daily_mover"].as_i64().unwrap() >= 1);
    assert!(v["strategies"]["ride_sell"].as_i64().unwrap() >= 1);
    assert!(v["strategies"]["smalls"].as_i64().unwrap() >= 1);
    assert!(v["strategies"]["mind_move"].as_i64().unwrap() >= 1);

    // Unknown route still 404.
    let (status, _, _) = http_req(&addr, "GET", "/nope");
    assert_eq!(status, 404);

    let _ = child.kill();
    let _ = child.wait();
}

// ---------- Robinhood MCP connection panel ----------

#[test]
fn dashboard_robinhood_connect_panel_and_api() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let env = fake.env(dir.path());
    let mut cmd = bin_command(&env);
    cmd.args(["dashboard", "--port", "0"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().expect("spawn dashboard");
    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);
    let mut url = String::new();
    for _ in 0..10 {
        let mut line = String::new();
        let n = reader.read_line(&mut line).expect("read dashboard stdout");
        assert!(n > 0, "dashboard exited before printing its URL");
        if let Some(u) = line.trim().strip_prefix("7 Plays dashboard: ") {
            url = u.to_string();
            break;
        }
    }
    let addr = url
        .trim_start_matches("http://")
        .trim_end_matches('/')
        .to_string();

    // Page has the visible Robinhood button + modal on every strategy page.
    for path in ["/", "/daily-mover", "/ride-sell"] {
        let (status, _, body) = http_req(&addr, "GET", path);
        assert_eq!(status, 200, "GET {path}");
        assert!(
            body.contains("id=\"robinhood-btn\""),
            "{path} missing Robinhood button"
        );
        assert!(
            body.contains("Connect Robinhood"),
            "{path} missing button label"
        );
        assert!(
            body.contains("id=\"robinhood-modal\""),
            "{path} missing modal"
        );
        assert!(
            body.contains("Official Trading MCP"),
            "{path} missing Trading MCP copy"
        );
        assert!(body.contains("/api/robinhood"), "{path} missing API call");
    }
    // Static summary page stays script-free of the modal.
    let (status, _, body) = http_req(&addr, "GET", "/summary");
    assert_eq!(status, 200);
    assert!(!body.contains("robinhood-modal"));

    // API returns probe + setup instructions, without needing any Robinhood login.
    let (status, ctype, body) = http_req(&addr, "GET", "/api/robinhood");
    assert_eq!(status, 200);
    assert!(ctype.contains("application/json"));
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["ok"], true);
    assert_eq!(v["public_market_data"]["active"], true);
    assert_eq!(v["public_market_data"]["login_required"], false);
    let off = &v["official_trading_mcp"];
    assert_eq!(off["probe_ok"], true, "probe failed: {body}");
    assert_eq!(off["reachable"], true);
    assert_eq!(off["http_status"], 401);
    assert_eq!(off["auth_required"], true);
    assert_eq!(off["signed_in_here"], false);
    let endpoint = off["endpoint"].as_str().unwrap();
    assert!(endpoint.ends_with("/mcp/trading"), "{endpoint}");
    assert!(off["oauth"]["authorization_server"].is_object());
    assert!(off["official_docs"].as_array().unwrap().len() >= 2);

    let steps = v["steps"].as_array().unwrap();
    assert!(steps.len() >= 4);
    let steps_txt = serde_json::to_string(steps).unwrap();
    assert!(steps_txt.contains("Sign in right here"));
    assert!(steps_txt.contains("read-only"));
    assert!(v["safety"].as_array().unwrap().len() >= 3);
    assert!(v["safety"].to_string().contains("never asks for or sees"));

    let cl = &v["client_config"]["claude_code"];
    let add_inv = cl["add_investor"].as_str().unwrap();
    assert!(
        add_inv.starts_with("claude mcp add investor -- "),
        "{add_inv}"
    );
    let add_rh = cl["add_robinhood"].as_str().unwrap();
    assert!(add_rh.starts_with("claude mcp add robinhood-trading --transport http "));
    assert!(add_rh.ends_with(endpoint));
    let cfg_json = &v["client_config"]["mcp_json_example"]["mcpServers"];
    assert!(cfg_json["investor"]["command"].as_str().unwrap().len() > 3);
    assert_eq!(cfg_json["robinhood-trading"]["type"], "http");
    assert_eq!(cfg_json["robinhood-trading"]["url"], endpoint);
    assert!(v["client_config"]["claude_desktop"]
        .as_str()
        .unwrap()
        .contains(endpoint));

    // Re-check endpoint also works via POST.
    let (status, _, body) = http_req(&addr, "POST", "/api/robinhood/check");
    assert_eq!(status, 200);
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["official_trading_mcp"]["reachable"], true);

    // The panel starts signed out and writes no credentials/secrets on open.
    let conn = &v["app_connection"];
    assert_eq!(conn["signed_in"], false);
    assert_eq!(conn["auth_status"], "Not signed in");
    assert_eq!(conn["read_only_only"], true);
    assert_eq!(conn["tools_count"], 0);
    let home_str = dir.path().to_string_lossy().to_string();
    assert!(!Path::new(&format!("{home_str}/secrets.json")).exists());
    assert!(!Path::new(&format!("{home_str}/site_tokens.json")).exists());

    let _ = child.kill();
    let _ = child.wait();
}

fn http_post_json(addr: &str, path: &str, body: &str) -> (u16, String, String) {
    let mut stream = TcpStream::connect(addr).expect("connect dashboard");
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .unwrap();
    let req = format!(
        "POST {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    stream.write_all(req.as_bytes()).unwrap();
    let mut buf = String::new();
    stream.read_to_string(&mut buf).unwrap();
    let (head, body) = buf.split_once("\r\n\r\n").unwrap_or(("", buf.as_str()));
    let status = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    (status, head.to_string(), body.to_string())
}

fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn query_param_owned(url: &str, key: &str) -> Option<String> {
    let q = url.split_once('?')?.1;
    q.split('&').find_map(|p| {
        let (k, v) = p.split_once('=')?;
        if k == key {
            Some(pct_decode(v))
        } else {
            None
        }
    })
}

#[test]
fn dashboard_robinhood_in_app_oauth_read_only_calls_refresh_and_logout() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let mut env = fake.env(dir.path());
    env.push(("INVESTOR_NO_BROWSER".into(), "1".into()));
    let mut cmd = bin_command(&env);
    cmd.args(["dashboard", "--port", "0"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().expect("spawn dashboard");
    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);
    let mut url = String::new();
    for _ in 0..10 {
        let mut line = String::new();
        let n = reader.read_line(&mut line).expect("read dashboard stdout");
        assert!(n > 0, "dashboard exited before printing its URL");
        if let Some(u) = line.trim().strip_prefix("7 Plays dashboard: ") {
            url = u.to_string();
            break;
        }
    }
    let addr = url
        .trim_start_matches("http://")
        .trim_end_matches('/')
        .to_string();

    // Page exposes the in-app sign-in UI, not just external commands.
    let (status, _, page) = http_req(&addr, "GET", "/");
    assert_eq!(status, 200);
    assert!(page.contains("rhConnect"));
    assert!(page.contains("Sign in with Robinhood"));
    assert!(page.contains("callRhTool"));
    assert!(page.contains("/api/robinhood/connect"));
    assert!(page.contains("/api/robinhood/call"));

    // Signed out initially; read-only call refuses with a sign-in hint.
    let (status, _, body) = http_req(&addr, "GET", "/api/robinhood");
    assert_eq!(status, 200);
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["app_connection"]["signed_in"], false);
    let (status, _, body) =
        http_post_json(&addr, "/api/robinhood/call", r#"{"tool":"get_accounts"}"#);
    assert_eq!(status, 400);
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["ok"], false);
    assert!(
        v["error"].as_str().unwrap().contains("not signed in"),
        "{body}"
    );

    // Start the in-app OAuth flow.
    let (status, _, body) = http_post_json(&addr, "/api/robinhood/connect", "{}");
    assert_eq!(status, 200, "connect failed: {body}");
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["ok"], true);
    assert_eq!(v["browser_opened"], false);
    assert_eq!(v["site"]["login"]["status"], "waiting");
    let auth_url = v["auth_url"].as_str().unwrap().to_string();
    assert!(
        auth_url.starts_with(&format!("{}/oauth?", fake.base)),
        "{auth_url}"
    );
    assert!(auth_url.contains("response_type=code"));
    assert!(auth_url.contains("code_challenge_method=S256"));
    assert!(auth_url.contains("client_id=test-client-id"));
    assert!(!auth_url.contains("test-refresh-token"));

    // Simulate the browser landing on the loopback callback.
    let redirect = query_param_owned(&auth_url, "redirect_uri").expect("redirect_uri");
    let state = query_param_owned(&auth_url, "state").expect("state");
    assert!(redirect.starts_with("http://127.0.0.1:"), "{redirect}");
    let hostport = redirect
        .strip_prefix("http://")
        .unwrap()
        .split('/')
        .next()
        .unwrap()
        .to_string();
    let mut cb = TcpStream::connect(&hostport).expect("connect callback listener");
    cb.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
    write!(
        cb,
        "GET /callback?code=fake-code&state={state} HTTP/1.1\r\nHost: {hostport}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut cb_resp = String::new();
    cb.read_to_string(&mut cb_resp).unwrap();
    assert!(cb_resp.starts_with("HTTP/1.1 200"), "{cb_resp}");
    assert!(cb_resp.contains("Signed in to Robinhood"), "{cb_resp}");

    // Wait for the background exchange + tools/list to finish.
    let mut signed = false;
    let mut last = Value::Null;
    for _ in 0..80 {
        std::thread::sleep(Duration::from_millis(80));
        let (_, _, body) = http_req(&addr, "GET", "/api/robinhood");
        assert!(
            !body.contains("test-access-token") && !body.contains("test-refresh-token"),
            "API leaked OAuth tokens: {body}"
        );
        let v: Value = serde_json::from_str(&body).unwrap();
        last = v;
        if last["app_connection"]["signed_in"]
            .as_bool()
            .unwrap_or(false)
            && last["app_connection"]["tools_count"].as_i64().unwrap_or(0) == 8
        {
            signed = true;
            break;
        }
    }
    assert!(signed, "sign-in did not complete: {last}");
    let conn = &last["app_connection"];
    assert_eq!(conn["login"]["status"], "done");
    assert!(conn["auth_status"]
        .as_str()
        .unwrap()
        .starts_with("Signed in"));
    let tools = conn["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert!(names.contains(&"get_accounts"));
    assert!(names.contains(&"get_equity_positions"));
    assert!(names.contains(&"get_portfolio"));
    assert!(names.contains(&"place_equity_order"));
    let acct = tools.iter().find(|t| t["name"] == "get_accounts").unwrap();
    assert_eq!(acct["read_only"], true);
    let order = tools
        .iter()
        .find(|t| t["name"] == "place_equity_order")
        .unwrap();
    assert_eq!(order["read_only"], false);

    // Tokens are stored owner-only, separate from provider secrets.
    let token_path = dir.path().join("site_tokens.json");
    assert!(token_path.exists());
    let tokens_text = std::fs::read_to_string(&token_path).unwrap();
    assert!(tokens_text.contains("test-access-token"));
    assert!(tokens_text.contains("test-refresh-token"));
    assert!(dir.path().join("sites.json").exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&token_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }
    assert!(!dir.path().join("secrets.json").exists());

    // Read-only tools run right from the app.
    let (status, _, body) =
        http_post_json(&addr, "/api/robinhood/call", r#"{"tool":"get_accounts"}"#);
    assert_eq!(status, 200, "{body}");
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["ok"], true);
    assert!(v["text"].as_str().unwrap().contains("TEST123"));
    let (status, _, body) = http_post_json(
        &addr,
        "/api/robinhood/call",
        r#"{"tool":"get_equity_positions","arguments":{"account_number":"TEST123456"}}"#,
    );
    assert_eq!(status, 200, "{body}");
    let v: Value = serde_json::from_str(&body).unwrap();
    let ptxt = v["text"].as_str().unwrap();
    assert!(ptxt.contains("AAPL") && ptxt.contains("100.00"), "{ptxt}");

    // Write / trading tools are refused and never sent to Robinhood.
    let before_calls = fake
        .requests
        .lock()
        .unwrap()
        .iter()
        .filter(|r| r.contains("/mcp/trading"))
        .count();
    let (status, _, body) = http_post_json(
        &addr,
        "/api/robinhood/call",
        r#"{"tool":"place_equity_order","arguments":{"symbol":"AAPL","side":"buy","quantity":"1"}}"#,
    );
    assert_eq!(status, 400, "{body}");
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["ok"], false);
    assert!(
        v["error"]
            .as_str()
            .unwrap()
            .contains("not marked read-only"),
        "{body}"
    );
    let after_calls = fake
        .requests
        .lock()
        .unwrap()
        .iter()
        .filter(|r| r.contains("/mcp/trading"))
        .count();
    assert_eq!(
        before_calls, after_calls,
        "refused write tool must not contact the MCP endpoint"
    );
    // Bad args/tool are clean 400s.
    let (status, _, _) = http_post_json(&addr, "/api/robinhood/call", r#"{"tool":"nope"}"#);
    assert_eq!(status, 400);
    let (status, _, _) = http_post_json(
        &addr,
        "/api/robinhood/call",
        r#"{"tool":"get_accounts","arguments":[]}"#,
    );
    assert_eq!(status, 400);
    let (status, _, _) = http_post_json(&addr, "/api/robinhood/call", "not-json");
    assert_eq!(status, 400);

    // Expired access token refreshes automatically using the refresh token.
    let mut stored: Value = serde_json::from_str(&tokens_text).unwrap();
    stored["robinhood"]["expires_at"] = json!(1);
    std::fs::write(&token_path, serde_json::to_string_pretty(&stored).unwrap()).unwrap();
    let (status, _, body) = http_post_json(&addr, "/api/robinhood/refresh-tools", "{}");
    assert_eq!(status, 200, "{body}");
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["ok"], true);
    assert_eq!(v["tools_count"], 8);
    let refreshed: Value =
        serde_json::from_str(&std::fs::read_to_string(&token_path).unwrap()).unwrap();
    assert_eq!(
        refreshed["robinhood"]["access_token"],
        "refreshed-access-token"
    );
    assert_eq!(
        refreshed["robinhood"]["refresh_token"],
        "test-refresh-token"
    );
    assert!(refreshed["robinhood"]["expires_at"].as_u64().unwrap() > 1_700_000_000);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&token_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }
    // The refreshed token keeps working for read-only calls.
    let (status, _, body) =
        http_post_json(&addr, "/api/robinhood/call", r#"{"tool":"get_accounts"}"#);
    assert_eq!(status, 200, "{body}");

    // Sign out removes stored tokens and locks calls again.
    let (status, _, body) = http_post_json(&addr, "/api/robinhood/logout", "{}");
    assert_eq!(status, 200, "{body}");
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["ok"], true);
    assert_eq!(v["removed"], true);
    assert_eq!(v["site"]["signed_in"], false);
    assert!(!token_path.exists());
    let (status, _, body) =
        http_post_json(&addr, "/api/robinhood/call", r#"{"tool":"get_accounts"}"#);
    assert_eq!(status, 400);
    let v: Value = serde_json::from_str(&body).unwrap();
    assert!(v["error"].as_str().unwrap().contains("not signed in"));

    // OAuth endpoints were actually exercised on the fake server.
    let reqs = fake.requests.lock().unwrap().clone();
    assert!(reqs.iter().any(|r| r.contains("/oauth/register")));
    assert!(reqs.iter().any(|r| r.contains("/oauth2/token")));

    let _ = child.kill();
    let _ = child.wait();
}

fn dashboard_start(env: &[(String, String)]) -> (std::process::Child, String) {
    let mut cmd = bin_command(env);
    cmd.args(["dashboard", "--port", "0"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().expect("spawn dashboard");
    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);
    let mut url = String::new();
    for _ in 0..10 {
        let mut line = String::new();
        let n = reader.read_line(&mut line).expect("read dashboard stdout");
        assert!(n > 0, "dashboard exited before printing its URL");
        if let Some(u) = line.trim().strip_prefix("7 Plays dashboard: ") {
            url = u.to_string();
            break;
        }
    }
    assert!(url.starts_with("http://127.0.0.1:"), "unexpected URL {url}");
    let addr = url
        .trim_start_matches("http://")
        .trim_end_matches('/')
        .to_string();
    (child, addr)
}

fn dashboard_fake_sign_in(addr: &str) {
    let (status, _, body) = http_post_json(addr, "/api/robinhood/connect", "{}");
    assert_eq!(status, 200, "connect failed: {body}");
    let v: Value = serde_json::from_str(&body).unwrap();
    let auth_url = v["auth_url"].as_str().unwrap().to_string();
    let redirect = query_param_owned(&auth_url, "redirect_uri").expect("redirect_uri");
    let state = query_param_owned(&auth_url, "state").expect("state");
    let hostport = redirect
        .strip_prefix("http://")
        .unwrap()
        .split('/')
        .next()
        .unwrap()
        .to_string();
    let mut cb = TcpStream::connect(&hostport).expect("connect callback listener");
    cb.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
    write!(
        cb,
        "GET /callback?code=fake-code&state={state} HTTP/1.1\r\nHost: {hostport}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut cb_resp = String::new();
    cb.read_to_string(&mut cb_resp).unwrap();
    assert!(cb_resp.starts_with("HTTP/1.1 200"), "{cb_resp}");
    let mut signed = false;
    for _ in 0..80 {
        std::thread::sleep(Duration::from_millis(80));
        let (_, _, body) = http_req(addr, "GET", "/api/robinhood");
        let v: Value = serde_json::from_str(&body).unwrap();
        if v["app_connection"]["signed_in"].as_bool().unwrap_or(false)
            && v["app_connection"]["tools_count"].as_i64().unwrap_or(0) == 8
        {
            signed = true;
            break;
        }
    }
    assert!(signed, "fake OAuth sign-in did not finish");
}

#[test]
fn robinhood_investing_screen_overview_accounts_coverage_and_not_managed() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let mut env = fake.env(dir.path());
    env.push(("INVESTOR_NO_BROWSER".into(), "1".into()));
    let (mut child, addr) = dashboard_start(&env);

    // Page shell, nav tab and API wiring.
    let (status, ctype, page) = http_req(&addr, "GET", "/robinhood");
    assert_eq!(status, 200);
    assert!(ctype.contains("text/html"));
    assert!(page.contains("Robinhood <span>investing</span> &amp; MCP control room"));
    assert!(page.contains("id=\"rh-page-root\""));
    assert!(page.contains("id=\"rh-tool-search\""));
    assert!(page.contains("/api/robinhood/overview"));
    assert!(page.contains("What the Robinhood MCP manages"));
    assert!(page.contains("NOT managed by the Robinhood MCP"));
    assert!(page.contains("class=\"active\">Robinhood"));
    // Nav on other pages now links to the Robinhood screen.
    let (_, _, home) = http_req(&addr, "GET", "/");
    assert!(home.contains("href=\"/robinhood\""));
    assert!(home.contains(">Robinhood</a>"));

    // Unsigned overview: not connected, static not-managed map already present.
    let (status, _, body) = http_req(&addr, "GET", "/api/robinhood/overview");
    assert_eq!(status, 200);
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["ok"], true);
    assert_eq!(v["connected"], false);
    assert_eq!(v["accounts"].as_array().unwrap().len(), 0);
    let nm = v["not_managed"].as_array().unwrap();
    assert!(nm.len() >= 6);
    let nm_txt = serde_json::to_string(nm).unwrap();
    assert!(nm_txt.contains("Daily strategies"));
    assert!(nm_txt.contains("Autonomous or unattended trading"));
    assert!(nm_txt.contains("Deposits, withdrawals, transfers"));
    assert!(nm_txt.contains("Shadow performance"));

    // Sign in through the in-app OAuth flow, then load the overview.
    dashboard_fake_sign_in(&addr);
    let body = {
        let (status, _, b) = http_req(&addr, "GET", "/api/robinhood/overview");
        assert_eq!(status, 200);
        b
    };
    assert!(!body.contains("test-access-token") && !body.contains("test-refresh-token"));
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["ok"], true);
    assert_eq!(v["connected"], true);
    assert_eq!(v["connection"]["signed_in"], true);

    let accounts = v["accounts"].as_array().unwrap();
    assert_eq!(accounts.len(), 2);
    let mcp = accounts
        .iter()
        .find(|a| a["agentic_allowed"] == true)
        .expect("agentic account");
    assert_eq!(mcp["nickname"], "MCP");
    assert_eq!(mcp["account_mask"], "••••3456");
    assert!(mcp["account_number"].as_str().unwrap().ends_with("3456"));
    assert_eq!(mcp["portfolio"]["total_value"], 150.0);
    assert_eq!(mcp["portfolio"]["cash"], 50.0);
    assert_eq!(mcp["portfolio"]["buying_power"], 50.0);
    assert_eq!(mcp["portfolio"]["equity_value"], 100.0);
    assert_eq!(mcp["human_must_approve_trades"], true);
    assert_eq!(mcp["pending_approvals_count"], 1);
    assert_eq!(mcp["pending_approval_titles"][0], "Buy 1 AAPL");
    let pos = &mcp["positions"][0];
    assert_eq!(pos["symbol"], "AAPL");
    assert_eq!(pos["quantity"], 2.0);
    assert_eq!(pos["average_buy_price"], 100.0);
    assert_eq!(pos["last_price"], 125.0);
    assert_eq!(pos["market_value"], 250.0);
    assert_eq!(pos["unrealized_pnl"], 50.0);
    assert_eq!(pos["unrealized_pnl_pct"], 25.0);

    let default_acct = accounts
        .iter()
        .find(|a| a["is_default"] == true)
        .expect("default account");
    assert_eq!(default_acct["agentic_allowed"], false);
    assert_eq!(default_acct["account_mask"], "••••9888");
    assert_eq!(default_acct["portfolio"]["total_value"], 300.0);
    assert!(default_acct["positions"].as_array().unwrap().is_empty());

    let flat = v["positions"].as_array().unwrap();
    assert_eq!(flat.len(), 2);
    assert_eq!(flat[0]["symbol"], "AAPL");
    assert!(flat[0]["account_label"].as_str().unwrap().contains("MCP"));
    let qyld = flat.iter().find(|p| p["symbol"] == "QYLD").expect("qyld");
    assert!((qyld["quantity"].as_f64().unwrap() - 184.021071).abs() < 1e-6);
    assert!((qyld["market_value"].as_f64().unwrap() - 3144.0).abs() < 0.5);

    // Coverage map: read-only vs write tools, runnable only read-only.
    let cov = &v["coverage"];
    assert_eq!(cov["total_tools"], 8);
    assert_eq!(cov["read_only_tools"], 6);
    assert_eq!(cov["write_tools"], 2);
    let cats = cov["categories"].as_array().unwrap();
    let by_id: std::collections::HashMap<&str, &Value> = cats
        .iter()
        .map(|c| (c["id"].as_str().unwrap(), c))
        .collect();
    let accts_cat = by_id["accounts"];
    assert_eq!(accts_cat["runnable_in_app"], true);
    assert_eq!(accts_cat["read_only_count"], 2);
    assert_eq!(by_id["positions_orders"]["read_only_count"], 1);
    assert_eq!(by_id["approvals"]["read_only_count"], 2);
    assert_eq!(by_id["market_data"]["read_only_count"], 1);
    let trading = by_id["trading"];
    assert_eq!(trading["mode"], "write");
    assert_eq!(trading["runnable_in_app"], false);
    assert_eq!(trading["write_count"], 2);
    let trading_names = trading["tools"].to_string();
    assert!(trading_names.contains("place_equity_order"));
    assert!(trading_names.contains("cancel_equity_order"));

    // The overview's read-only tool surface still refuses trading tools.
    let (status, _, body) = http_post_json(
        &addr,
        "/api/robinhood/call",
        r#"{"tool":"place_equity_order","arguments":{"symbol":"AAPL","side":"buy","quantity":"1"}}"#,
    );
    assert_eq!(status, 400);
    assert!(body.contains("not marked read-only"));

    // Sign out -> overview flips back to disconnected and clears accounts.
    let (status, _, _) = http_post_json(&addr, "/api/robinhood/logout", "{}");
    assert_eq!(status, 200);
    let (_, _, body) = http_req(&addr, "GET", "/api/robinhood/overview");
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["connected"], false);
    assert!(v["accounts"].as_array().unwrap().is_empty());

    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn header_status_dots_reflect_live_robinhood_and_models() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let env = fake.env(dir.path());
    let (mut child, addr) = dashboard_start(&env);

    // Live status is green (all fake plays have live prices). Robinhood is
    // not signed in -> red; no model keys -> red (0/4 ready).
    let (status, _, body) = http_req(&addr, "GET", "/");
    assert_eq!(status, 200);
    assert!(
        body.contains("id=\"live-dot\" class=\"sdot sdot-green\""),
        "live dot not green"
    );
    assert!(body.contains("id=\"rh-dot\" class=\"sdot sdot-red\""));
    assert!(body.contains("<span id=\"rh-label\">Connect Robinhood</span>"));
    assert!(body.contains("id=\"keys-dot\" class=\"sdot sdot-red\""));
    assert!(body.contains("(0/4 ready)"));
    assert!(body.contains("updateRobinhoodDot") && body.contains("loadHeaderRobinhood"));
    assert!(body.contains("updateModelsDot"));
    // Same dots also appear on the other strategy pages.
    for path in ["/daily-mover", "/ride-sell"] {
        let (status, _, page) = http_req(&addr, "GET", path);
        assert_eq!(status, 200);
        assert!(
            page.contains("id=\"rh-dot\" class=\"sdot sdot-red\""),
            "{path}"
        );
        assert!(
            page.contains("id=\"keys-dot\" class=\"sdot sdot-red\""),
            "{path}"
        );
    }

    // Two keys saved -> yellow (some configured, one missing).
    let (code, _, err) = run_bin(
        &["models", "set-key", "xai", "--stdin"],
        &env,
        Some("xai-test-status-key-0001"),
    );
    assert_eq!(code, 0, "{err}");
    let (code, _, err) = run_bin(
        &["models", "set-key", "perplexity", "--stdin"],
        &env,
        Some("pplx-test-status-key-0002"),
    );
    assert_eq!(code, 0, "{err}");
    let (_, _, body) = http_req(&addr, "GET", "/");
    assert!(
        body.contains("id=\"keys-dot\" class=\"sdot sdot-yellow\""),
        "expected yellow keys dot"
    );
    assert!(body.contains("(2/4 ready)"));

    // Third key -> still yellow (3/4 ready; OpenCode Go still missing).
    let (code, _, err) = run_bin(
        &["models", "set-key", "muse", "--stdin"],
        &env,
        Some("muse-test-status-key-0003"),
    );
    assert_eq!(code, 0, "{err}");
    let (_, _, body) = http_req(&addr, "GET", "/");
    assert!(body.contains("id=\"keys-dot\" class=\"sdot sdot-yellow\""));
    assert!(body.contains("(3/4 ready)"));

    // Fourth key (OpenCode Go) -> green (4/4 ready).
    let (code, _, err) = run_bin(
        &["models", "set-key", "opencode", "--stdin"],
        &env,
        Some("oc-test-status-key-0004"),
    );
    assert_eq!(code, 0, "{err}");
    let (_, _, body) = http_req(&addr, "GET", "/");
    assert!(
        body.contains("id=\"keys-dot\" class=\"sdot sdot-green\""),
        "expected green keys dot"
    );
    assert!(body.contains("(4/4 ready)"));

    // Sign in to Robinhood -> green connected dot and label on the page.
    dashboard_fake_sign_in(&addr);
    let (_, _, body) = http_req(&addr, "GET", "/");
    assert!(
        body.contains("id=\"rh-dot\" class=\"sdot sdot-green\""),
        "expected green robinhood dot"
    );
    assert!(
        body.contains("Robinhood · Connected"),
        "expected Connected label"
    );
    assert!(body.contains("id=\"keys-dot\" class=\"sdot sdot-green\""));

    // Sign out -> red not-connected dot again.
    let (status, _, _) = http_post_json(&addr, "/api/robinhood/logout", "{}");
    assert_eq!(status, 200);
    let (_, _, body) = http_req(&addr, "GET", "/");
    assert!(body.contains("id=\"rh-dot\" class=\"sdot sdot-red\""));
    assert!(body.contains("<span id=\"rh-label\">Connect Robinhood</span>"));

    let _ = child.kill();
    let _ = child.wait();
}

// ---------- approval-gated AI stock manager & trading ----------

fn read_trading_log(dir: &std::path::Path) -> String {
    std::fs::read_to_string(dir.join("trading_log.jsonl")).unwrap_or_default()
}

#[test]
fn trading_ai_manager_switches_approval_and_browser_safety() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let mut env = fake.env(dir.path());
    // Pin the trading clock to Tue 2026-12-29 10:00 ET (market open, morning
    // entry window) and disable the background loop so manual ticks are
    // deterministic. FakeServer::env sets INVESTOR_NO_BROWSER=1.
    env.push(("INVESTOR_TRADING_NOW_UNIX".into(), "1798556400.0".into()));
    env.push(("INVESTOR_NO_MANAGER_LOOP".into(), "1".into()));
    let (mut child, addr) = dashboard_start(&env);

    // Sign-in dedupe: a second Connect click reuses the waiting login instead
    // of launching another browser tab.
    let (status, _, b1) = http_post_json(&addr, "/api/robinhood/connect", "{}");
    assert_eq!(status, 200, "{b1}");
    let first: Value = serde_json::from_str(&b1).unwrap();
    assert_eq!(first["ok"], true);
    assert_eq!(first["browser_opened"], false);
    let (status, _, b2) = http_post_json(&addr, "/api/robinhood/connect", "{}");
    assert_eq!(status, 200, "{b2}");
    let second: Value = serde_json::from_str(&b2).unwrap();
    assert_eq!(second["already_waiting"], true);
    assert_eq!(second["browser_opened"], false);
    assert_eq!(second["auth_url"], first["auth_url"]);

    // Finish fake OAuth (the helper reuses the waiting login).
    dashboard_fake_sign_in(&addr);

    // Page exposes both switches and the order ticket.
    let (status, _, page) = http_req(&addr, "GET", "/robinhood");
    assert_eq!(status, 200);
    for needle in [
        "id=\"rh-manager-toggle\"",
        "id=\"rh-approval-toggle\"",
        "id=\"rh-preview-btn\"",
        "id=\"rh-tick-btn\"",
        "AI Stock Manager",
        "Require my approval",
        "rhToggleManager",
        "rhToggleApproval",
        "rhManagerTick",
    ] {
        assert!(page.contains(needle), "missing {needle}");
    }

    // Default status: manager OFF, approval required ON, signed in, can't trade.
    let (status, _, body) = http_req(&addr, "GET", "/api/trading/status");
    assert_eq!(status, 200, "{body}");
    let st: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(st["active"], false);
    assert_eq!(st["manager_enabled"], false);
    assert_eq!(st["require_approval"], true);
    assert_eq!(st["signed_in"], true);
    assert_eq!(st["approval_required"], true);
    assert_eq!(st["account"]["label"], "MCP");
    assert_eq!(st["account"]["mask"], "••••3456");
    assert_eq!(st["can_trade"], false);
    assert_eq!(st["pending_proposals_count"], 0);
    assert!(st["reasons"]
        .to_string()
        .contains("AI Stock Manager is OFF"));

    // Preview is allowed while signed in, even with the manager OFF.
    let order =
        r#"{"symbol":"AAPL","side":"buy","type":"limit","quantity":1,"limit_price":120.50}"#;
    let (status, _, body) = http_post_json(&addr, "/api/trading/preview", order);
    assert_eq!(status, 200, "{body}");
    let pv: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(pv["ok"], true);
    assert_eq!(pv["dry_run"], true);
    assert_eq!(pv["order"]["symbol"], "AAPL");
    assert_eq!(pv["order"]["account_mask"], "••••3456");
    assert!(pv["preview_text"]
        .as_str()
        .unwrap()
        .contains("\"preview\":true"));
    assert!(!body.contains("TEST123456"), "full account number leaked");

    // Placing is refused while the manager switch is OFF.
    let (status, _, body) = http_post_json(
        &addr,
        "/api/trading/place",
        r#"{"symbol":"AAPL","side":"buy","type":"limit","quantity":1,"limit_price":120.50,"confirm":"APPROVE"}"#,
    );
    assert_eq!(status, 400);
    assert!(body.contains("AI Stock Manager is OFF"), "{body}");

    // Turn manager ON.
    let (status, _, body) = http_post_json(&addr, "/api/trading/toggle", r#"{"active":true}"#);
    assert_eq!(status, 200, "{body}");
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["ok"], true);
    assert_eq!(v["active"], true);
    let (_, _, body) = http_req(&addr, "GET", "/api/trading/status");
    let st: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(st["active"], true);
    assert_eq!(st["can_trade"], true);

    // Missing confirm -> 400; confirm APPROVE -> submitted to fake Robinhood.
    let no_confirm =
        r#"{"symbol":"AAPL","side":"buy","type":"limit","quantity":1,"limit_price":120.50}"#;
    let (status, _, body) = http_post_json(&addr, "/api/trading/place", no_confirm);
    assert_eq!(status, 400);
    assert!(body.contains("confirm must be APPROVE"), "{body}");
    let with_confirm = r#"{"symbol":"AAPL","side":"buy","type":"limit","quantity":1,"limit_price":120.50,"confirm":"APPROVE"}"#;
    let (status, _, body) = http_post_json(&addr, "/api/trading/place", with_confirm);
    assert_eq!(status, 200, "{body}");
    let placed: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(placed["ok"], true);
    assert_eq!(placed["status"], "submitted");
    assert!(placed["ref_id"]
        .as_str()
        .unwrap()
        .starts_with("investor-mcp-"));
    assert!(placed["result_text"]
        .as_str()
        .unwrap()
        .contains("pending_approval"));
    assert_eq!(placed["broker_approval_required"], true);
    assert!(placed["note"].as_str().unwrap().contains("Robinhood app"));
    assert!(!body.contains("TEST123456"));

    // Cancel requires switch ON + confirmation.
    let (status, _, _) = http_post_json(
        &addr,
        "/api/trading/cancel",
        r#"{"order_id":"order-test-1","confirm":"yes"}"#,
    );
    assert_eq!(status, 400);
    let (status, _, body) = http_post_json(
        &addr,
        "/api/trading/cancel",
        r#"{"order_id":"order-test-1","confirm":"APPROVE"}"#,
    );
    assert_eq!(status, 200, "{body}");
    let cancelled: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(cancelled["status"], "cancelled");

    // Seed a saved Daily Mover slate with a grade-B GO play inside the ET
    // window so the manager acts. Fake account is $150 with $50 buying power:
    // 1% risk / $0.50 risk-per-share = 3 shares, $6 notional (fits 10% position
    // cap $15 and 20% daily cap $30).
    let session = "2026-12-29";
    let seed = |id_suffix: &str, sym: &str, limit: f64| {
        json!({
            "session_date": session,
            "plays": [{
                "id": format!("{session}-{id_suffix}"),
                "symbol": sym,
                "direction": "LONG",
                "style": "DIP_BUY",
                "slot": "MORNING",
                "timing": "09:30–11:00 ET",
                "grade": "B",
                "thesis": "seeded manager play",
                "entry": {"type": "BUY_LIMIT", "reference": limit, "low": limit - 0.5, "high": limit + 0.5, "trigger": null},
                "stop": limit - 0.5,
                "target_1": limit + 0.5,
                "target_2": limit + 1.0,
                "exit_by": "2027-01-05",
                "mind": {"verdict": "GO", "headline": "Seeded GO for manager test"},
                "account_fit": {"suggested_shares": 10.0, "account_size": 2200.0},
                "sizing_example": {"shares": 10.0}
            }]
        })
    };
    let dm_dir = dir.path().join("strategies/daily_mover");
    std::fs::create_dir_all(&dm_dir).unwrap();
    std::fs::write(
        dm_dir.join(format!("{session}.json")),
        serde_json::to_string_pretty(&seed("01", "F", 2.0)).unwrap(),
    )
    .unwrap();

    // Manager tick with Require my approval ON -> one pending proposal, no order sent.
    let place_count_before = read_trading_log(dir.path())
        .matches("\"action\":\"place\"")
        .count();
    let (status, _, body) = http_post_json(&addr, "/api/trading/manager/tick", "{}");
    assert_eq!(status, 200, "{body}");
    let tick: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(tick["ok"], true);
    assert_eq!(tick["summary"]["created"], 1);
    assert_eq!(tick["summary"]["submitted"], 0);
    assert_eq!(tick["summary"]["pending"], 1);
    assert_eq!(
        read_trading_log(dir.path())
            .matches("\"action\":\"place\"")
            .count(),
        place_count_before,
        "approval-required tick must not place an order"
    );
    let (_, _, body) = http_req(&addr, "GET", "/api/trading/status");
    let st: Value = serde_json::from_str(&body).unwrap();
    let props = st["proposals"].as_array().unwrap();
    assert_eq!(props.len(), 1);
    let prop = &props[0];
    assert_eq!(prop["status"], "pending");
    assert_eq!(prop["order"]["symbol"], "F");
    assert_eq!(prop["order"]["side"], "buy");
    assert_eq!(prop["order"]["type"], "limit");
    assert_eq!(prop["order"]["quantity"], "3");
    assert_eq!(prop["order"]["limit_price"], "2.00");
    assert_eq!(prop["order"]["stop"], 1.5);
    assert!((prop["order"]["target_1"].as_f64().unwrap() - 2.5).abs() < 1e-9);
    assert_eq!(prop["order"]["exit_by"], "2027-01-05");
    let prop_id = prop["id"].as_str().unwrap().to_string();

    // Second tick does not duplicate the handled play.
    let (status, _, body) = http_post_json(&addr, "/api/trading/manager/tick", "{}");
    assert_eq!(status, 200, "{body}");
    let tick2: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(tick2["summary"]["created"], 0);
    assert_eq!(tick2["note"], "No new GO plays to act on.");
    assert_eq!(tick2["summary"]["note"], tick2["note"]);

    // Approve proposal with wrong confirmation -> 400; with APPROVE -> submitted.
    let (status, _, body) = http_post_json(
        &addr,
        "/api/trading/proposals/approve",
        &json!({"id": prop_id, "confirm": "no"}).to_string(),
    );
    assert_eq!(status, 400);
    assert!(body.contains("confirm must be APPROVE"));
    let (status, _, body) = http_post_json(
        &addr,
        "/api/trading/proposals/approve",
        &json!({"id": prop_id, "confirm": "APPROVE"}).to_string(),
    );
    assert_eq!(status, 200, "{body}");
    let ap: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(ap["ok"], true);
    assert_eq!(ap["proposal"]["status"], "submitted");
    assert_eq!(ap["result"]["order_id"], "order-test-1");
    assert!(ap["result"]["ref_id"]
        .as_str()
        .unwrap()
        .starts_with("investor-mcp-"));
    let (_, _, st_body) = http_req(&addr, "GET", "/api/trading/status");
    let st_after: Value = serde_json::from_str(&st_body).unwrap();
    let plans = st_after["managed_positions"].as_array().unwrap();
    assert_eq!(plans.len(), 1, "{st_after}");
    assert_eq!(plans[0]["symbol"], "F");
    assert_eq!(plans[0]["qty_remaining"], 3.0);
    assert_eq!(plans[0]["status"], "open");
    assert_eq!(st_after["risk_limits"]["max_single_position_pct"], 10.0);
    assert_eq!(st_after["risk_limits"]["max_daily_deployed_pct"], 20.0);
    assert_eq!(st_after["daily_budget"]["date"], "2026-12-29");
    assert_eq!(
        read_trading_log(dir.path())
            .matches("\"action\":\"place\"")
            .count(),
        place_count_before + 1
    );

    // Turning Require my approval OFF while manager is ON is refused.
    let (status, _, body) = http_post_json(
        &addr,
        "/api/trading/approval",
        r#"{"require_approval":false,"confirm":"ALLOW_UNATTENDED"}"#,
    );
    assert_eq!(status, 400);
    assert!(body.contains("Turn the AI Stock Manager OFF"), "{body}");

    // Manager OFF, turn approval off (needs typed confirm), then manager ON
    // without approval (needs typed confirm) -> next tick auto-submits new GO play.
    let (status, _, body) = http_post_json(&addr, "/api/trading/toggle", r#"{"active":false}"#);
    assert_eq!(status, 200, "{body}");
    let off: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(off["active"], false);
    assert_eq!(off["cancelled_orders"]["attempted"], 1, "{off}");
    assert!(read_trading_log(dir.path()).contains("cancel_on_off"));
    // Cancel is still allowed while the manager is OFF (risk-reducing).
    let (status, _, body) = http_post_json(
        &addr,
        "/api/trading/cancel",
        r#"{"order_id":"order-test-1","confirm":"APPROVE"}"#,
    );
    assert_eq!(status, 200, "{body}");
    let (status, _, body) = http_post_json(
        &addr,
        "/api/trading/approval",
        r#"{"require_approval":false}"#,
    );
    assert_eq!(status, 400);
    assert!(body.contains("ALLOW_UNATTENDED"));
    let (status, _, body) = http_post_json(
        &addr,
        "/api/trading/approval",
        r#"{"require_approval":false,"confirm":"ALLOW_UNATTENDED"}"#,
    );
    assert_eq!(status, 200, "{body}");
    let (status, _, body) = http_post_json(&addr, "/api/trading/toggle", r#"{"active":true}"#);
    assert_eq!(status, 400);
    assert!(body.contains("ALLOW_UNATTENDED"));
    let (status, _, body) = http_post_json(
        &addr,
        "/api/trading/toggle",
        r#"{"active":true,"confirm":"ALLOW_UNATTENDED"}"#,
    );
    assert_eq!(status, 200, "{body}");
    let st: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(st["status"]["require_approval"], false);
    assert_eq!(st["status"]["active"], true);
    assert_eq!(st["status"]["can_trade"], true);

    // Seed a second GO play and tick -> auto-submitted without a proposal wait.
    std::fs::write(
        dm_dir.join(format!("{session}.json")),
        serde_json::to_string_pretty(&seed("02", "SOFI", 2.0)).unwrap(),
    )
    .unwrap();
    let (status, _, body) = http_post_json(&addr, "/api/trading/manager/tick", "{}");
    assert_eq!(status, 200, "{body}");
    let tick3: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(tick3["summary"]["created"], 1);
    assert_eq!(tick3["summary"]["submitted"], 1);
    assert_eq!(tick3["summary"]["pending"], 0);
    assert_eq!(
        read_trading_log(dir.path())
            .matches("\"action\":\"place\"")
            .count(),
        place_count_before + 2
    );
    assert!(read_trading_log(dir.path()).contains("SOFI"));
    let (_, _, body) = http_req(&addr, "GET", "/api/trading/status");
    let st: Value = serde_json::from_str(&body).unwrap();
    let auto = st["proposals"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["order"]["symbol"] == "SOFI")
        .unwrap();
    assert_eq!(auto["status"], "submitted");
    assert_eq!(auto["auto"], true);
    assert_eq!(st["pending_proposals_count"], 0);

    // Local state/log files are owner-only and never contain OAuth tokens.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for f in ["trading_state.json", "trading_log.jsonl"] {
            let mode = std::fs::metadata(dir.path().join(f))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600, "{f} must be owner-only");
        }
    }
    let log = read_trading_log(dir.path());
    assert!(!log.contains("test-access-token") && !log.contains("test-refresh-token"));
    assert!(!log.contains("TEST123456"));

    let _ = child.kill();
    let _ = child.wait();
}

// ---------- trading safety regressions ----------

fn trading_test_env(fake: &FakeServer, home: &std::path::Path) -> Vec<(String, String)> {
    let mut env = fake.env(home);
    env.push((
        "INVESTOR_TRADING_NOW_UNIX".into(),
        "1798556400.0".into(), // Tue 2026-12-29 10:00 ET
    ));
    env.push(("INVESTOR_NO_MANAGER_LOOP".into(), "1".into()));
    env
}

fn raw_http(
    addr: &str,
    method: &str,
    path: &str,
    headers: &str,
    body: &str,
) -> (u16, String, String) {
    let mut stream = TcpStream::connect(addr).expect("connect dashboard");
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .unwrap();
    let req = format!(
        "{method} {path} HTTP/1.1\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(req.as_bytes()).unwrap();
    let mut buf = String::new();
    stream.read_to_string(&mut buf).unwrap();
    let (head, body) = buf.split_once("\r\n\r\n").unwrap_or(("", buf.as_str()));
    let status = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    (status, head.to_string(), body.to_string())
}

#[test]
fn trading_rejects_cross_site_requests_and_bad_hosts() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let env = trading_test_env(&fake, dir.path());
    let (mut child, addr) = dashboard_start(&env);

    // Cross-origin POST (another website trying to flip switches) is blocked.
    let (status, _, body) = raw_http(
        &addr,
        "POST",
        "/api/trading/toggle",
        &format!(
            "Host: {addr}\r\nOrigin: http://evil.example\r\nContent-Type: application/json\r\n"
        ),
        r#"{"active":true}"#,
    );
    assert_eq!(status, 403, "{body}");
    assert!(body.contains("Cross-origin"), "{body}");
    // Sec-Fetch-Site cross-site is blocked too.
    let (status, _, _) = raw_http(
        &addr,
        "POST",
        "/api/trading/toggle",
        &format!(
            "Host: {addr}\r\nSec-Fetch-Site: cross-site\r\nContent-Type: application/json\r\n"
        ),
        r#"{"active":true}"#,
    );
    assert_eq!(status, 403);
    // Simple text/plain POST (no CORS preflight) is refused.
    let (status, _, body) = raw_http(
        &addr,
        "POST",
        "/api/trading/toggle",
        &format!("Host: {addr}\r\nContent-Type: text/plain\r\n"),
        r#"{"active":true}"#,
    );
    assert_eq!(status, 415, "{body}");
    // DNS-rebinding Host header is refused.
    let (status, _, body) = raw_http(
        &addr,
        "GET",
        "/api/trading/status",
        "Host: evil.example\r\n",
        "",
    );
    assert_eq!(status, 403, "{body}");
    // Nothing changed.
    let (_, _, st) = http_req(&addr, "GET", "/api/trading/status");
    assert_eq!(serde_json::from_str::<Value>(&st).unwrap()["active"], false);
    // Same-origin browser request works; response has anti-framing headers and no CORS wildcard.
    let (status, head, body) = raw_http(
        &addr,
        "POST",
        "/api/trading/toggle",
        &format!(
            "Host: {addr}\r\nOrigin: http://{addr}\r\nSec-Fetch-Site: same-origin\r\nContent-Type: application/json\r\n"
        ),
        r#"{"active":true}"#,
    );
    assert_eq!(status, 200, "{body}");
    assert!(
        head.to_ascii_lowercase().contains("x-frame-options: deny"),
        "{head}"
    );
    assert!(
        head.to_ascii_lowercase()
            .contains("content-security-policy: frame-ancestors 'none'"),
        "{head}"
    );
    assert!(
        !head
            .to_ascii_lowercase()
            .contains("access-control-allow-origin"),
        "{head}"
    );

    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn trading_manager_exit_plan_creates_and_submits_sell_proposal() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let state = json!({
        "active": true,
        "require_approval": true,
        "control_epoch": 1,
        "proposals": [],
        "handled": [],
        "open_orders": [],
        "daily_budget": {"date": "", "committed": 0.0},
        "managed_positions": [{
            "id": "plan-exit-test",
            "symbol": "AAPL",
            "strategy_id": "daily_mover",
            "play_id": "2026-12-29-01",
            "session_date": "2026-12-29",
            "qty_ordered": 2.0,
            "qty_remaining": 2.0,
            "entry_price": 150.0,
            "stop": 200.0,
            "target_1": 300.0,
            "target_2": 400.0,
            "exit_by": "2027-01-05",
            "t1_done": false,
            "t2_done": false,
            "status": "open",
            "skip_exit_sig": ""
        }]
    });
    std::fs::write(
        dir.path().join("trading_state.json"),
        serde_json::to_string_pretty(&state).unwrap(),
    )
    .unwrap();
    let env = trading_test_env(&fake, dir.path());
    let (mut child, addr) = dashboard_start(&env);
    dashboard_fake_sign_in(&addr);

    // Fake quote is 125.00 and the stop is 200, so the stop rule must fire.
    let (status, _, body) = http_post_json(&addr, "/api/trading/manager/tick", "{}");
    assert_eq!(status, 200, "{body}");
    let tick: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(tick["summary"]["exits"]["queued"], 1, "{tick}");
    let (_, _, st_body) = http_req(&addr, "GET", "/api/trading/status");
    let st: Value = serde_json::from_str(&st_body).unwrap();
    let props = st["proposals"].as_array().unwrap();
    assert_eq!(props.len(), 1, "{st}");
    let p = &props[0];
    assert_eq!(p["intent"], "exit");
    assert_eq!(p["status"], "pending");
    assert_eq!(p["order"]["symbol"], "AAPL");
    assert_eq!(p["order"]["side"], "sell");
    assert_eq!(p["order"]["type"], "market");
    assert_eq!(p["order"]["quantity"], "2");
    assert_eq!(p["order"]["exit_kind"], "stop");
    let pid = p["id"].as_str().unwrap().to_string();

    let (status, _, body) = http_post_json(
        &addr,
        "/api/trading/proposals/approve",
        &json!({"id": pid, "confirm": "APPROVE"}).to_string(),
    );
    assert_eq!(status, 200, "{body}");
    let ap: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(ap["proposal"]["status"], "submitted");
    assert_eq!(ap["result"]["order"]["side"], "sell");
    let (_, _, st_body) = http_req(&addr, "GET", "/api/trading/status");
    let st: Value = serde_json::from_str(&st_body).unwrap();
    assert_eq!(st["managed_positions"][0]["status"], "exited", "{st}");
    assert_eq!(st["managed_positions"][0]["qty_remaining"], 0.0);
    let log = read_trading_log(dir.path());
    assert!(log.contains("\"side\":\"sell\""), "{log}");
    assert!(log.contains("\"managed\":true"), "{log}");

    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn trading_manager_dedupes_rank_changes_across_strategies_and_skips_c_grade() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let state = json!({
        "active": true,
        "require_approval": true,
        "control_epoch": 1,
        "proposals": [],
        "handled": [],
        "open_orders": [],
        "daily_budget": {"date": "", "committed": 0.0},
        "managed_positions": []
    });
    std::fs::write(
        dir.path().join("trading_state.json"),
        serde_json::to_string_pretty(&state).unwrap(),
    )
    .unwrap();
    let env = trading_test_env(&fake, dir.path());
    let (mut child, addr) = dashboard_start(&env);
    dashboard_fake_sign_in(&addr);
    let session = "2026-12-29";
    let seed = |strategy: &str, id: &str, sym: &str, grade: &str| {
        let sdir = dir.path().join("strategies").join(strategy);
        std::fs::create_dir_all(&sdir).unwrap();
        let slate = json!({
            "session_date": session,
            "plays": [{
                "id": id, "symbol": sym, "direction": "LONG", "style": "DIP_BUY",
                "slot": "MORNING", "timing": "09:30–11:00 ET", "grade": grade,
                "thesis": "dedupe test",
                "entry": {"type": "BUY_LIMIT", "reference": 2.0, "low": 1.8, "high": 2.2, "trigger": null},
                "stop": 1.5, "target_1": 2.5, "target_2": 3.0, "exit_by": "2027-01-05",
                "mind": {"verdict": "GO", "headline": "GO"},
                "account_fit": {"suggested_shares": 10.0}, "sizing_example": {"shares": 10.0}
            }]
        });
        std::fs::write(
            sdir.join(format!("{session}.json")),
            serde_json::to_string_pretty(&slate).unwrap(),
        )
        .unwrap();
    };
    seed("daily_mover", "2026-12-29-01", "F", "B");
    seed("smalls", "2026-12-29-99", "F", "A"); // same symbol in a second strategy
    seed("mind_move", "2026-12-29-02", "C", "C"); // C-grade GO must be skipped
    seed("ride_sell", "2026-12-29-01", "SOFI", "A"); // new symbol reusing an old play id
    let (status, _, body) = http_post_json(&addr, "/api/trading/manager/tick", "{}");
    assert_eq!(status, 200, "{body}");
    let t: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(t["summary"]["created"], 2, "{t}");
    let (_, _, st_body) = http_req(&addr, "GET", "/api/trading/status");
    let st: Value = serde_json::from_str(&st_body).unwrap();
    let syms: Vec<String> = st["proposals"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["order"]["symbol"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(syms.len(), 2, "{syms:?}");
    assert!(
        syms.contains(&"F".to_string()) && syms.contains(&"SOFI".to_string()),
        "{syms:?}"
    );
    assert!(!syms.contains(&"C".to_string()));

    // Refresh: F's rank/id changes, and BAC appears with F's old id.
    seed("daily_mover", "2026-12-29-02", "BAC", "A");
    // Also add F with a new id in smalls to simulate rank change in the list.
    seed("smalls", "2026-12-29-03", "F", "B");
    let (status, _, body) = http_post_json(&addr, "/api/trading/manager/tick", "{}");
    assert_eq!(status, 200, "{body}");
    let t2: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(t2["summary"]["created"], 1, "{t2}");
    let (_, _, st_body) = http_req(&addr, "GET", "/api/trading/status");
    let st: Value = serde_json::from_str(&st_body).unwrap();
    let syms: Vec<String> = st["proposals"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["order"]["symbol"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(syms.iter().filter(|s| *s == "F").count(), 1, "{syms:?}");
    assert!(syms.contains(&"BAC".to_string()), "{syms:?}");

    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn trading_timeout_reports_unknown_outcome_and_refuses_new_ref_id() {
    let fake = FakeServer::start(|method, path, body, base, headers| {
        if path == "/mcp/trading" && body.contains("place_equity_order") {
            std::thread::sleep(Duration::from_millis(5600));
        }
        market_router()(method, path, body, base, headers)
    });
    let dir = tempdir().unwrap();
    let mut env = trading_test_env(&fake, dir.path());
    // Config clamps the HTTP timeout to at least 5 seconds; 5.6s delay forces a timeout.
    env.push(("INVESTOR_HTTP_TIMEOUT".into(), "5".into()));
    let (mut child, addr) = dashboard_start(&env);
    dashboard_fake_sign_in(&addr);
    let (status, _, body) = http_post_json(&addr, "/api/trading/toggle", r#"{"active":true}"#);
    assert_eq!(status, 200, "{body}");

    let order = r#"{"symbol":"AAPL","side":"buy","type":"limit","quantity":1,"limit_price":120.50,"confirm":"APPROVE","ref_id":"investor-mcp-test-unknown-1"}"#;
    let (status, _, body) = http_post_json(&addr, "/api/trading/place", order);
    assert_eq!(status, 400, "{body}");
    assert!(body.contains("UNKNOWN"), "{body}");
    assert!(
        body.contains("may have been accepted") || body.contains("may have been placed"),
        "{body}"
    );
    assert!(body.contains("investor-mcp-test-unknown-1"), "{body}");
    let log = read_trading_log(dir.path());
    assert!(log.contains("unknown_outcome"), "{log}");

    // A new ref_id for the same ticket is refused to prevent a double order.
    let retry_new = r#"{"symbol":"AAPL","side":"buy","type":"limit","quantity":1,"limit_price":120.50,"confirm":"APPROVE","ref_id":"investor-mcp-test-unknown-2"}"#;
    let (status, _, body) = http_post_json(&addr, "/api/trading/place", retry_new);
    assert_eq!(status, 400, "{body}");
    assert!(body.contains("UNKNOWN outcome"), "{body}");
    assert!(
        body.contains("reuse that same ref_id") || body.contains("same ref_id"),
        "{body}"
    );

    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn core_strategies_page_api_and_cli_return_three_models() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let env = fake.env(dir.path());
    let (mut child, addr) = dashboard_start(&env);

    let (_, _, home) = http_req(&addr, "GET", "/");
    assert!(home.contains("href=\"/core\""));
    assert!(home.contains(">Core Strategies</a>"));

    let (status, ctype, body) = http_req(&addr, "GET", "/core");
    assert_eq!(status, 200, "{body}");
    assert!(ctype.contains("text/html"));
    for needle in [
        "Core <span>strategies</span>",
        "Multi-Factor Rotation",
        "Risk Parity + Dual Momentum",
        "Income &amp; Hedge Overlay",
        "Current target allocation",
        "Research, not advice.",
        "Walk Me Through It",
        "core-walk-modal",
        "core-walk-data",
    ] {
        assert!(body.contains(needle), "missing {needle}");
    }

    let (status, ctype, body) = http_req(&addr, "GET", "/api/core");
    assert_eq!(status, 200, "{body}");
    assert!(ctype.contains("application/json"));
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["ok"], true);
    let strategies = v["strategies"].as_array().unwrap();
    assert_eq!(strategies.len(), 3, "{v}");
    let ids: Vec<&str> = strategies
        .iter()
        .map(|s| s["id"].as_str().unwrap())
        .collect();
    assert!(
        ids.contains(&"multi_factor")
            && ids.contains(&"risk_parity")
            && ids.contains(&"income_overlay")
    );
    for st in strategies {
        assert!(st["metrics"]["cagr_pct"].is_number(), "{st}");
        assert!(st["benchmark"]["cagr_pct"].is_number(), "{st}");
        let alloc = st["allocation"].as_array().unwrap();
        assert!(!alloc.is_empty(), "{st}");
        assert!(
            alloc
                .iter()
                .filter(|a| a["symbol"] != "CASH")
                .all(|a| a["price"].as_f64().unwrap_or(0.0) > 0.0),
            "{st}"
        );
        assert!(!st["universe"].as_array().unwrap().is_empty(), "{st}");
        assert!(!st["methodology"].as_str().unwrap().is_empty());
    }
    let cli = run_json(&["core", "--json"], &env, None);
    assert_eq!(cli["ok"], true);
    assert_eq!(cli["strategies"].as_array().unwrap().len(), 3);

    let _ = child.kill();
    let _ = child.wait();
}
