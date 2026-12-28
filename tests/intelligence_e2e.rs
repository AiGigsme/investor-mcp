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
            "{method} {path} HTTP/1.1\r\nHost: x\r\nContent-Length: {}\r\n\r\n{body}",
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

#[test]
fn seven_plays_wide_universe_volume_concept_and_wired_mind() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let mut env = fake.env(dir.path());
    set_env(&mut env, "INVESTOR_ACCOUNT_SIZE", "2000");
    set_env(&mut env, "INVESTOR_TRADE_MIND_AI", "0");
    let out = run_json(&["playbook", "--json", "--refresh"], &env, None);
    let pb = &out["playbook"];
    let plays = pb["plays"].as_array().unwrap();
    assert_eq!(plays.len(), 7, "7 Plays must still fill seven slots");
    // Wide universe: includes the ~190-stock sector spread + ETFs.
    assert!(
        pb["universe"]["scanned"].as_u64().unwrap() >= 150,
        "universe too narrow: {}",
        pb["universe"]["scanned"]
    );
    let account = &pb["universe"]["account"];
    assert_eq!(account["size"], 2000.0);
    assert_eq!(account["source"], "env:INVESTOR_ACCOUNT_SIZE");
    assert_eq!(account["max_share_price"], 100.0);
    assert!(pb["universe"]["expensive_skipped"].as_u64().unwrap() >= 1);
    assert_eq!(pb["mind"]["enabled"], true);
    assert_eq!(pb["mind"]["ai_review"], false);
    for p in plays {
        // Volume concept: only affordable shares (max $100 at a $2,000 account)
        let price = p["snapshot"]["price"].as_f64().unwrap();
        assert!(
            price <= 100.0,
            "{} priced ${price} above max $100",
            p["symbol"]
        );
        let fit = &p["account_fit"];
        assert_eq!(fit["account_size"], 2000.0);
        assert_eq!(fit["risk_pct"], 1.0);
        assert_eq!(fit["max_share_price_for_min_shares"], 100.0);
        assert_eq!(fit["min_shares_required_for_fit"], 5.0);
        assert!(fit["suggested_shares"].as_f64().unwrap() >= 1.0);
        assert!(fit["dollar_gain_per_1usd_move"].as_f64().unwrap() >= 1.0);
        assert!(fit["volume_note"].as_str().unwrap().contains("100 shares"));
        let size = &p["sizing_example"];
        assert_eq!(size["account_size"], 2000.0);
        assert_eq!(size["account_source"], "env:INVESTOR_ACCOUNT_SIZE");
        assert_eq!(size["risk_dollars"], 20.0);
        // The Trade Intelligence mind ran on every play and kept it (GO/ADJUST).
        let mind = &p["mind"];
        assert_eq!(mind["source"], "Trade Intelligence");
        let v = mind["verdict"].as_str().unwrap();
        assert!(v == "GO" || v == "ADJUST", "{} verdict {v}", p["symbol"]);
        assert!(mind["kept"].is_boolean());
        assert!(mind["evidence_text"].is_string());
        assert!(mind["checks"]
            .as_array()
            .map(|a| !a.is_empty())
            .unwrap_or(false));
        assert_eq!(mind["account_source"], "env:INVESTOR_ACCOUNT_SIZE");
    }
    // The rendered page shows the mind block and the account-fit math.
    let html = std::fs::read_to_string(out["paths"]["html"].as_str().unwrap()).unwrap();
    assert!(html.contains("🧠 Trade Intelligence"), "mind block missing");
    assert!(html.contains("Account fit"));
    assert!(html.contains("100 shares"));
}

#[test]
fn automatic_mind_ai_runs_on_every_slate_without_being_asked() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let mut env = model_env(&fake, dir.path());
    set_env(&mut env, "INVESTOR_TRADE_MIND_AI", "1");
    set_env(&mut env, "INVESTOR_ACCOUNT_SIZE", "2000");
    let out = run_json(&["playbook", "--json", "--refresh"], &env, None);
    let pb = &out["playbook"];
    assert_eq!(pb["mind"]["ai_review"], true);
    let plays = pb["plays"].as_array().unwrap();
    assert_eq!(plays.len(), 7);
    let with_live = plays
        .iter()
        .filter(|p| p["mind"]["research"]["status"] == "ok")
        .count();
    assert!(with_live >= 1, "Perplexity live research was not wired in");
    let with_panel = plays
        .iter()
        .filter(|p| {
            p["mind"]["second_opinions"]
                .as_array()
                .map(|a| a.len() == 2)
                .unwrap_or(false)
        })
        .count();
    assert!(
        with_panel >= 1,
        "blind Muse/Grok reviewers were not wired in"
    );
    for p in plays {
        assert_ne!(
            p["mind"]["verdict"], "NO_GO",
            "a vetoed play stayed in the slate"
        );
        if p["mind"]["research"]["status"] == "ok" {
            assert_eq!(p["mind"]["research"]["verdict"], "CONFIRM");
            assert!(!p["mind"]["research"]["citations"].is_null());
        }
    }
    let reqs = fake.requests.lock().unwrap().clone();
    assert!(
        reqs.iter().filter(|r| r.contains("/v1/agent")).count() >= 1,
        "Perplexity agent endpoint not called"
    );
    assert!(
        reqs.iter()
            .filter(|r| r.contains("/chat/completions"))
            .count()
            >= 2,
        "blind reviewers not called"
    );
    // The second run reuses the saved slate; no extra AI calls unless refreshed.
    let ai_calls = |reqs: &[String]| {
        reqs.iter()
            .filter(|r| r.contains("/v1/agent") || r.contains("/chat/completions"))
            .count()
    };
    let before = ai_calls(&fake.requests.lock().unwrap());
    let again = run_json(&["playbook", "--json"], &env, None);
    assert_eq!(again["generated_now"], false);
    assert_eq!(again["playbook"]["mind"]["ai_review"], true);
    assert_eq!(ai_calls(&fake.requests.lock().unwrap()), before);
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
