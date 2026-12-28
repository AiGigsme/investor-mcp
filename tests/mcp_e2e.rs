mod common;

use common::{last_close, market_router, run_bin, run_json, FakeServer};
use serde_json::{json, Value};
use std::collections::HashMap;
use tempfile::tempdir;

fn req(id: u64, method: &str, params: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string()
}

fn call(id: u64, name: &str, args: Value) -> String {
    req(id, "tools/call", json!({"name": name, "arguments": args}))
}

fn approx(actual: &Value, expected: f64, tol: f64) {
    let a = actual
        .as_f64()
        .unwrap_or_else(|| panic!("expected number, got {actual}"));
    assert!(
        (a - expected).abs() <= tol,
        "expected {expected} +/- {tol}, got {a}"
    );
}

fn responses(stdout: &str) -> Vec<Value> {
    stdout
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            serde_json::from_str::<Value>(l).unwrap_or_else(|e| panic!("bad JSON line {e}: {l}"))
        })
        .collect()
}

#[test]
fn mcp_stdio_full_tool_matrix_with_fake_sources() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let env = fake.env(dir.path());

    let notifications = [
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string(),
        json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": 99}})
            .to_string(),
    ];
    let lines: Vec<String> = vec![
        req(
            1,
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "0"}}),
        ),
        notifications[0].clone(),
        req(3, "ping", json!({})),
        req(4, "tools/list", json!({})),
        req(5, "resources/list", json!({})),
        req(6, "resources/read", json!({"uri": "investor://guide"})),
        req(7, "resources/templates/list", json!({})),
        call(
            8,
            "robinhood_quote",
            json!({"symbols": ["AAPL", "MSFT", "NOPE"]}),
        ),
        call(9, "robinhood_instrument", json!({"query": "apple"})),
        call(
            10,
            "robinhood_history",
            json!({"symbol": "AAPL", "span": "month", "limit": 3}),
        ),
        call(
            11,
            "robinhood_movers",
            json!({"direction": "up", "limit": 5}),
        ),
        call(
            12,
            "robinhood_option_expirations",
            json!({"symbol": "AAPL"}),
        ),
        call(13, "robinhood_trading_status", json!({})),
        call(14, "stock_analysis", json!({"symbol": "AAPL"})),
        call(
            15,
            "stock_scanner",
            json!({"symbols": ["AAPL", "MSFT"], "limit": 2}),
        ),
        call(
            16,
            "options_calculator",
            json!({"spot": 100, "strike": 105, "days_to_expiry": 45, "volatility": 0.3, "option_type": "call", "market_price": 4.0}),
        ),
        call(
            17,
            "backtest",
            json!({"symbol": "AAPL", "strategy": "sma_cross", "years": 2, "fast": 5, "slow": 20, "fee_bps": 5}),
        ),
        call(
            18,
            "risk_analysis",
            json!({"symbols": ["AAPL", "MSFT"], "benchmark": "SPY", "lookback_days": 120}),
        ),
        call(
            19,
            "position_size",
            json!({"account_size": 100000, "entry_price": 100, "stop_price": 95, "risk_pct": 1, "take_profit": 115}),
        ),
        call(20, "polymarket_scan", json!({"top": 1, "min_edge": 40})),
        call(
            21,
            "polymarket_orderbook",
            json!({"slug": "test-slug", "outcome": "YES"}),
        ),
        call(22, "kalshi_scan", json!({"top": 5, "min_edge": 25})),
        call(
            23,
            "stocktwits_sentiment",
            json!({"symbol": "AAPL", "limit": 30}),
        ),
        call(24, "market_pulse", json!({"limit": 2})),
        call(
            25,
            "catalyst_scan",
            json!({"symbols": ["AAPL"], "days": 7, "limit_per_symbol": 3}),
        ),
        call(
            26,
            "paper_buy",
            json!({"symbol": "AAPL", "notional": 1300, "note": "test thesis"}),
        ),
        call(27, "paper_portfolio", json!({})),
        call(28, "paper_sell", json!({"symbol": "AAPL", "quantity": 1})),
        call(29, "paper_history", json!({"limit": 10})),
        call(30, "paper_reset", json!({"initial_cash": 5000})),
        call(31, "paper_portfolio", json!({})),
        call(32, "not_a_real_tool", json!({})),
        call(33, "robinhood_quote", json!({})),
        call(34, "robinhood_quote", json!("not-an-object")),
        req(35, "totally/unknown", json!({})),
        "{this is not json".to_string(),
        notifications[1].clone(),
    ];
    let input = lines.join("\n") + "\n";
    let (code, stdout, stderr) = run_bin(&["serve", "--quiet"], &env, Some(&input));
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(
        stderr.trim().is_empty(),
        "quiet serve should not log: {stderr}"
    );
    let out = responses(&stdout);
    assert_eq!(
        out.len(),
        lines.len() - notifications.len(),
        "one response per request (notifications get none)"
    );
    let mut by_id: HashMap<u64, &Value> = HashMap::new();
    for msg in &out {
        if let Some(id) = msg["id"].as_u64() {
            by_id.insert(id, msg);
        }
    }
    assert_eq!(out.last().unwrap()["id"], Value::Null);
    assert_eq!(out.last().unwrap()["error"]["code"], -32700);

    // initialize
    let init = &by_id[&1]["result"];
    assert_eq!(init["protocolVersion"], "2025-06-18");
    assert_eq!(init["serverInfo"]["name"], "investor-mcp");
    assert_eq!(init["serverInfo"]["version"], env!("CARGO_PKG_VERSION"));
    assert!(init["instructions"]
        .as_str()
        .unwrap()
        .contains("NEVER places real trades"));
    assert!(init["capabilities"]["tools"].is_object());
    assert!(init["capabilities"]["resources"].is_object());

    // ping / tools / resources
    assert_eq!(by_id[&3]["result"], json!({}));
    let tools = by_id[&4]["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 37);
    let by_name: HashMap<&str, &Value> = tools
        .iter()
        .map(|t| (t["name"].as_str().unwrap(), t))
        .collect();
    assert_eq!(
        by_name["robinhood_quote"]["annotations"]["readOnlyHint"],
        true
    );
    assert_eq!(by_name["paper_buy"]["annotations"]["readOnlyHint"], false);
    assert_eq!(
        by_name["paper_buy"]["annotations"]["destructiveHint"],
        false
    );
    assert_eq!(by_name["paper_buy"]["annotations"]["openWorldHint"], true);
    assert_eq!(
        by_name["paper_reset"]["annotations"]["destructiveHint"],
        true
    );
    assert_eq!(by_name["backtest"]["annotations"]["openWorldHint"], true);
    assert_eq!(
        by_name["robinhood_quote"]["inputSchema"]["required"],
        json!(["symbols"])
    );
    assert!(by_name["polymarket_scan"]["description"]
        .as_str()
        .unwrap()
        .contains("Heuristic"));

    let resources = by_id[&5]["result"]["resources"].as_array().unwrap();
    assert_eq!(resources.len(), 6);
    let guide = by_id[&6]["result"]["contents"][0]["text"].as_str().unwrap();
    assert!(
        guide.contains("approval-gated AI Stock Manager")
            && guide.contains("research/paper MCP tools never place orders")
    );
    assert_eq!(by_id[&7]["result"]["resourceTemplates"], json!([]));

    // robinhood_quote
    let q = &by_id[&8]["result"];
    assert_eq!(q["isError"], false);
    let sc = &q["structuredContent"];
    assert_eq!(sc["quotes"].as_array().unwrap().len(), 2);
    assert_eq!(sc["missing"], json!(["NOPE"]));
    approx(&sc["quotes"][0]["price"], last_close("AAPL", 260), 1e-3);
    assert_eq!(sc["quotes"][0]["symbol"], "AAPL");
    assert_eq!(sc["quotes"][1]["symbol"], "MSFT");
    assert!(q["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("\"symbol\": \"AAPL\""));

    // robinhood_instrument
    let inst = &by_id[&9]["result"]["structuredContent"];
    assert_eq!(inst["results"][0]["symbol"], "AAPL");
    assert_eq!(inst["results"][0]["exchange"], "XNAS");
    assert_eq!(inst["results"][0]["fractional_tradability"], "tradable");

    // robinhood_history
    let hist = &by_id[&10]["result"]["structuredContent"];
    assert_eq!(hist["total_bars"], 260);
    assert_eq!(hist["returned"], 3);
    assert_eq!(hist["bars"].as_array().unwrap().len(), 3);
    approx(&hist["bars"][2]["close"], last_close("AAPL", 260), 1e-3);

    // movers
    let mv = &by_id[&11]["result"]["structuredContent"];
    assert_eq!(mv["movers"][0]["symbol"], "AAPL");
    approx(&mv["movers"][0]["percent_change"], 3.25, 1e-9);

    // option expirations
    let ex = &by_id[&12]["result"]["structuredContent"];
    assert_eq!(ex["expiration_dates"], json!(["2027-01-15", "2027-02-19"]));
    assert_eq!(ex["chain_id"], "chain-aapl");

    // official Robinhood trading MCP probe
    let ts = &by_id[&13]["result"]["structuredContent"];
    assert_eq!(ts["reachable"], true);
    assert_eq!(ts["auth_required"], true);
    assert_eq!(ts["http_status"], 401);
    assert_eq!(
        ts["oauth"]["protected_resource"]["scopes_supported"],
        json!(["internal"])
    );
    assert!(ts["oauth"]["authorization_server"]["issuer"]
        .as_str()
        .unwrap()
        .ends_with("/mcp/trading"));
    assert!(ts["www_authenticate"]
        .as_str()
        .unwrap()
        .contains("resource_metadata="));
    assert_eq!(ts["token_env_present"], false);

    // stock_analysis
    let sa = &by_id[&14]["result"]["structuredContent"];
    assert_eq!(sa["symbol"], "AAPL");
    assert!(
        sa["edge_score"].as_f64().unwrap() >= 0.0 && sa["edge_score"].as_f64().unwrap() <= 100.0
    );
    approx(&sa["fundamentals"]["pe_ratio"], 30.5, 1e-9);
    assert!(sa["trend"]["sma20"].as_f64().unwrap() > 0.0);
    assert_eq!(sa["data"]["bars"], 260);
    assert!(sa["note"].as_str().unwrap().contains("not a forecast"));

    // stock_scanner
    let scan = &by_id[&15]["result"]["structuredContent"];
    let picks = scan["picks"].as_array().unwrap();
    assert_eq!(picks.len(), 2);
    assert!(picks[0]["edge_score"].as_f64().unwrap() >= picks[1]["edge_score"].as_f64().unwrap());
    assert_eq!(scan["scanned"], 2);

    // options calculator
    let opt = &by_id[&16]["result"]["structuredContent"];
    approx(&opt["options"]["call"]["price_per_share"], 2.4194, 0.01);
    approx(
        &opt["options"]["call"]["implied_volatility_from_market_price"]["implied_volatility"],
        0.4177,
        0.01,
    );
    assert!(opt["options"].get("put").is_none());

    // backtest
    let bt = &by_id[&17]["result"]["structuredContent"];
    assert_eq!(bt["symbol"], "AAPL");
    assert_eq!(bt["strategy"], "sma_cross");
    assert!(bt["metrics"]["final_equity"].as_f64().unwrap() > 0.0);
    assert!(bt["metrics"]["trades"].as_u64().unwrap() >= 1);
    assert!(!bt["trades"].as_array().unwrap().is_empty());
    assert_eq!(bt["data"]["bars"], 260);
    assert_eq!(bt["parameters"]["fee_bps_per_side"], 5.0);

    // risk analysis
    let risk = &by_id[&18]["result"]["structuredContent"];
    assert_eq!(risk["symbols"], json!(["AAPL", "MSFT"]));
    assert_eq!(risk["assets"].as_array().unwrap().len(), 2);
    let rc_sum: f64 = risk["assets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["risk_contribution_pct"].as_f64().unwrap())
        .sum();
    approx(&json!(rc_sum), 100.0, 0.5);
    assert!(
        risk["metrics"]["annualized_volatility_pct"]
            .as_f64()
            .unwrap()
            > 0.0
    );
    assert!(risk["metrics"]["beta_vs_benchmark"].as_f64().is_some());
    assert_eq!(risk["using_paper_portfolio"], false);

    // position size
    let ps = &by_id[&19]["result"]["structuredContent"];
    assert_eq!(ps["shares"], 200.0);
    assert_eq!(ps["risk_reward_ratio"], 3.0);
    assert_eq!(ps["position_pct_of_account"], 20.0);

    // polymarket scan
    let pm = &by_id[&20]["result"]["structuredContent"];
    assert_eq!(pm["markets_fetched"], 2);
    assert_eq!(pm["picks"].as_array().unwrap().len(), 1);
    let pick = &pm["picks"][0];
    assert_eq!(pick["slug"], "test-event");
    assert_eq!(pick["signal"], "STRONG");
    assert!(pick["edge_score"].as_f64().unwrap() > 80.0);
    assert_eq!(pick["best_side"], "YES");

    // polymarket orderbook
    let ob = &by_id[&21]["result"]["structuredContent"];
    approx(&ob["best_bid"], 0.44, 1e-9);
    approx(&ob["best_ask"], 0.46, 1e-9);
    approx(&ob["spread"], 0.02, 1e-9);
    approx(
        &ob["book_imbalance_bid_share"],
        1500.0 / (1500.0 + 1500.0),
        1e-9,
    );
    assert_eq!(ob["question"], "Will the test event happen?");
    assert_eq!(ob["outcome"], "Yes");
    assert_eq!(ob["bids"].as_array().unwrap().len(), 2);

    // kalshi scan
    let ks = &by_id[&22]["result"]["structuredContent"];
    let kp = ks["picks"].as_array().unwrap();
    assert_eq!(kp.len(), 1);
    assert_eq!(kp[0]["ticker"], "TESTEVENT-YES");
    assert_eq!(kp[0]["signal"], "STRONG");
    approx(&kp[0]["edge_score"], 71.0, 0.6);
    assert_eq!(kp[0]["category"], "Science and Technology");
    assert_eq!(kp[0]["breakdown"]["time_factor"], 1.0);

    // stocktwits sentiment
    let sent = &by_id[&23]["result"]["structuredContent"];
    assert_eq!(sent["symbol"], "AAPL");
    assert_eq!(sent["messages_analyzed"], 3);
    assert_eq!(sent["counts"]["explicit_bullish"], 1);
    assert_eq!(sent["counts"]["inferred_bearish"], 1);
    assert_eq!(sent["counts"]["neutral"], 1);
    // (1.0 - 0.7) / 1.7 = 0.176
    approx(&sent["score"], 0.176, 0.002);
    assert_eq!(sent["label"], "NEUTRAL");

    // market pulse
    let mp = &by_id[&24]["result"]["structuredContent"];
    assert_eq!(mp["gainers"][0]["symbol"], "AAPL");
    assert_eq!(mp["losers"][0]["symbol"], "MSFT");
    assert_eq!(mp["social_trending"][0]["symbol"], "AAPL");

    // catalyst scan (junk quote page filtered out)
    let cat = &by_id[&25]["result"]["structuredContent"];
    let cr = &cat["results"][0];
    assert_eq!(cr["symbol"], "AAPL");
    assert_eq!(cr["headline_count"], 3);
    let titles: Vec<&str> = cr["headlines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["title"].as_str().unwrap())
        .collect();
    assert!(!titles.iter().any(|t| t.contains("META_TITLE_QUOTE")));
    assert!(titles[0].contains("Apple beats earnings"));
    assert_eq!(cr["headlines"][0]["tone"], 1);
    assert_eq!(cr["headlines"][1]["tone"], -1);
    assert!(cr["catalyst_counts"]["EARNINGS"].as_u64().unwrap() >= 1);
    assert_eq!(cr["tone_label"], "NEUTRAL"); // +1, -1, 0 => avg 0

    // paper buy / portfolio / sell / history
    let buy = &by_id[&26]["result"]["structuredContent"];
    assert_eq!(buy["status"], "filled_simulated");
    let ask = last_close("AAPL", 260) + 0.05;
    approx(&buy["fill_price"], ask, 1e-3);
    approx(&buy["notional"], 1300.0, 0.01);
    approx(&buy["quantity"], 1300.0 / ask, 0.0001);
    approx(&buy["cash_after"], 98700.0, 0.01);
    assert_eq!(buy["note"], "test thesis");
    assert!(buy["disclaimer"]
        .as_str()
        .unwrap()
        .contains("no real order"));

    let pf = &by_id[&27]["result"]["structuredContent"];
    assert_eq!(pf["positions_count"], 1);
    assert_eq!(pf["positions"][0]["symbol"], "AAPL");
    assert_eq!(pf["positions"][0]["price_source"], "robinhood_live");
    approx(
        &pf["total_equity"],
        100000.0 - 1300.0 + 1300.0 / ask * last_close("AAPL", 260),
        0.05,
    );
    assert!(pf["total_unrealized_pnl"].as_f64().unwrap() < 0.0); // marked below ask

    let sell = &by_id[&28]["result"]["structuredContent"];
    assert_eq!(sell["action"], "SELL");
    let bid = last_close("AAPL", 260) - 0.07;
    approx(&sell["fill_price"], bid, 1e-3);
    assert_eq!(sell["quantity"], 1.0);
    assert!(sell["realized_pnl"].as_f64().unwrap() < 0.0);
    approx(&sell["remaining_quantity"], 1300.0 / ask - 1.0, 0.0001);

    let ph = &by_id[&29]["result"]["structuredContent"];
    assert_eq!(ph["total_trades"], 2);
    assert_eq!(ph["trades"][0]["side"], "SELL");
    assert_eq!(ph["trades"][1]["side"], "BUY");
    assert_eq!(ph["stats"]["closed_trades"], 1);

    let reset = &by_id[&30]["result"]["structuredContent"];
    assert_eq!(reset["status"], "reset");
    assert_eq!(reset["initial_cash"], 5000.0);
    assert_eq!(reset["previous"]["positions_cleared"], 1);
    assert_eq!(reset["previous"]["trades_cleared"], 2);

    let pf2 = &by_id[&31]["result"]["structuredContent"];
    assert_eq!(pf2["initial_cash"], 5000.0);
    assert_eq!(pf2["total_equity"], 5000.0);
    assert_eq!(pf2["positions_count"], 0);

    // error semantics
    assert_eq!(by_id[&32]["error"]["code"], -32602);
    assert!(by_id[&32].get("result").is_none());
    let bad_args = &by_id[&33]["result"];
    assert_eq!(bad_args["isError"], true);
    assert!(bad_args["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("symbols"));
    assert_eq!(by_id[&34]["result"]["isError"], true);
    assert_eq!(by_id[&35]["error"]["code"], -32601);

    // state file permissions
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(dir.path().join("paper.json"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }
}

#[test]
fn protocol_version_negotiation_and_resource_errors() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let env = fake.env(dir.path());
    let lines = [
        req(1, "initialize", json!({"protocolVersion": "2024-11-05"})),
        req(2, "initialize", json!({"protocolVersion": "1999-01-01"})),
        req(3, "resources/read", json!({"uri": "investor://missing"})),
        req(4, "resources/read", json!({})),
        // Batch request: one request + one notification -> array with a single response.
        json!([
            {"jsonrpc": "2.0", "id": 5, "method": "ping"},
            {"jsonrpc": "2.0", "method": "notifications/initialized"}
        ])
        .to_string(),
    ];
    let input = lines.join("\n") + "\n";
    let (code, stdout, stderr) = run_bin(&["serve", "--quiet"], &env, Some(&input));
    assert_eq!(code, 0, "stderr: {stderr}");
    let out = responses(&stdout);
    assert_eq!(out.len(), 5);
    assert_eq!(out[0]["result"]["protocolVersion"], "2024-11-05");
    assert_eq!(out[1]["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(out[2]["error"]["code"], -32002);
    assert_eq!(out[3]["error"]["code"], -32602);
    assert_eq!(out[4][0]["id"], 5);
    assert_eq!(out[4][0]["result"], json!({}));
}

#[test]
fn paper_state_persists_across_processes() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let env = fake.env(dir.path());

    let buy = run_json(
        &["call", "paper_buy", r#"{"symbol":"AAPL","quantity":10}"#],
        &env,
        None,
    );
    let ask = last_close("AAPL", 260) + 0.05;
    approx(&buy["fill_price"], ask, 1e-3);
    approx(&buy["cash_after"], 100000.0 - 10.0 * ask, 0.01);

    let pf = run_json(&["call", "paper_portfolio"], &env, None);
    assert_eq!(pf["positions_count"], 1);
    assert_eq!(pf["positions"][0]["quantity"], 10.0);

    let sell = run_json(&["call", "paper_sell", r#"{"symbol":"AAPL"}"#], &env, None);
    assert_eq!(sell["remaining_quantity"], 0.0);
    let bid = last_close("AAPL", 260) - 0.07;
    approx(&sell["realized_pnl"], 10.0 * (bid - ask), 0.02);

    let pf2 = run_json(&["call", "paper_portfolio"], &env, None);
    assert_eq!(pf2["positions_count"], 0);
    approx(&pf2["cash"], 100000.0 + 10.0 * (bid - ask), 0.05);
    approx(&pf2["total_realized_pnl"], 10.0 * (bid - ask), 0.02);

    let hist = run_json(&["call", "paper_history", r#"{"limit":1}"#], &env, None);
    assert_eq!(hist["total_trades"], 2);
    assert_eq!(hist["returned"], 1);
    assert_eq!(hist["trades"][0]["side"], "SELL");

    // Overselling is refused with exit code 1 and an explanatory error.
    let (code, _out, err) = run_bin(
        &["call", "paper_sell", r#"{"symbol":"AAPL","quantity":1}"#],
        &env,
        None,
    );
    assert_eq!(code, 1);
    assert!(err.contains("no paper position"), "{err}");

    let state: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.path().join("paper.json")).unwrap())
            .unwrap();
    assert_eq!(state["version"], 1);
    assert_eq!(state["positions"], json!({}));
}

#[test]
fn cli_commands_and_error_codes() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let env = fake.env(dir.path());

    // doctor probes all sources and the official MCP endpoint.
    let (code, out, err) = run_bin(&["doctor"], &env, None);
    assert_eq!(code, 0, "stdout:\n{out}\nstderr:\n{err}");
    assert!(out.contains("[ok]   Robinhood public quotes: AAPL"));
    assert!(out.contains(
        "[ok]   Official Robinhood Trading MCP: reachable, auth_required=true, oauth_metadata=ok"
    ));
    assert!(out.contains("[ok]   Polymarket Gamma: 2 market(s) returned"));
    assert!(out.contains("[ok]   Kalshi public API: 1 event(s) returned"));
    assert!(out.contains("[ok]   StockTwits trending: 2 symbol(s) returned"));
    assert!(out.contains("[ok]   Google News RSS: 4 item(s)"));
    assert!(out.contains("paper state: ok"));

    // tools --json
    let (code, out, _) = run_bin(&["tools", "--json"], &env, None);
    assert_eq!(code, 0);
    let defs: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(defs.as_array().unwrap().len(), 37);

    // resources
    let (code, out, _) = run_bin(&["resources"], &env, None);
    assert_eq!(code, 0);
    assert!(out.contains("investor://guide"));
    assert!(out.contains("investor://robinhood"));
    let (code, out, _) = run_bin(&["resource", "investor://methodology"], &env, None);
    assert_eq!(code, 0);
    assert!(out.contains("Poly Edge Scanner") || out.contains("polyedgescanner.com"));

    // direct call success
    let v = run_json(
        &["call", "robinhood_quote", r#"{"symbols":["AAPL"]}"#],
        &env,
        None,
    );
    approx(&v["quotes"][0]["price"], last_close("AAPL", 260), 1e-3);

    // direct call scanner
    let scan = run_json(
        &[
            "call",
            "stock_scanner",
            r#"{"symbols":["AAPL","MSFT"],"limit":1}"#,
        ],
        &env,
        None,
    );
    assert_eq!(scan["picks"].as_array().unwrap().len(), 1);

    // CLI failures
    let (code, _, err) = run_bin(&["call", "robinhood_quote", "{not json"], &env, None);
    assert_eq!(code, 2);
    assert!(err.contains("invalid JSON arguments"), "{err}");
    let (code, _, err) = run_bin(&["call", "robinhood_quote", "[]"], &env, None);
    assert_eq!(code, 2);
    assert!(err.contains("must be a JSON object"), "{err}");
    let (code, _, err) = run_bin(&["call", "not_a_tool", "{}"], &env, None);
    assert_eq!(code, 1);
    assert!(err.contains("unknown tool"), "{err}");
    let (code, _, _err) = run_bin(&["call", "robinkhood_quote", "{}"], &env, None);
    assert_eq!(code, 1);
    let (code, _, err) = run_bin(
        &["call", "stock_analysis", r#"{"symbol":"ZZZZ"}"#],
        &env,
        None,
    );
    assert_eq!(code, 1);
    assert!(
        err.contains("no quote") || err.contains("not found"),
        "{err}"
    );

    // bad args file + version + help
    let (code, _, err) = run_bin(
        &["call", "paper_buy", "--args-file", "/nonexistent/args.json"],
        &env,
        None,
    );
    assert_eq!(code, 2);
    assert!(err.contains("could not read arguments file"), "{err}");
    let (code, out, _) = run_bin(&["version"], &env, None);
    assert_eq!(code, 0);
    assert!(out.contains(env!("CARGO_PKG_VERSION")));
    let (code, out, _) = run_bin(&["help"], &env, None);
    assert_eq!(code, 0);
    assert!(out.contains("USAGE"));

    // Environment HOME override is honored by paper_reset.
    let reset = run_json(
        &["call", "paper_reset", r#"{"initial_cash":2500}"#],
        &env,
        None,
    );
    assert_eq!(reset["initial_cash"], 2500.0);
    let pf = run_json(&["call", "paper_portfolio"], &env, None);
    assert_eq!(pf["total_equity"], 2500.0);
}
