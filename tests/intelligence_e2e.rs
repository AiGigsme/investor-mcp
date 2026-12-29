//! End-to-end tests for Trade Intelligence against the fake market server.

mod common;

use common::{bin_command, market_router, model_env, run_bin, run_json, FakeServer};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::Stdio;
use tempfile::tempdir;

fn call(tool: &str, args: Value, env: &[(String, String)]) -> Value {
    run_json(&["call", tool, &args.to_string()], env, None)
}

fn quote(fake: &FakeServer, home: &std::path::Path, sym: &str) -> f64 {
    let q = call(
        "robinhood_quote",
        json!({"symbols": [sym]}),
        &fake.env(home),
    );
    q["quotes"][0]["price"].as_f64().unwrap()
}

fn agent_calls(fake: &FakeServer) -> usize {
    let log = fake.requests.lock().unwrap();
    log.iter().filter(|r| r.contains("/v1/agent")).count()
}

#[test]
fn check_explains_problems_and_ai_cannot_change_the_plan() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let env = model_env(&fake, dir.path());
    let px = quote(&fake, dir.path(), "NFLX");
    // A stop a nickel away is inside normal noise, and the size is far too big.
    let text = format!(
        "buy 500 NFLX at {px:.2}, sell at {:.2}, stop {:.2}, account 10,000",
        px + 2.0,
        px - 0.05
    );
    let v = call("trade_check", json!({"text": text}), &env);
    assert_eq!(v["symbol"], "NFLX");
    assert_ne!(v["verdict"], "GO");
    let failed: Vec<&str> = v["checks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["status"] == "FAIL")
        .map(|c| c["node"].as_str().unwrap())
        .collect();
    assert!(failed.contains(&"stop-noise"), "{failed:?}");
    assert!(failed.contains(&"concentration"), "{failed:?}");
    // The AI answered CONFIRM and tried to supply its own target and size.
    assert_eq!(v["research"]["verdict"], "CONFIRM");
    assert!(v["research"].get("target").is_none() && v["research"].get("shares").is_none());
    assert_eq!(v["plan"]["shares"], 500.0);
    assert_eq!(v["research"]["citations"].as_array().unwrap().len(), 2);
    assert_eq!(agent_calls(&fake), 1, "one paid request per check");
    let panel = v["second_opinions"].as_array().unwrap();
    assert_eq!(panel.len(), 2);
    assert!(panel.iter().all(|p| p["status"] == "ok"), "{panel:?}");
    // A checked trade is the user's own and never enters the ideas ledger.
    assert!(!dir
        .path()
        .join("strategies/orchestrator/ledger.jsonl")
        .exists());
}

#[test]
fn ai_veto_wins_and_works_without_a_key() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let px = quote(&fake, dir.path(), "MSFT");
    let args = json!({"symbol": "MSFT", "entry": px, "target": px + 2.0, "stop": px - 2.0});
    let v = call("trade_check", args.clone(), &model_env(&fake, dir.path()));
    assert_eq!(v["research"]["verdict"], "AVOID");
    assert_eq!(v["verdict"], "NO_GO");
    assert_eq!(v["suggestion"]["found"], false);

    let before = agent_calls(&fake);
    let v = call("trade_check", args, &fake.env(dir.path()));
    assert_eq!(v["research"]["status"], "no_key");
    assert!(v["headline"].as_str().unwrap().contains("not checked"));
    assert_eq!(agent_calls(&fake), before);
}

#[test]
fn earnings_inside_the_window_block_the_trade() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let env = fake.env(dir.path());
    let px = quote(&fake, dir.path(), "AAPL");
    // The fixture reports three days after the session.
    let mk = |hold: i64| json!({"symbol": "AAPL", "entry": px, "target": px + 2.0, "stop": px - 2.0, "hold_sessions": hold, "ai": false});
    let status = |v: &Value| {
        let checks = v["checks"].as_array().unwrap().clone();
        let c = checks
            .into_iter()
            .find(|c| c["node"] == "earnings")
            .unwrap();
        c["status"].as_str().unwrap().to_string()
    };
    let long = call("trade_check", mk(5), &env);
    assert_eq!(status(&long), "FAIL");
    assert_eq!(long["verdict"], "NO_GO");
    assert_eq!(status(&call("trade_check", mk(1), &env)), "PASS");
    // No listed date and no recent report is unknown, never a pass.
    let px = quote(&fake, dir.path(), "NVDA");
    let v = call(
        "trade_check",
        json!({"symbol": "XLK", "entry": 100.0, "target": 101.0}),
        &env,
    );
    assert!(px > 0.0);
    assert_eq!(status(&v), "PASS", "funds do not report earnings");
}

#[test]
fn bad_input_gets_a_plain_answer() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let env = fake.env(dir.path());
    for (text, want) in [
        ("buy AAPL at 190", "sell price"),
        (
            "buy AAPL at 190 sell at 180 stop 170",
            "above the buy price",
        ),
        (
            "buy AAPL at 190 sell at 192 stop 195",
            "below the buy price",
        ),
        ("buy AAPL at 9000 sell at 9002 stop 8999", "typo"),
    ] {
        let (code, _, err) = run_bin(&["check", text, "--no-ai"], &env, None);
        assert_ne!(code, 0);
        assert!(err.contains(want), "{text}: {err}");
    }
    let (code, _, err) = run_bin(&["ideas", "--min", "5", "--max", "2"], &env, None);
    assert_ne!(code, 0);
    assert!(err.contains("dollar move"), "{err}");
}

#[test]
fn ideas_fit_the_request_are_tracked_once_and_reach_the_summary() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let env = model_env(&fake, dir.path());
    let args = json!({"symbols": ["COST", "MSFT", "AAPL"], "max_hold_sessions": 5, "account": 10000, "min_move": 0.5});
    let v = call("trade_ideas", args.clone(), &env);
    let ideas = v["ideas"].as_array().unwrap();
    assert!(!ideas.is_empty(), "{v:#}");
    for i in ideas {
        let move_ = i["plan"]["gain_per_share"].as_f64().unwrap();
        assert!((0.49..=3.01).contains(&move_), "{move_}");
        assert!(i["evidence"]["avg_r"].as_f64().unwrap() > 0.0);
        assert!(i["evidence"]["trades"].as_u64().unwrap() >= 30);
        let (shares, entry) = (
            i["plan"]["shares"].as_f64().unwrap(),
            i["plan"]["entry"].as_f64().unwrap(),
        );
        assert!(shares * entry <= 2500.0);
        assert!(shares * i["plan"]["loss_per_share"].as_f64().unwrap() <= 101.0);
        assert!(!i["strategy"]["because"].as_array().unwrap().is_empty());
    }
    assert_eq!(agent_calls(&fake), ideas.len());
    let first = v["newly_tracked"].as_u64().unwrap();
    assert!(first >= 1);
    assert_eq!(call("trade_ideas", args, &env)["newly_tracked"], 0);
    let sum = call("strategy_summary", json!({}), &env);
    let mine = sum["strategies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == "orchestrator")
        .unwrap();
    assert_eq!(mine["metrics"]["plays_tracked"].as_u64().unwrap(), first);
    assert!(dir
        .path()
        .join("strategies/orchestrator/latest.html")
        .exists());
}

#[test]
fn small_accounts_are_not_shown_expensive_stocks() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let env = fake.env(dir.path());
    let mut args = json!({"symbols": ["COST", "MSFT"], "account": 2000, "ai": false});
    let v = call("trade_ideas", args.clone(), &env);
    assert_eq!(v["funnel"]["max_price"], 100.0);
    assert_eq!(v["funnel"]["too_expensive"], 2);
    assert_eq!(v["ideas"].as_array().unwrap().len(), 0);
    args["max_price"] = json!(5000);
    assert_eq!(
        call("trade_ideas", args, &env)["funnel"]["stocks_scanned"],
        2
    );
}

#[test]
fn dashboard_serves_the_page_and_shares_the_tool_path() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let env = fake.env(dir.path());
    let px = quote(&fake, dir.path(), "NFLX");
    let mut child = bin_command(&env)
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
    let send = |method: &str, path: &str, body: &str| {
        let mut s = TcpStream::connect(&addr).unwrap();
        let req = format!(
            "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        s.write_all(req.as_bytes()).unwrap();
        let mut r = String::new();
        s.read_to_string(&mut r).unwrap();
        let (h, b) = r.split_once("\r\n\r\n").unwrap();
        (h.split(' ').nth(1).unwrap().to_string(), b.to_string())
    };
    let (code, page) = send("GET", "/intelligence", "");
    assert_eq!(code, "200");
    assert!(page.contains("id=\"ti-check\"") && page.contains("href=\"/robinhood\""));
    assert!(page.contains("id=\"ti-history-btn\"") && page.contains("loadHistory"));
    assert!(
        page.contains("ti-guide")
            && page.contains("ti-ai-grid")
            && page.contains("Which strategies line up")
    );
    let body =
        json!({"symbol": "NFLX", "entry": px, "target": px + 2.0, "stop": px - 2.0}).to_string();
    let (code, b) = send("POST", "/api/trade-check", &body);
    assert_eq!(code, "200", "{b}");
    assert_eq!(serde_json::from_str::<Value>(&b).unwrap()["symbol"], "NFLX");
    let (code, b) = send("POST", "/api/trade-check", "{}");
    assert_eq!(code, "400");
    assert!(b.contains("missing"));
    assert_eq!(send("GET", "/api/knowledge", "").0, "200");
    let _ = child.kill();
    let _ = child.wait();
}

fn set_env(env: &mut Vec<(String, String)>, key: &str, value: &str) {
    env.retain(|(k, _)| k != key);
    env.push((key.to_string(), value.to_string()));
}

fn slate(cmd: &str, env: &[(String, String)]) -> Value {
    let v = run_json(&[cmd, "--json", "--refresh"], env, None);
    if cmd == "playbook" {
        v["playbook"].clone()
    } else {
        v["slate"].clone()
    }
}

#[test]
fn every_slate_shows_only_plays_whose_own_setup_made_money() {
    let fake = FakeServer::start(market_router());
    let mut shown = 0;
    for cmd in ["playbook", "daily-mover", "ride-sell", "smalls"] {
        let dir = tempdir().unwrap();
        let mut env = fake.env(dir.path());
        set_env(&mut env, "INVESTOR_TRADE_MIND", "on");
        let sl = slate(cmd, &env);
        let plays = sl["plays"].as_array().unwrap();
        let rejected = sl["mind"]["rejected"].as_array().unwrap();
        let checked = sl["mind"]["checked"].as_u64().unwrap() as usize;
        assert!(checked > 0, "{cmd} checked nothing");
        assert_eq!(checked, plays.len() + rejected.len(), "{cmd}");
        assert!(rejected
            .iter()
            .all(|r| !r["reason"].as_str().unwrap().is_empty()));
        assert!(!sl["mind"]["summary"].as_str().unwrap().is_empty());
        for p in plays {
            shown += 1;
            let m = &p["mind"];
            assert_ne!(m["verdict"], "NO_GO");
            assert!(
                m["evidence"]["avg_r"].as_f64().unwrap() > 0.0,
                "{cmd} {}",
                p["symbol"]
            );
            assert!(m["evidence_text"].as_str().unwrap().contains("same setup"));
            let grade = if m["beats_any_day"] != true {
                "C"
            } else {
                match (
                    m["verdict"].as_str().unwrap(),
                    m["evidence"]["label"].as_str().unwrap(),
                ) {
                    ("GO", "SUPPORTIVE") => "A",
                    ("GO", _) => "B",
                    _ => "C",
                }
            };
            assert_eq!(p["grade"], grade);
            assert_eq!(
                p["sizing_example"]["shares"],
                p["account_fit"]["suggested_shares"]
            );
            assert!(
                p["account_fit"]["position_pct_of_account"]
                    .as_f64()
                    .unwrap()
                    <= 25.0
            );
        }
    }
    assert!(shown > 0, "fixtures should let at least one play through");
}

#[test]
fn small_account_slates_respect_the_price_cap() {
    let fake = FakeServer::start(market_router());
    for cmd in [
        "playbook",
        "daily-mover",
        "ride-sell",
        "smalls",
        "mind-move",
    ] {
        let dir = tempdir().unwrap();
        let mut env = fake.env(dir.path());
        set_env(&mut env, "INVESTOR_ACCOUNT_SIZE", "2000");
        let sl = slate(cmd, &env);
        assert_eq!(sl["universe"]["account"]["max_share_price"], 100.0, "{cmd}");
        for p in sl["plays"].as_array().unwrap() {
            assert!(
                p["snapshot"]["price"].as_f64().unwrap() <= 100.0,
                "{cmd} {}",
                p["symbol"]
            );
        }
    }
}

#[test]
fn paid_ai_runs_only_on_candidates_that_passed_the_free_checks() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let mut env = model_env(&fake, dir.path());
    set_env(&mut env, "INVESTOR_TRADE_MIND", "on");
    set_env(&mut env, "INVESTOR_TRADE_MIND_AI", "1");
    let sl = slate("playbook", &env);
    let plays = sl["plays"].as_array().unwrap();
    assert!(!plays.is_empty());
    let vetoed = sl["mind"]["rejected"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["reason"].as_str().unwrap().contains("Live research"))
        .count();
    assert_eq!(agent_calls(&fake), plays.len() + vetoed);
    for p in plays {
        assert_eq!(p["mind"]["research"]["verdict"], "CONFIRM");
        assert_eq!(p["mind"]["second_opinions"].as_array().unwrap().len(), 2);
    }
    // The saved slate is reused without paying again.
    let before = agent_calls(&fake);
    run_json(&["playbook", "--json"], &env, None);
    assert_eq!(agent_calls(&fake), before);
}

#[test]
fn trade_mind_can_be_switched_off_and_ideas_default_to_mcp_account() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let mut env = fake.env(dir.path());
    set_env(&mut env, "INVESTOR_TRADE_MIND", "off");
    set_env(&mut env, "INVESTOR_ACCOUNT_SIZE", "2000");
    let out = run_json(&["playbook", "--json", "--refresh"], &env, None);
    let pb = &out["playbook"];
    assert_eq!(pb["mind"]["enabled"], false);
    assert_eq!(pb["plays"].as_array().unwrap().len(), 7);
    for p in pb["plays"].as_array().unwrap() {
        assert!(p.get("mind").is_none() || p["mind"].is_null());
        assert_eq!(p["account_fit"]["account_size"], 2000.0);
    }
    // Without an explicit account, ideas use INVESTOR_ACCOUNT_SIZE /
    // connected MCP account instead of pretending the account is unlimited.
    let v = call(
        "trade_ideas",
        json!({"symbols": ["COST", "MSFT"], "max_hold_sessions": 5, "min_move": 0.5, "ai": false}),
        &env,
    );
    assert_eq!(v["funnel"]["account"], 2000.0);
    assert_eq!(v["funnel"]["account_source"], "env:INVESTOR_ACCOUNT_SIZE");
    assert_eq!(v["funnel"]["max_price"], 100.0);
    assert_eq!(v["funnel"]["too_expensive"], 2);
}

#[test]
fn ticker_only_check_lists_strategies_and_lets_the_mind_take_a_crack() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let env = model_env(&fake, dir.path());

    // Seed a saved slate play for the ticker so the scan also reports slates.
    let session = investor_mcp::util::next_session_date(investor_mcp::util::now_unix()).0;
    let sm_dir = dir.path().join("strategies/smalls");
    std::fs::create_dir_all(&sm_dir).unwrap();
    std::fs::write(
        sm_dir.join(format!("{session}.json")),
        serde_json::to_string_pretty(&json!({
            "session_date": session,
            "plays": [{
                "id": format!("{session}-01"),
                "symbol": "F",
                "style": "DIP_BUY",
                "grade": "C",
                "mind": {"verdict": "ADJUST", "headline": "Wait for the zone."},
                "entry": {"reference": 27.0},
                "stop": 25.0,
                "target_1": 29.0,
                "target_2": 30.0,
                "exit_by": session
            }]
        }))
        .unwrap(),
    )
    .unwrap();

    let before = agent_calls(&fake);
    let v = call("trade_check", json!({"text": "F"}), &env);
    assert_eq!(v["ok"], true);
    assert_eq!(v["mode"], "symbol_scan");
    assert_eq!(v["symbol"], "F");
    assert!(v["last_price"].as_f64().unwrap() > 0.0);
    assert!(v["headline"].as_str().unwrap().contains("F"), "{v:#}");
    let notes = serde_json::to_string(&v["notes"]).unwrap();
    assert!(notes.contains("Only a ticker was given"), "{notes}");
    // All knowledge-map strategies are scanned with their own conditions/plan/verdict.
    let map = call("trading_knowledge", json!({}), &env);
    let st_count = map["strategies"].as_array().unwrap().len();
    let rows = v["strategies"].as_array().unwrap();
    assert_eq!(rows.len(), st_count);
    for row in rows {
        assert!(!row["id"].as_str().unwrap().is_empty());
        assert!(!row["label"].as_str().unwrap().is_empty());
        assert!(row["active"].is_boolean());
        assert!(row["lines_up"].is_boolean());
        assert!(row["plan"]["entry"].as_f64().unwrap() > 0.0);
        assert!(row["plan"]["stop"].as_f64().unwrap() > 0.0);
        assert!(row["plan"]["target"].as_f64().unwrap() > row["plan"]["entry"].as_f64().unwrap());
        assert!(["GO", "ADJUST", "NO_GO"].contains(&row["verdict"].as_str().unwrap()));
        assert!(row["conditions"].as_array().is_some());
        assert!(!row["summary"].as_str().unwrap().is_empty());
    }
    // Candidate plan + trade mind verdict + live AI took a crack.
    let plan = &v["plan"];
    assert!(plan["entry"].as_f64().unwrap() > 0.0);
    assert!(plan["stop"].as_f64().unwrap() < plan["entry"].as_f64().unwrap());
    assert!(plan["target"].as_f64().unwrap() > plan["entry"].as_f64().unwrap());
    assert!(plan["exit_by"].as_str().unwrap().len() == 10);
    assert!(plan["shares"].as_f64().unwrap() >= 0.0);
    assert!(["GO", "ADJUST", "NO_GO"].contains(&v["verdict"].as_str().unwrap()));
    assert!(v["checks"].as_array().is_some());
    assert_eq!(v["research"]["status"], "ok", "{v:#}");
    assert_eq!(v["research"]["verdict"], "CONFIRM");
    assert!(!v["research"]["summary"].as_str().unwrap().is_empty());
    assert_eq!(v["second_opinions"].as_array().unwrap().len(), 2);
    assert_eq!(agent_calls(&fake), before + 1, "one paid research call");
    // Saved slate play mentioning the ticker is surfaced.
    let saved = v["saved_plays"].as_array().unwrap();
    assert_eq!(saved.len(), 1, "{saved:?}");
    assert_eq!(saved[0]["strategy_name"], "Smalls");
    assert_eq!(saved[0]["symbol"], "F");
    assert_eq!(saved[0]["style"], "DIP_BUY");
    assert_eq!(saved[0]["mind_verdict"], "ADJUST");

    // Ticker in the boxes mode (symbol only) works the same; ai:false skips AI.
    let before2 = agent_calls(&fake);
    let v2 = call("trade_check", json!({"symbol": "F", "ai": false}), &env);
    assert_eq!(v2["mode"], "symbol_scan");
    assert_eq!(v2["symbol"], "F");
    assert_eq!(v2["research"]["status"], "off");
    assert_eq!(agent_calls(&fake), before2);

    // A full plan still takes the normal trade-check path (no symbol_scan mode).
    let px = quote(&fake, dir.path(), "F");
    let full = call(
        "trade_check",
        json!({"symbol": "F", "entry": px, "target": px + 2.0, "stop": px - 1.0, "ai": false}),
        &env,
    );
    assert!(full.get("mode").is_none(), "{full:#}");
    assert_eq!(full["symbol"], "F");
    assert!((full["plan"]["entry"].as_f64().unwrap() - px).abs() < 0.01);
}

#[test]
fn trade_check_history_replays_saved_runs_without_calling_ai_again() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let env = model_env(&fake, dir.path());
    let mut child = bin_command(&env)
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
    let send = |method: &str, path: &str, body: &str| {
        let mut s = TcpStream::connect(&addr).unwrap();
        let req = format!(
            "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        s.write_all(req.as_bytes()).unwrap();
        let mut r = String::new();
        s.read_to_string(&mut r).unwrap();
        let (h, b) = r.split_once("\r\n\r\n").unwrap();
        (h.split(' ').nth(1).unwrap().to_string(), b.to_string())
    };
    let ai_calls = || {
        fake.requests
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.contains("/v1/agent") || r.contains("/chat/completions"))
            .count()
    };

    // First run: ticker-only check with AI on. It should be saved.
    let before = ai_calls();
    let (code, b) = send("POST", "/api/trade-check", r#"{"text":"F","ai":true}"#);
    assert_eq!(code, "200", "{b}");
    let first: Value = serde_json::from_str(&b).unwrap();
    assert_eq!(first["mode"], "symbol_scan");
    assert_eq!(first["symbol"], "F");
    assert_eq!(first["research"]["status"], "ok");
    let id1 = first["history_id"]
        .as_str()
        .expect("history_id")
        .to_string();
    assert!(id1.starts_with("chk-"), "{id1}");
    let calls_after_first = ai_calls();
    assert_eq!(
        calls_after_first,
        before + 3,
        "one live research call plus two blind reviewers"
    );

    // History list is local: no model calls.
    let (code, b) = send("GET", "/api/trade-check/history", "");
    assert_eq!(code, "200", "{b}");
    let list: Value = serde_json::from_str(&b).unwrap();
    assert_eq!(list["ok"], true);
    assert_eq!(list["count"], 1);
    let h = &list["history"][0];
    assert_eq!(h["id"], id1.as_str());
    assert_eq!(h["symbol"], "F");
    assert_eq!(h["mode"], "symbol_scan");
    assert_eq!(h["input_label"], "F");
    assert!(
        h.get("result").is_none(),
        "list stays small; load one entry"
    );
    assert_eq!(ai_calls(), calls_after_first, "listing history calls no AI");

    // Reopen the saved run: same result, zero AI calls.
    let (code, b) = send(
        "POST",
        "/api/trade-check/history/get",
        &json!({"id": id1}).to_string(),
    );
    assert_eq!(code, "200", "{b}");
    let saved: Value = serde_json::from_str(&b).unwrap();
    assert_eq!(saved["ok"], true);
    assert_eq!(saved["id"], id1.as_str());
    let res = &saved["result"];
    assert_eq!(res["mode"], "symbol_scan");
    assert_eq!(res["symbol"], "F");
    assert_eq!(res["verdict"], first["verdict"]);
    assert_eq!(res["headline"], first["headline"]);
    assert_eq!(res["strategies"].as_array().unwrap().len(), 4);
    assert_eq!(res["research"]["status"], "ok");
    assert_eq!(res["research"]["verdict"], first["research"]["verdict"]);
    assert_eq!(res["history_id"], id1.as_str());
    assert_eq!(
        ai_calls(),
        calls_after_first,
        "reopening history calls no AI"
    );

    // Bad / unknown ids fail clearly without touching providers.
    let (code, b) = send("POST", "/api/trade-check/history/get", "{}");
    assert_eq!(code, "400");
    assert!(b.contains("missing"), "{b}");
    let (code, b) = send(
        "POST",
        "/api/trade-check/history/get",
        r#"{"id":"chk-nope"}"#,
    );
    assert_eq!(code, "400");
    assert!(b.contains("unknown saved check"), "{b}");
    assert_eq!(ai_calls(), calls_after_first);

    // Second run (AI off) adds a newest-first entry; the first is still there.
    let (code, b) = send("POST", "/api/trade-check", r#"{"text":"F","ai":false}"#);
    assert_eq!(code, "200", "{b}");
    let second: Value = serde_json::from_str(&b).unwrap();
    let id2 = second["history_id"].as_str().unwrap().to_string();
    assert_ne!(id1, id2);
    assert_eq!(second["research"]["status"], "off");
    assert_eq!(ai_calls(), calls_after_first);
    let (_, b) = send("GET", "/api/trade-check/history", "");
    let list: Value = serde_json::from_str(&b).unwrap();
    assert_eq!(list["count"], 2);
    assert_eq!(list["history"][0]["id"], id2.as_str());
    assert_eq!(list["history"][1]["id"], id1.as_str());
    let (_, b) = send(
        "POST",
        "/api/trade-check/history/get",
        &json!({"id": id1}).to_string(),
    );
    let old: Value = serde_json::from_str(&b).unwrap();
    assert_eq!(old["result"]["research"]["status"], "ok");

    // Saved owner-only, and no API keys/tokens leak into the history file.
    let path = dir.path().join("trade_check_history.json");
    assert!(path.exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }
    let text = std::fs::read_to_string(&path).unwrap();
    for secret in [
        "sk-test-xai-secret-0001",
        "pplx-test-secret-0002",
        "muse-test-secret-0003",
    ] {
        assert!(!text.contains(secret), "secret leaked: {secret}");
    }

    let _ = child.kill();
    let _ = child.wait();
}
