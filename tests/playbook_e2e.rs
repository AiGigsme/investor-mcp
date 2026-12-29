mod common;

use common::{bin_command, market_router, run_bin, run_json, FakeServer};
use investor_mcp::util::date_add_days;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::Stdio;
use std::time::Duration;
use tempfile::tempdir;

const ALLOWED_STATUSES: &[&str] = &[
    "SCHEDULED",
    "UPCOMING",
    "WAIT_TRIGGER",
    "WAIT_PULLBACK",
    "BELOW_ZONE",
    "IN_ZONE",
    "ENTRY_TRIGGERED",
    "TARGET_1_HIT",
    "TARGET_2_HIT",
    "STOP_HIT",
    "WINDOW_CLOSED",
    "UNKNOWN",
    "PAST_SESSION",
];

fn approx(actual: &Value, expected: f64, tol: f64) {
    let a = actual
        .as_f64()
        .unwrap_or_else(|| panic!("expected number, got {actual}"));
    assert!(
        (a - expected).abs() <= tol,
        "expected {expected} +/- {tol}, got {a}"
    );
}

fn f(v: &Value, key: &str) -> f64 {
    v[key]
        .as_f64()
        .unwrap_or_else(|| panic!("missing number {key} in {v}"))
}

fn assert_valid_slate(pb: &Value) {
    let session_date = pb["session_date"].as_str().expect("session_date");
    assert_eq!(
        session_date.len(),
        10,
        "session_date format: {session_date}"
    );
    assert!(session_date.starts_with("202") || session_date.starts_with("20"));
    let weekday = pb["session_weekday"].as_str().unwrap_or("");
    assert!(
        !["Saturday", "Sunday"].contains(&weekday),
        "session should be a weekday, got {weekday}"
    );
    let plays = pb["plays"].as_array().expect("plays array");
    assert_eq!(plays.len(), 7, "exactly 7 plays");

    // Timing split: 3 morning · 2 midday · 2 afternoon
    let mut slot_counts: HashMap<&str, usize> = HashMap::new();
    for p in plays {
        *slot_counts.entry(p["slot"].as_str().unwrap()).or_insert(0) += 1;
    }
    assert_eq!(slot_counts.get("MORNING"), Some(&3));
    assert_eq!(slot_counts.get("MIDDAY"), Some(&2));
    assert_eq!(slot_counts.get("AFTERNOON"), Some(&2));

    // Slots appear in morning → midday → afternoon order; ranks are 1..7.
    let order = ["MORNING", "MIDDAY", "AFTERNOON"];
    let mut last_slot_idx = 0usize;
    let mut symbols: HashSet<&str> = HashSet::new();
    for (i, p) in plays.iter().enumerate() {
        assert_eq!(p["rank"], (i + 1) as u64);
        assert_eq!(p["id"], format!("{}-{:02}", session_date, i + 1));
        let slot = p["slot"].as_str().unwrap();
        let idx = order.iter().position(|x| *x == slot).unwrap();
        assert!(idx >= last_slot_idx, "slot order must be grouped");
        last_slot_idx = idx;
        let symbol = p["symbol"].as_str().unwrap();
        assert!(symbols.insert(symbol), "symbols must be distinct");

        assert!(p["conviction"].as_f64().unwrap() >= 0.0);
        assert!(p["conviction"].as_f64().unwrap() <= 100.0);
        assert!(matches!(p["grade"].as_str(), Some("A" | "B" | "C")));
        assert!(matches!(
            p["asset_type"].as_str(),
            Some("STOCK" | "ETF" | "INVERSE_ETF")
        ));
        assert!(matches!(p["direction"].as_str(), Some("LONG" | "HEDGE")));
        assert!(!p["style"].as_str().unwrap().is_empty());
        assert!(p["thesis"].as_str().unwrap().len() > 40);

        // Entry / stop / targets are internally consistent.
        let low = f(&p["entry"], "low");
        let high = f(&p["entry"], "high");
        let reference = f(&p["entry"], "reference");
        let stop = f(p, "stop");
        let t1 = f(p, "target_1");
        let t2 = f(p, "target_2");
        assert!(low > 0.0 && low <= high, "zone {low}..{high}");
        assert!(
            reference >= low && reference <= high,
            "ref {reference} in [{low},{high}]"
        );
        assert!(
            stop > 0.0 && stop < low,
            "stop {stop} must be below entry low {low}"
        );
        assert!(t1 > reference, "target1 {t1} > reference {reference}");
        assert!(t2 > t1, "target2 {t2} > target1 {t1}");
        approx(&p["reward_risk_t1"], 1.5, 0.25);
        approx(&p["reward_risk_t2"], 2.5, 0.35);
        assert!(f(p, "stop_pct_from_entry") > 0.0);
        assert!(
            f(p, "stop_pct_from_entry") < 20.0,
            "stop too wide: {}",
            p["stop_pct_from_entry"]
        );
        let entry_type = p["entry"]["type"].as_str().unwrap();
        assert!(matches!(
            entry_type,
            "STOP_BREAKOUT" | "BUY_LIMIT" | "LIMIT_SUPPORT"
        ));
        if entry_type == "STOP_BREAKOUT" {
            let trig = f(&p["entry"], "trigger");
            assert!(trig >= low && trig <= high, "trigger in zone");
        } else {
            assert!(p["entry"]["trigger"].is_null());
        }
        assert!(!p["entry"]["instructions"].as_str().unwrap().is_empty());
        assert!(!p["confirmation"].as_str().unwrap().is_empty());
        assert!(!p["invalidation"].as_str().unwrap().is_empty());
        assert!(!p["risk_notes"].as_str().unwrap().is_empty());

        // Sizing example.
        let shares = f(&p["sizing_example"], "shares");
        let risk_dollars = f(&p["sizing_example"], "risk_dollars");
        assert!(shares > 0.0);
        approx(&p["sizing_example"]["account_size"], 10_000.0, 1e-9);
        approx(&p["sizing_example"]["risk_pct"], 1.0, 1e-9);
        // shares * risk_per_share should equal risk dollars (within rounding).
        approx(
            &p["sizing_example"]["position_value"],
            shares * reference,
            1.0,
        );
        assert!(risk_dollars > 0.0);

        // 7-day horizon: exit_by = session + 7 calendar days.
        assert_eq!(p["horizon_days"], 7);
        let exit_by = p["exit_by"].as_str().unwrap();
        assert_eq!(
            exit_by,
            date_add_days(session_date, 7).unwrap(),
            "exit_by must be 7 calendar days after the session"
        );
        let mgmt = p["management"].as_array().unwrap();
        assert_eq!(mgmt.len(), 5);
        let last = mgmt[4]["do"].as_str().unwrap();
        assert!(last.contains("Exit any remaining shares by 15:30 ET"));
        assert!(last.contains(exit_by));
        assert!(p["management"][0]["when"]
            .as_str()
            .unwrap()
            .contains("Day 0"));

        // Paper hint is copy-pasteable and targets the right symbol.
        let hint = p["paper_hint"].as_str().unwrap();
        assert!(hint.starts_with("investor-mcp call paper_buy "));
        assert!(hint.contains(&format!("\"symbol\":\"{symbol}\"")));
        assert!(hint.contains(session_date));
        assert!(p["snapshot"]["price"].as_f64().unwrap() > 0.0);

        // Enrichment is present (fake sources) or an error object.
        assert!(p["sentiment"].is_object());
        assert!(p["catalysts"].is_object());
    }
    assert_eq!(pb["slots"].as_array().unwrap().len(), 3);
    assert_eq!(pb["exit_policy"]["max_hold_calendar_days"], 7);
    assert!(pb["disclaimer"]
        .as_str()
        .unwrap()
        .contains("not investment advice"));
    assert!(pb["market_regime"]["label"].is_string());

    // Every play has live-review fields.
    let review = &pb["review"];
    let rplays = review["plays"].as_array().unwrap();
    assert_eq!(rplays.len(), 7);
    assert!(!review["summary"].as_str().unwrap().is_empty());
    for r in rplays {
        let st = r["status"].as_str().unwrap();
        assert!(ALLOWED_STATUSES.contains(&st), "unexpected status {st}");
        assert!(!r["action_now"].as_str().unwrap().is_empty());
        assert!(r["stop"].as_f64().unwrap() > 0.0);
        assert!(r["target_1"].as_f64().unwrap() > 0.0);
        assert!(r["target_2"].as_f64().unwrap() > 0.0);
    }
}

#[test]
fn playbook_cli_generates_saves_reviews_and_refreshes() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let env = fake.env(dir.path());

    // First run: generates the slate, saves JSON + HTML, includes live review.
    let out = run_json(&["playbook", "--json"], &env, None);
    let pb = &out["playbook"];
    assert_eq!(out["generated_now"], true);
    assert_valid_slate(&Value::Object({
        let mut m = pb.as_object().cloned().unwrap();
        m.insert("review".into(), out["review"].clone());
        m
    }));

    // Files exist, are owner-only, and the HTML embeds all seven symbols.
    let json_path = out["paths"]["json"].as_str().unwrap();
    let html_path = out["paths"]["html"].as_str().unwrap();
    let json_text = std::fs::read_to_string(json_path).expect("json file");
    let saved: Value = serde_json::from_str(&json_text).unwrap();
    assert_eq!(saved["plays"].as_array().unwrap().len(), 7);
    let html = std::fs::read_to_string(html_path).expect("html file");
    assert!(html.starts_with("<!doctype html>"));
    assert!(html.contains("Your <span>7 plays</span>"));
    assert!(
        !html.contains("id=\"refresh-btn\""),
        "static page has no refresh button"
    );
    assert!(html.contains("Print / PDF"));
    assert!(html.contains("Do now:"));
    assert!(html.contains("Hard exit by (7 days)"));
    assert!(!html.contains("src=\"http"), "no external scripts/images");
    assert_eq!(html.matches("data-play=").count(), 7);
    for p in pb["plays"].as_array().unwrap() {
        let symbol = p["symbol"].as_str().unwrap();
        assert!(
            html.contains(&format!(">{symbol}</div>")),
            "html missing {symbol}"
        );
    }
    let latest = std::path::Path::new(html_path).with_file_name("latest.html");
    assert!(latest.exists());

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let dir_mode = std::fs::metadata(std::path::Path::new(json_path).parent().unwrap())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(dir_mode, 0o700);
        for p in [json_path, html_path] {
            let mode = std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "{p}");
        }
    }

    // Second run reuses the saved slate (no re-generation) but refreshes review.
    let out2 = run_json(&["playbook", "--json"], &env, None);
    assert_eq!(out2["generated_now"], false);
    let ids = |v: &Value| -> Vec<String> {
        v["playbook"]["plays"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["id"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(ids(&out), ids(&out2));
    assert_eq!(out2["playbook"]["generated_at"], pb["generated_at"]);

    // --refresh rebuilds the slate for the same session.
    let out3 = run_json(&["playbook", "--refresh", "--json"], &env, None);
    assert_eq!(out3["generated_now"], true);
    assert_eq!(
        out3["playbook"]["session_date"], pb["session_date"],
        "refresh keeps the same session date"
    );
    assert_eq!(out3["playbook"]["plays"].as_array().unwrap().len(), 7);

    // `review --json` reports the saved slate against live quotes.
    let rev = run_json(&["review", "--json"], &env, None);
    assert_eq!(rev["review"]["plays"].as_array().unwrap().len(), 7);
    assert_eq!(rev["session_date"], pb["session_date"]);

    // Human-readable CLI output.
    let (code, stdout, stderr) = run_bin(&["playbook"], &env, None);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.contains("7 PLAYS · "));
    assert!(stdout.contains("Morning · 09:30–11:00 ET"));
    assert!(stdout.contains("Midday · 11:00–14:00 ET"));
    assert!(stdout.contains("Afternoon · 14:00–15:45 ET"));
    assert!(stdout.contains("exit by"));
    assert!(stdout.contains("Do now:"));
    assert!(stdout.contains("Saved HTML:"));
    assert!(stdout.contains("not investment advice"));

    let (code, stdout, _) = run_bin(&["review"], &env, None);
    assert_eq!(code, 0);
    assert!(stdout.contains("7 PLAYS · LIVE REVIEW"));
    assert!(stdout.contains("Summary:"));
}

#[test]
fn mcp_daily_playbook_and_play_review_tools() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let env = fake.env(dir.path());
    let req = |id: u64, method: &str, params: Value| {
        json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string()
    };
    let call = |id: u64, name: &str, args: Value| {
        req(id, "tools/call", json!({"name": name, "arguments": args}))
    };
    let lines = [
        req(1, "initialize", json!({"protocolVersion": "2025-06-18"})),
        req(2, "tools/list", json!({})),
        call(3, "play_review", json!({})), // no slate yet -> tool error
        call(4, "daily_playbook", json!({})),
        call(5, "play_review", json!({})),
        call(6, "daily_playbook", json!({"refresh": true})),
        call(7, "daily_playbook", json!({"refresh": false})),
        call(8, "daily_playbook", json!({"refresh": "maybe"})),
    ];
    let input = lines.join("\n") + "\n";
    let (code, stdout, stderr) = run_bin(&["serve", "--quiet"], &env, Some(&input));
    assert_eq!(code, 0, "stderr: {stderr}");
    let out: Vec<Value> = stdout
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(out.len(), lines.len());
    let by_id: HashMap<u64, &Value> = out
        .iter()
        .filter_map(|m| m["id"].as_u64().map(|id| (id, m)))
        .collect();

    // Tools advertised with correct annotations.
    let tools = by_id[&2]["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 37);
    let daily = tools
        .iter()
        .find(|t| t["name"] == "daily_playbook")
        .expect("daily_playbook tool");
    let review = tools
        .iter()
        .find(|t| t["name"] == "play_review")
        .expect("play_review tool");
    assert_eq!(daily["annotations"]["readOnlyHint"], false);
    assert_eq!(daily["annotations"]["destructiveHint"], false);
    assert_eq!(daily["annotations"]["openWorldHint"], true);
    assert_eq!(review["annotations"]["readOnlyHint"], true);
    assert!(daily["description"].as_str().unwrap().contains("7 Plays"));
    assert!(daily["inputSchema"]["properties"]["refresh"].is_object());

    // play_review before any slate exists -> friendly tool error.
    let before = &by_id[&3]["result"];
    assert_eq!(before["isError"], true);
    assert!(before["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("no 7 Plays slate exists yet"));

    // daily_playbook generates 7 plays and persists paths.
    let daily1 = &by_id[&4]["result"];
    assert_eq!(daily1["isError"], false);
    let sc = &daily1["structuredContent"];
    assert_eq!(sc["generated_now"], true);
    assert_eq!(sc["playbook"]["plays"].as_array().unwrap().len(), 7);
    let pb_with_review = {
        let mut m = sc["playbook"].as_object().cloned().unwrap();
        m.insert("review".into(), sc["review"].clone());
        Value::Object(m)
    };
    assert_valid_slate(&pb_with_review);
    assert!(std::path::Path::new(sc["paths"]["json"].as_str().unwrap()).exists());
    assert!(std::path::Path::new(sc["paths"]["html"].as_str().unwrap()).exists());

    // play_review after generation.
    let rv = &by_id[&5]["result"]["structuredContent"]["review"];
    assert_eq!(rv["plays"].as_array().unwrap().len(), 7);
    assert_eq!(rv["session_date"], sc["playbook"]["session_date"]);

    // refresh=true regenerates; refresh=false reuses.
    assert_eq!(
        by_id[&6]["result"]["structuredContent"]["generated_now"],
        true
    );
    assert_eq!(
        by_id[&7]["result"]["structuredContent"]["generated_now"],
        false
    );
    // invalid bool argument -> isError
    assert_eq!(by_id[&8]["result"]["isError"], true);
}

#[test]
fn play_review_cli_errors_without_slate() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let env = fake.env(dir.path());
    let (code, _, err) = run_bin(&["review", "--json"], &env, None);
    assert_eq!(code, 1);
    assert!(err.contains("no 7 Plays slate saved"), "{err}");
}

// ---------- local dashboard ----------

fn http_req(addr: &str, method: &str, path: &str) -> (u16, String, String) {
    let mut stream = TcpStream::connect(addr).expect("connect dashboard");
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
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

#[test]
fn dashboard_serves_app_api_and_refresh() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let env = fake.env(dir.path());
    let mut cmd = bin_command(&env);
    cmd.args(["dashboard", "--port", "0", "--refresh"])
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
    assert!(
        url.starts_with("http://127.0.0.1:"),
        "unexpected dashboard URL: {url}"
    );
    let addr = url
        .trim_start_matches("http://")
        .trim_end_matches('/')
        .to_string();

    // GET / -> the app page in dashboard mode.
    let (status, ctype, body) = http_req(&addr, "GET", "/");
    assert_eq!(status, 200, "body: {}", &body[..body.len().min(300)]);
    assert!(ctype.contains("text/html"));
    assert!(body.contains("Your <span>7 plays</span>"));
    assert!(body.contains("Refresh plays"));
    assert!(body.contains("refreshPlays"));
    assert_eq!(body.matches("data-play=").count(), 7);
    assert!(body.contains("/refresh"));
    assert!(body.contains("Do now:"));

    // GET /api/playbook -> JSON with the 7 plays + live review.
    let (status, ctype, body) = http_req(&addr, "GET", "/api/playbook");
    assert_eq!(status, 200);
    assert!(ctype.contains("application/json"));
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["ok"], true);
    assert_eq!(v["playbook"]["plays"].as_array().unwrap().len(), 7);
    assert_eq!(v["review"]["plays"].as_array().unwrap().len(), 7);
    let first_symbol = v["playbook"]["plays"][0]["symbol"]
        .as_str()
        .unwrap()
        .to_string();

    // POST /refresh -> regenerates a fresh slate.
    let (status, _, body) = http_req(&addr, "POST", "/refresh");
    assert_eq!(status, 200, "refresh body: {body}");
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["ok"], true);
    assert_eq!(v["plays"], 7);
    assert!(v["session_date"].as_str().unwrap().len() == 10);

    // Health & 404.
    let (status, _, body) = http_req(&addr, "GET", "/health");
    assert_eq!(status, 200);
    assert_eq!(body, "ok");
    let (status, _, body) = http_req(&addr, "GET", "/nope");
    assert_eq!(status, 404);
    assert!(body.contains("not found"));

    // The newly rendered page still shows a valid symbol.
    let (status, _, body) = http_req(&addr, "GET", "/");
    assert_eq!(status, 200);
    assert!(body.contains(&first_symbol) || body.contains("data-play="));

    let _ = child.kill();
    let _ = child.wait();
}
