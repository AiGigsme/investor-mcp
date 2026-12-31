mod common;

use common::{bin_command, market_router, model_env, run_bin, run_json, FakeServer};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::Stdio;
use std::time::Duration;
use tempfile::tempdir;

const SECRET_XAI: &str = "sk-test-xai-secret-0001";
const SECRET_PPLX: &str = "pplx-test-secret-0002";
const SECRET_MUSE: &str = "muse-test-secret-0003";
const SECRET_ENV: &str = "sk-env-xai-secret-9999";
const SECRET_OPENCODE: &str = "oc-test-secret-0004";

fn secrets_absent(text: &str) {
    for s in [SECRET_XAI, SECRET_PPLX, SECRET_MUSE, SECRET_ENV] {
        assert!(!text.contains(s), "secret leaked into output");
    }
}

fn chat_calls(fake: &FakeServer) -> usize {
    fake.requests
        .lock()
        .unwrap()
        .iter()
        .filter(|r| r.contains("/chat/completions") || r.contains("/v1/agent"))
        .count()
}

fn file_mode(path: &std::path::Path) -> u32 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        0
    }
}

#[test]
fn models_key_management_status_and_no_secret_leaks() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    // Keep default provider base URLs for this status-only test (no network calls).
    let env: Vec<(String, String)> = fake
        .env(dir.path())
        .into_iter()
        .filter(|(k, _)| {
            !matches!(
                k.as_str(),
                "INVESTOR_XAI_BASE" | "INVESTOR_PERPLEXITY_BASE" | "INVESTOR_MUSE_BASE"
            )
        })
        .collect();

    // Fresh home: all four providers listed, none configured, no network needed.
    let st = run_json(&["models", "--json"], &env, None);
    let providers = st["providers"].as_array().unwrap();
    assert_eq!(providers.len(), 4);
    let ids: Vec<&str> = providers
        .iter()
        .map(|p| p["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec!["muse", "xai", "perplexity", "opencode"]);
    let by: HashMap<&str, &Value> = providers
        .iter()
        .map(|p| (p["id"].as_str().unwrap(), p))
        .collect();
    assert_eq!(by["muse"]["name"], "Muse 1.1 (Meta)");
    assert_eq!(by["muse"]["model"], "muse-ember-1.1");
    assert_eq!(by["muse"]["base_url"], "https://api.meta.ai/v1");
    assert_eq!(by["xai"]["model"], "grok-4.20-0309-reasoning");
    assert_eq!(by["xai"]["base_url"], "https://api.x.ai/v1");
    assert_eq!(by["perplexity"]["model"], "fast");
    assert_eq!(by["perplexity"]["base_url"], "https://api.perplexity.ai");
    assert_eq!(by["opencode"]["name"], "OpenCode Go");
    assert_eq!(by["opencode"]["model"], "deepseek-v4.1-flash");
    assert_eq!(
        by["opencode"]["base_url"],
        "https://opencode.ai/inference/go/openai/v1"
    );
    assert!(by["opencode"]["key_hint"]
        .as_str()
        .unwrap()
        .contains("OpenCode"));
    for p in providers {
        assert_eq!(p["key_configured"], false);
        assert!(p["key_source"].is_null());
    }
    assert_eq!(st["configured"], json!([]));
    assert_eq!(chat_calls(&fake), 0, "models list must not call providers");

    // No keys -> models test fails clearly with add-key hints.
    let (code, out, err) = run_bin(&["models", "test"], &env, None);
    assert_eq!(code, 1);
    assert!(out.is_empty());
    assert!(
        err.contains("No AI model providers are configured"),
        "{err}"
    );
    assert!(err.contains("models set-key perplexity"));
    assert!(err.contains("models set-key xai"));
    assert!(err.contains("models set-key muse"));
    assert!(err.contains("models set-key opencode"));

    // Save a key via stdin (never echoed).
    let (code, out, err) = run_bin(
        &["models", "set-key", "xai", "--stdin"],
        &env,
        Some(&format!("{SECRET_XAI}\n")),
    );
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("Saved key for xAI (Grok)"), "{out}");
    secrets_absent(&out);
    secrets_absent(&err);
    let secrets = dir.path().join("secrets.json");
    let body = fs::read_to_string(&secrets).unwrap();
    assert!(body.contains(SECRET_XAI));
    assert_eq!(file_mode(&secrets), 0o600);

    // Status reflects stored key without revealing it.
    let (code, out, err) = run_bin(&["models", "--json"], &env, None);
    assert_eq!(code, 0);
    secrets_absent(&out);
    secrets_absent(&err);
    let st: Value = serde_json::from_str(&out).unwrap();
    let xai = st["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "xai")
        .unwrap();
    assert_eq!(xai["key_configured"], true);
    assert_eq!(xai["key_source"], "secrets.json");
    assert_eq!(st["configured"], json!(["xai"]));
    assert_eq!(st["secrets_file"], secrets.display().to_string());

    // Model and base overrides persist in models.json.
    let (code, out, _) = run_bin(
        &["models", "set-model", "xai", "grok-unit-test"],
        &env,
        None,
    );
    assert_eq!(code, 0);
    assert!(out.contains("grok-unit-test"));
    let (code, out, _) = run_bin(
        &["models", "set-base", "muse", "http://127.0.0.1:9/v1/"],
        &env,
        None,
    );
    assert_eq!(code, 0);
    assert!(out.contains("http://127.0.0.1:9/v1"));
    let st = run_json(&["models", "--json"], &env, None);
    let by: HashMap<&str, &Value> = st["providers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["id"].as_str().unwrap(), p))
        .collect();
    assert_eq!(by["xai"]["model"], "grok-unit-test");
    assert_eq!(by["xai"]["model_source"], "models.json");
    assert_eq!(by["muse"]["base_url"], "http://127.0.0.1:9/v1");
    assert_eq!(by["muse"]["base_source"], "models.json");
    let models_file = dir.path().join("models.json");
    assert_eq!(file_mode(&models_file), 0o600);
    assert!(!fs::read_to_string(&models_file)
        .unwrap()
        .contains(SECRET_XAI));

    // Environment keys take precedence over stored secrets and never leak.
    let mut env2 = env.clone();
    env2.push(("XAI_API_KEY".into(), SECRET_ENV.into()));
    let (code, out, err) = run_bin(&["models", "--json"], &env2, None);
    assert_eq!(code, 0);
    secrets_absent(&out);
    secrets_absent(&err);
    let st2: Value = serde_json::from_str(&out).unwrap();
    let xai2 = st2["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "xai")
        .unwrap();
    assert_eq!(xai2["key_source"], "env:XAI_API_KEY");
    assert_eq!(xai2["key_configured"], true);

    // Human-readable listing also hides secrets.
    let (code, out, err) = run_bin(&["models"], &env2, None);
    assert_eq!(code, 0);
    assert!(out.contains("AI research models (optional)"));
    assert!(out.contains("Muse 1.1 (Meta)"));
    assert!(out.contains("xAI (Grok)"));
    assert!(out.contains("Perplexity"));
    assert!(out.contains("model grok-unit-test (models.json)"));
    secrets_absent(&out);
    secrets_absent(&err);

    // Removing the stored key leaves the env key in place for env2 but clears plain env.
    let (code, out, _) = run_bin(&["models", "remove-key", "xai"], &env, None);
    assert_eq!(code, 0);
    assert!(out.contains("Removed stored key for xai: true"));
    let st3 = run_json(&["models", "--json"], &env, None);
    assert_eq!(st3["configured"], json!([]));

    // Bad key inputs / bad provider names.
    let (code, _, err) = run_bin(
        &["models", "set-key", "bogus", "--stdin"],
        &env,
        Some("abc\n"),
    );
    assert_eq!(code, 2);
    assert!(err.contains("unknown model provider"), "{err}");
    let (code, _, err) = run_bin(
        &["models", "set-key", "xai", "--stdin"],
        &env,
        Some("   \n"),
    );
    assert_eq!(code, 1);
    assert!(err.contains("empty"), "{err}");
    let (code, _, err) = run_bin(&["models", "set-model", "xai", "has space"], &env, None);
    assert_eq!(code, 1);
    assert!(err.contains("whitespace"), "{err}");
}

#[test]
fn models_test_research_caching_files_and_html_panel() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let env = model_env(&fake, dir.path());

    // Connectivity test against all three fake providers.
    let (code, out, err) = run_bin(
        &["models", "test", "xai", "perplexity", "muse", "--json"],
        &env,
        None,
    );
    assert_eq!(code, 0, "stderr: {err}");
    secrets_absent(&out);
    secrets_absent(&err);
    let test: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(test["ok"], true);
    let results = test["results"].as_array().unwrap();
    assert_eq!(results.len(), 3);
    assert_eq!(results[0]["provider"], "xai");
    assert_eq!(results[0]["model"], "grok-4.20-0309-reasoning");
    assert_eq!(results[1]["name"], "Perplexity");
    assert_eq!(results[2]["name"], "Muse 1.1 (Meta)");
    for r in results {
        assert_eq!(r["ok"], true, "{r}");
        assert!(r["reply"].as_str().unwrap().contains("ANSWER"), "{r}");
    }
    assert_eq!(chat_calls(&fake), 3);
    // Human table test too.
    let (code, out, _) = run_bin(&["models", "test"], &env, None);
    assert_eq!(code, 0);
    assert!(out.contains("[ok]   xAI (Grok)"));
    assert!(out.contains("[ok]   Muse 1.1 (Meta)"));
    assert!(out.contains("[ok]   Perplexity"));

    // Research auto-generates the slate when missing, then asks all 3 models.
    let baseline = chat_calls(&fake);
    let (code, out, err) = run_bin(
        &["research", "--models", "xai,perplexity,muse", "--json"],
        &env,
        None,
    );
    assert_eq!(code, 0, "stderr: {err}");
    secrets_absent(&out);
    secrets_absent(&err);
    assert_eq!(chat_calls(&fake), baseline + 3);
    let r: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(r["kind"], "investor-mcp/7-plays-research");
    assert_eq!(r["cached"], false);
    assert_eq!(r["web"], true);
    assert_eq!(
        r["providers_requested"],
        json!(["xai", "perplexity", "muse"])
    );
    let session_date = r["session_date"].as_str().unwrap().to_string();
    assert_eq!(session_date.len(), 10);
    let play_ids: Vec<String> = r["per_play"].as_object().unwrap().keys().cloned().collect();
    assert_eq!(play_ids.len(), 7);
    assert_eq!(r["playbook_generated_at"].as_str().unwrap().len(), 20);

    // Per-model outputs.
    let models = r["models"].as_array().unwrap();
    assert_eq!(models.len(), 3);
    let by: HashMap<&str, &Value> = models
        .iter()
        .map(|m| (m["provider"].as_str().unwrap(), m))
        .collect();
    for (pid, name) in [
        ("xai", "xAI (Grok)"),
        ("perplexity", "Perplexity"),
        ("muse", "Muse 1.1 (Meta)"),
    ] {
        assert_eq!(by[pid]["ok"], true);
        assert_eq!(by[pid]["name"], name);
        assert_eq!(by[pid]["parse_ok"], true);
        assert!(by[pid]["overall"].as_str().unwrap().contains("overall"));
        assert!(by[pid]["strategy_idea"]
            .as_str()
            .unwrap()
            .contains("-STRATEGY-IDEA"));
        assert_eq!(by[pid]["plays"].as_object().unwrap().len(), 7);
        assert_eq!(by[pid]["error"], Value::Null);
    }
    // xAI legacy search is deprecated, so no web citations are requested for it.
    assert_eq!(by["xai"]["citations"], json!([]));
    assert_eq!(
        by["perplexity"]["citations"],
        json!([
            "https://example.com/news/aapl",
            "https://example.com/news/market"
        ])
    );
    assert_eq!(by["muse"]["citations"], json!([]));

    // Per-play verdicts & consensus logic (from the fake provider personalities).
    let first = &play_ids[0];
    let middle = &play_ids[1];
    let last = &play_ids[6];
    let entries = |id: &str| -> Vec<(String, String)> {
        r["per_play"][id]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| {
                (
                    e["provider"].as_str().unwrap().to_string(),
                    e["verdict"].as_str().unwrap().to_string(),
                )
            })
            .collect()
    };
    assert_eq!(
        entries(first),
        vec![
            ("xai".into(), "CONFIRM".into()),
            ("perplexity".into(), "CAUTION".into()),
            ("muse".into(), "CAUTION".into())
        ]
    );
    assert_eq!(r["consensus"][first]["verdict"], "CAUTION");
    assert_eq!(r["consensus"][first]["votes"]["CAUTION"], 2);
    assert_eq!(r["consensus"][middle]["verdict"], "CONFIRM");
    assert_eq!(r["consensus"][middle]["votes"]["CONFIRM"], 2);
    assert_eq!(r["consensus"][last]["verdict"], "AVOID"); // 3-way tie breaks toward caution
    assert_eq!(r["consensus"][last]["models_with_verdict"], 3);
    // Each entry carries provider label, confidence and risk/catalyst lists.
    let any = &r["per_play"][first][0];
    assert_eq!(any["provider"], "xai");
    assert_eq!(any["label"], "xAI");
    assert_eq!(any["confidence"], 70);
    assert!(any["summary"].as_str().unwrap().contains("summary"));
    assert!(!any["risks"].as_array().unwrap().is_empty());
    assert!(!any["catalysts_or_news"].as_array().unwrap().is_empty());

    // Saved files: research JSON + MD + updated HTML, all owner-only.
    let playbooks = dir.path().join("playbooks");
    assert!(playbooks.join(format!("{session_date}.json")).exists());
    let rj = playbooks.join(format!("{session_date}.research.json"));
    let rm = playbooks.join(format!("{session_date}.research.md"));
    let html_path = playbooks.join(format!("{session_date}.html"));
    let latest = playbooks.join("latest.html");
    for p in [&rj, &rm, &html_path, &latest] {
        assert!(p.exists(), "missing {}", p.display());
        assert_eq!(file_mode(p), 0o600, "{}", p.display());
    }
    let saved: Value = serde_json::from_str(&fs::read_to_string(&rj).unwrap()).unwrap();
    assert_eq!(saved["per_play"].as_object().unwrap().len(), 7);
    let md = fs::read_to_string(&rm).unwrap();
    assert!(md.contains("AI research — 7 Plays"));
    assert!(md.contains("New strategy idea"));
    assert!(md.contains("Consensus") || md.contains("consensus"));
    let html = fs::read_to_string(&html_path).unwrap();
    assert!(html.contains("AI research panel"));
    assert!(html.contains("xAI (Grok)"));
    assert!(html.contains("Perplexity"));
    assert!(html.contains("Muse 1.1 (Meta)"));
    assert!(html.contains("xai-STRATEGY-IDEA"));
    assert!(html.contains("perplexity-STRATEGY-IDEA"));
    assert!(html.contains("muse-STRATEGY-IDEA"));
    assert!(html.contains("Consensus: CAUTION"));
    assert!(html.contains("Consensus: AVOID"));
    assert!(html.contains("AI research")); // per-card blocks
    assert!(html.contains("https://example.com/news/aapl"));
    assert_eq!(html.matches("class=\"airesearch\"").count(), 7);
    assert_eq!(fs::read_to_string(&latest).unwrap(), html);

    // Second run without --refresh reuses cache (no provider calls).
    let before_cached = chat_calls(&fake);
    let r2 = run_json(
        &["research", "--models", "xai,perplexity,muse", "--json"],
        &env,
        None,
    );
    assert_eq!(r2["cached"], true);
    assert_eq!(chat_calls(&fake), before_cached);
    assert_eq!(r2["generated_at"], r["generated_at"]);

    // playbook --json now carries the cached research; text mode shows AI lines.
    let pb = run_json(&["playbook", "--json"], &env, None);
    assert_eq!(pb["generated_now"], false);
    assert_eq!(pb["research"]["cached"], true);
    assert_eq!(pb["research"]["per_play"].as_object().unwrap().len(), 7);
    let (code, text, _) = run_bin(&["playbook"], &env, None);
    assert_eq!(code, 0);
    assert!(text.contains("AI research: 3/3 models ok"), "{text}");
    assert!(text.contains("AI:      xAI CONFIRM"), "{text}");
    assert!(text.contains("consensus CAUTION"), "{text}");
    assert!(
        text.contains("New strategy ideas from the AI panel:"),
        "{text}"
    );
    assert!(text.contains("-STRATEGY-IDEA"), "{text}");

    // Subset of models invalidates the cached set and asks only that provider.
    let before_subset = chat_calls(&fake);
    let r3 = run_json(&["research", "--models", "xai", "--json"], &env, None);
    assert_eq!(r3["cached"], false);
    assert_eq!(chat_calls(&fake), before_subset + 1);
    assert_eq!(r3["models"].as_array().unwrap().len(), 1);
    assert_eq!(r3["providers_requested"], json!(["xai"]));
    assert_eq!(r3["consensus"][last]["verdict"], "CONFIRM");
    assert_eq!(r3["per_play"][last].as_array().unwrap().len(), 1);

    // --refresh on the same set asks again.
    let before_refresh = chat_calls(&fake);
    let r4 = run_json(
        &["research", "--models", "xai", "--refresh", "--json"],
        &env,
        None,
    );
    assert_eq!(r4["cached"], false);
    assert_eq!(chat_calls(&fake), before_refresh + 1);

    // Unknown provider rejected.
    let (code, _, err) = run_bin(&["research", "--models", "bogus"], &env, None);
    assert_eq!(code, 2);
    assert!(err.contains("unknown model provider"), "{err}");

    // No keys at all -> clear error mentioning set-key.
    let dir2 = tempdir().unwrap();
    let env_no_keys = fake.env(dir2.path());
    let (code, _, err) = run_bin(&["research", "--json"], &env_no_keys, None);
    assert_eq!(code, 1);
    assert!(
        err.contains("No AI model providers are configured"),
        "{err}"
    );
    assert!(err.contains("models set-key perplexity"), "{err}");
}

#[test]
fn ask_and_strategy_cli_and_mcp_tools() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let env = model_env(&fake, dir.path());

    // Ensure a slate exists so ask/strategy/research include context.
    let pb = run_json(&["playbook", "--json"], &env, None);
    let session_date = pb["playbook"]["session_date"].as_str().unwrap().to_string();
    assert_eq!(pb["playbook"]["plays"].as_array().unwrap().len(), 7);

    // ---- ask CLI ----
    let before = chat_calls(&fake);
    let (code, out, err) = run_bin(
        &[
            "ask",
            "What",
            "earnings",
            "risks",
            "hit",
            "GNRC?",
            "--models",
            "xai,perplexity",
            "--json",
        ],
        &env,
        None,
    );
    assert_eq!(code, 0, "stderr: {err}");
    secrets_absent(&out);
    assert_eq!(chat_calls(&fake), before + 2);
    let a: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(a["kind"], "investor-mcp/model-ask");
    assert_eq!(a["prompt"], "What earnings risks hit GNRC?");
    assert_eq!(a["web"], true);
    assert_eq!(a["context_included"], true);
    assert_eq!(a["context_session_date"], session_date);
    let answers = a["answers"].as_array().unwrap();
    assert_eq!(answers.len(), 2);
    assert_eq!(answers[0]["provider"], "xai");
    assert_eq!(answers[0]["ok"], true);
    assert!(answers[0]["content"].as_str().unwrap().contains("ANSWER"));
    assert!(answers[0]["content"]
        .as_str()
        .unwrap()
        .contains("What earnings risks hit GNRC?"));
    assert_eq!(answers[0]["citations"], json!([]));
    assert_eq!(answers[1]["provider"], "perplexity");
    assert_eq!(answers[1]["citations"].as_array().unwrap().len(), 2);
    let ask_json = a["saved_json"].as_str().unwrap().to_string();
    let ask_md = a["saved_md"].as_str().unwrap().to_string();
    assert!(std::path::Path::new(&ask_json).exists());
    assert!(std::path::Path::new(&ask_md).exists());
    assert_eq!(file_mode(std::path::Path::new(&ask_json)), 0o600);
    let ask_md_text = fs::read_to_string(&ask_md).unwrap();
    assert!(ask_md_text.contains("AI research answers"));
    assert!(ask_md_text.contains("What earnings risks hit GNRC?"));
    assert!(ask_md_text.contains("https://example.com/news/aapl"));
    secrets_absent(&ask_md_text);

    // ask with --no-context --no-web and a single provider.
    let before = chat_calls(&fake);
    let a2 = run_json(
        &[
            "ask",
            "Quick macro question",
            "--models",
            "muse",
            "--no-context",
            "--no-web",
            "--json",
        ],
        &env,
        None,
    );
    assert_eq!(chat_calls(&fake), before + 1);
    assert_eq!(a2["context_included"], false);
    assert!(a2["context_session_date"].is_null());
    assert_eq!(a2["web"], false);
    assert_eq!(a2["answers"].as_array().unwrap().len(), 1);
    assert_eq!(a2["answers"][0]["provider"], "muse");
    assert!(a2["answers"][0]["content"]
        .as_str()
        .unwrap()
        .contains("ANSWER"));

    // Human-readable ask.
    let (code, out, _) = run_bin(
        &["ask", "Summarize the slate", "--models", "perplexity"],
        &env,
        None,
    );
    assert_eq!(code, 0);
    assert!(out.contains("AI ANSWERS · asked"));
    assert!(out.contains("── Perplexity"));
    assert!(out.contains("Sources:"));
    assert!(out.contains("Saved JSON:"));

    // ---- strategy CLI ----
    let before = chat_calls(&fake);
    let s = run_json(
        &[
            "strategy",
            "gap",
            "and",
            "go",
            "--models",
            "xai,perplexity,muse",
            "--json",
        ],
        &env,
        None,
    );
    assert_eq!(chat_calls(&fake), before + 3);
    assert_eq!(s["kind"], "investor-mcp/model-strategy");
    assert_eq!(s["idea"], "gap and go");
    assert_eq!(s["context_included"], true);
    assert_eq!(s["context_session_date"], session_date);
    let prop = s["answers"].as_array().unwrap();
    assert_eq!(prop.len(), 3);
    for ans in prop {
        assert_eq!(ans["ok"], true);
        assert!(ans["content"]
            .as_str()
            .unwrap()
            .contains("-STRATEGY-PROPOSAL"));
    }
    let strat_md = fs::read_to_string(s["saved_md"].as_str().unwrap()).unwrap();
    assert!(strat_md.contains("AI new strategy proposals"));
    assert!(strat_md.contains("Idea / focus:** gap and go"));
    secrets_absent(&strat_md);

    // Strategy with no idea still produces a fresh proposal request.
    let s2 = run_json(&["strategy", "--models", "xai", "--json"], &env, None);
    assert!(s2["idea"].is_null());
    assert_eq!(s2["context_included"], true);
    assert!(s2["answers"][0]["content"]
        .as_str()
        .unwrap()
        .contains("-STRATEGY-PROPOSAL"));
    let (code, out, _) = run_bin(&["strategy", "--models", "xai"], &env, None);
    assert_eq!(code, 0);
    assert!(out.contains("AI NEW STRATEGY PROPOSALS"));
    assert!(out.contains("-STRATEGY-PROPOSAL"));

    // Bad options / empty prompt.
    let (code, _, err) = run_bin(&["ask", "--json"], &env, None);
    assert_eq!(code, 2);
    assert!(err.contains("usage: investor-mcp ask"), "{err}");
    let (code, _, err) = run_bin(&["ask", "hi", "--models", "nope"], &env, None);
    assert_eq!(code, 2);
    assert!(err.contains("unknown model provider"), "{err}");

    // No keys -> ask/strategy error clearly.
    let dir2 = tempdir().unwrap();
    let env_no_keys = fake.env(dir2.path());
    let (code, _, err) = run_bin(&["ask", "hello", "--no-context"], &env_no_keys, None);
    assert_eq!(code, 1);
    assert!(
        err.contains("No AI model providers are configured"),
        "{err}"
    );
    let (code, _, err) = run_bin(&["strategy"], &env_no_keys, None);
    assert_eq!(code, 1);
    assert!(
        err.contains("No AI model providers are configured"),
        "{err}"
    );

    // ---- MCP tools ----
    let chat_before_mcp = chat_calls(&fake);
    let req = |id: u64, method: &str, params: Value| {
        json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string()
    };
    let call = |id: u64, name: &str, args: Value| {
        req(id, "tools/call", json!({"name": name, "arguments": args}))
    };
    let lines = [
        req(1, "initialize", json!({"protocolVersion": "2025-06-18"})),
        req(2, "tools/list", json!({})),
        call(3, "list_models", json!({})),
        call(4, "research_playbook", json!({})), // fresh: no research file in this test home yet
        call(5, "research_playbook", json!({})), // cached
        call(
            6,
            "research_playbook",
            json!({"models": ["xai"], "refresh": true}),
        ),
        call(
            7,
            "ask_models",
            json!({"prompt": "Is TSLA extended here?", "models": ["perplexity"]}),
        ),
        call(
            8,
            "model_strategy",
            json!({"idea": "mean reversion in utilities ETFs", "models": ["xai", "muse"], "web": false}),
        ),
        call(9, "model_strategy", json!({"models": ["bogus"]})),
        call(10, "research_playbook", json!({"models": ["bogus"]})),
        call(
            11,
            "ask_models",
            json!({"prompt": "hi", "models": ["xai"], "include_playbook_context": false, "web": false}),
        ),
    ];
    let input = lines.join("\n") + "\n";
    let (code, stdout, stderr) = run_bin(&["serve", "--quiet"], &env, Some(&input));
    assert_eq!(code, 0, "stderr: {stderr}");
    secrets_absent(&stdout);
    secrets_absent(&stderr);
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

    // Tools list includes the four AI tools with expected annotations.
    let tools = by_id[&2]["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 37);
    let tool = |name: &str| {
        tools
            .iter()
            .find(|t| t["name"] == name)
            .unwrap_or_else(|| panic!("missing tool {name}"))
    };
    assert_eq!(tool("list_models")["annotations"]["readOnlyHint"], true);
    assert_eq!(tool("list_models")["annotations"]["openWorldHint"], false);
    assert_eq!(
        tool("research_playbook")["annotations"]["readOnlyHint"],
        false
    );
    assert_eq!(
        tool("research_playbook")["annotations"]["destructiveHint"],
        false
    );
    assert_eq!(
        tool("research_playbook")["annotations"]["openWorldHint"],
        true
    );
    assert_eq!(tool("ask_models")["annotations"]["readOnlyHint"], true);
    assert_eq!(tool("model_strategy")["annotations"]["readOnlyHint"], true);

    // list_models
    let lm = &by_id[&3]["result"];
    assert_eq!(lm["isError"], false);
    let lms = &lm["structuredContent"];
    assert_eq!(lms["configured"], json!(["muse", "xai", "perplexity"]));
    assert_eq!(lms["providers"].as_array().unwrap().len(), 4);
    assert_eq!(lms["providers"][0]["key_source"], "env:MODEL_API_KEY");
    assert!(lms["providers"][1]["key_source"] == "env:XAI_API_KEY");
    assert_eq!(lms["providers"][2]["key_source"], "env:PERPLEXITY_API_KEY");
    assert_eq!(lms["providers"][3]["id"], "opencode");
    assert_eq!(lms["providers"][3]["key_configured"], false);
    assert_eq!(lms["providers"][3]["model"], "deepseek-v4.1-flash");

    // research_playbook fresh (3 calls), cached (0), subset refresh (1).
    let r1 = &by_id[&4]["result"];
    assert_eq!(r1["isError"], false);
    let r1s = &r1["structuredContent"];
    assert_eq!(r1s["research_cached"], false);
    assert_eq!(r1s["session_date"], session_date);
    assert_eq!(r1s["research"]["models"].as_array().unwrap().len(), 3);
    assert_eq!(r1s["research"]["per_play"].as_object().unwrap().len(), 7);
    assert!(std::path::Path::new(r1s["research_path"].as_str().unwrap()).exists());
    assert!(r1s["html_path"].as_str().unwrap().ends_with(".html"));
    let r2s = &by_id[&5]["result"]["structuredContent"];
    assert_eq!(r2s["research_cached"], true);
    let r3s = &by_id[&6]["result"]["structuredContent"];
    assert_eq!(r3s["research_cached"], false);
    assert_eq!(r3s["research"]["models"].as_array().unwrap().len(), 1);

    // ask_models (with slate context from the existing playbook).
    let ask = &by_id[&7]["result"];
    assert_eq!(ask["isError"], false);
    let asks = &ask["structuredContent"];
    assert_eq!(asks["context_included"], true);
    assert_eq!(asks["context_session_date"], session_date);
    assert_eq!(asks["answers"].as_array().unwrap().len(), 1);
    assert_eq!(asks["answers"][0]["provider"], "perplexity");
    assert_eq!(asks["answers"][0]["citations"].as_array().unwrap().len(), 2);
    assert!(asks["answers"][0]["content"]
        .as_str()
        .unwrap()
        .contains("Is TSLA extended here?"));

    // model_strategy with idea and two providers, web off.
    let st = &by_id[&8]["result"];
    assert_eq!(st["isError"], false);
    let sts = &st["structuredContent"];
    assert_eq!(sts["idea"], "mean reversion in utilities ETFs");
    assert_eq!(sts["web"], false);
    assert_eq!(sts["answers"].as_array().unwrap().len(), 2);
    for ans in sts["answers"].as_array().unwrap() {
        assert!(ans["content"]
            .as_str()
            .unwrap()
            .contains("-STRATEGY-PROPOSAL"));
    }
    // xAI has no provider-side web citations (legacy search is deprecated).
    let xai_ans = sts["answers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["provider"] == "xai")
        .unwrap();
    assert_eq!(xai_ans["citations"], json!([]));

    // Invalid providers come back as tool errors.
    let bad1 = &by_id[&9]["result"];
    assert_eq!(bad1["isError"], true);
    assert!(bad1["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("unknown model provider"));
    let bad2 = &by_id[&10]["result"];
    assert_eq!(bad2["isError"], true);
    assert!(bad2["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("unknown model provider"));

    // ask_models with context off and web off.
    let a11 = &by_id[&11]["result"]["structuredContent"];
    assert_eq!(a11["context_included"], false);
    assert!(a11["context_session_date"].is_null());
    assert_eq!(a11["web"], false);
    assert_eq!(a11["answers"][0]["citations"], json!([]));

    // Across the whole MCP batch: 3 fresh research calls + 0 cached + 1 subset
    // refresh + 1 ask + 2 strategy proposals + 1 context-off ask = 8 provider calls.
    assert_eq!(chat_calls(&fake) - chat_before_mcp, 8);
}

fn dashboard_request(addr: &str, method: &str, path: &str) -> (u16, String, String) {
    let mut stream = TcpStream::connect(addr).expect("connect dashboard");
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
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
    (status, head.to_string(), body.to_string())
}

#[test]
fn dashboard_ai_research_button_and_route() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let env = model_env(&fake, dir.path());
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
        let n = reader.read_line(&mut line).unwrap();
        assert!(n > 0, "dashboard exited before printing URL");
        if let Some(u) = line.trim().strip_prefix("7 Plays dashboard: ") {
            url = u.to_string();
            break;
        }
    }
    let addr = url
        .trim_start_matches("http://")
        .trim_end_matches('/')
        .to_string();

    // Page loads without AI research yet, with the AI research button wired up.
    let (status, _, body) = dashboard_request(&addr, "GET", "/");
    assert_eq!(status, 200);
    assert!(body.contains("id=\"ai-btn\""), "AI research button missing");
    assert!(body.contains("runResearch"));
    assert!(body.contains("fetch('/research'"));
    assert!(!body.contains("AI research panel"));
    assert_eq!(body.matches("class=\"airesearch\"").count(), 0);
    assert_eq!(body.matches("data-play=").count(), 7);

    // Clicking "AI research" calls POST /research -> asks all 3 fake models.
    let calls_before = chat_calls(&fake);
    let (status, _, body) = dashboard_request(&addr, "POST", "/research");
    assert_eq!(status, 200, "body: {body}");
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["ok"], true);
    assert_eq!(v["models_total"], 3);
    assert_eq!(v["models_ok"], 3);
    assert_eq!(v["html_saved"], true);
    assert_eq!(chat_calls(&fake) - calls_before, 3);

    // Reloaded page shows the AI panel + per-play AI verdicts.
    let (status, _, body) = dashboard_request(&addr, "GET", "/");
    assert_eq!(status, 200);
    assert!(body.contains("AI research panel"));
    assert!(body.contains("xAI (Grok)"));
    assert!(body.contains("Perplexity"));
    assert!(body.contains("Muse 1.1 (Meta)"));
    assert!(body.contains("-STRATEGY-IDEA"));
    assert!(body.contains("Consensus: AVOID"));
    assert_eq!(body.matches("class=\"airesearch\"").count(), 7);
    let (status, _, body) = dashboard_request(&addr, "GET", "/api/playbook");
    assert_eq!(status, 200);
    let api: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(api["research"]["per_play"].as_object().unwrap().len(), 7);
    assert_eq!(api["research"]["models"].as_array().unwrap().len(), 3);

    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn dashboard_key_panel_saves_keys_clearly_tests_and_removes() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    // No provider keys: this exercises adding keys through the dashboard API.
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
        let n = reader.read_line(&mut line).unwrap();
        assert!(n > 0, "dashboard exited before printing URL");
        if let Some(u) = line.trim().strip_prefix("7 Plays dashboard: ") {
            url = u.to_string();
            break;
        }
    }
    let addr = url
        .trim_start_matches("http://")
        .trim_end_matches('/')
        .to_string();

    // The app page includes the models & keys panel + button; no keys configured
    // yet, so the panel exists in the HTML with clear labels/inputs rendered by JS.
    let (status, _, body) = dashboard_request(&addr, "GET", "/");
    assert_eq!(status, 200);
    assert!(body.contains("id=\"keys-modal\""));
    assert!(body.contains("id=\"keys-btn\""));
    assert!(body.contains("onclick=\"openKeys()\""));
    assert!(body.contains("AI models &amp; keys"));
    assert!(body.contains("/api/keys"));
    assert!(body.contains("/api/models/test"));
    assert!(body.contains("Paste each provider's key in its own labelled row"));
    assert!(body.contains("Save key"));
    assert!(body.contains("Test all connections"));
    // Even with no keys, the 7 plays still render.
    assert_eq!(body.matches("data-play=").count(), 7);

    let (status, _, body) = dashboard_request(&addr, "GET", "/api/models");
    assert_eq!(status, 200);
    let st: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(st["configured"], json!([]));
    let providers = st["providers"].as_array().unwrap();
    assert_eq!(providers.len(), 4);
    let by: HashMap<&str, &Value> = providers
        .iter()
        .map(|p| (p["id"].as_str().unwrap(), p))
        .collect();
    assert!(by["xai"]["key_hint"].as_str().unwrap().contains("xai-"));
    assert!(by["perplexity"]["key_hint"]
        .as_str()
        .unwrap()
        .contains("pplx-"));
    assert!(by["muse"]["key_hint"]
        .as_str()
        .unwrap()
        .contains("Meta Model API"));
    assert!(by["xai"]["key_hint"]
        .as_str()
        .unwrap()
        .contains("not a Muse key"));
    for p in providers {
        assert_eq!(p["key_configured"], false);
    }

    // Wrong-provider key is rejected with a clear hint (Perplexity key in xAI row).
    let (status, _, body) = dashboard_request(&addr, "POST", "/api/keys");
    // (helper sends no body; real posts below use a body-capable request)
    assert_eq!(status, 400);
    assert!(body.contains("request body must be JSON"));

    let post_json = |path: &str, payload: Value| -> (u16, Value, String) {
        let mut stream = TcpStream::connect(&addr).expect("connect dashboard");
        stream
            .set_read_timeout(Some(Duration::from_secs(30)))
            .unwrap();
        let body = payload.to_string();
        let req = format!(
            "POST {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(req.as_bytes()).unwrap();
        let mut buf = String::new();
        stream.read_to_string(&mut buf).unwrap();
        let (head, body) = buf.split_once("\r\n\r\n").unwrap_or(("", ""));
        let status = head
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let parsed: Value = serde_json::from_str(body).unwrap_or(Value::Null);
        (status, parsed, body.to_string())
    };

    let wrong_key = "pplx-wrong-row-secret-0001";
    let (status, v, raw) = post_json("/api/keys", json!({"provider": "xai", "key": wrong_key}));
    assert_eq!(status, 400);
    assert_eq!(v["ok"], false);
    assert!(v["error"]
        .as_str()
        .unwrap()
        .contains("looks like a Perplexity"));
    assert!(v["error"]
        .as_str()
        .unwrap()
        .contains("models set-key perplexity"));
    assert!(!raw.contains(wrong_key));
    assert!(!dir.path().join("secrets.json").exists());
    // Reverse mix-up (xAI key in Perplexity row) is also rejected.
    let wrong_key2 = "xai-wrong-row-secret-0002";
    let (status, v, raw) = post_json(
        "/api/keys",
        json!({"provider": "perplexity", "key": wrong_key2}),
    );
    assert_eq!(status, 400);
    assert!(v["error"].as_str().unwrap().contains("looks like an xAI"));
    assert!(!raw.contains(wrong_key2));

    // Save each key in its own labelled provider row, plus a Muse model override.
    let k_xai = "sk-e2e-xai-secret-0001";
    let k_pplx = "pplx-e2e-secret-0002";
    let k_muse = "meta-e2e-secret-0003";
    let (status, v, raw) = post_json("/api/keys", json!({"provider": "xai", "key": k_xai}));
    assert_eq!(status, 200, "{v}");
    assert_eq!(v["ok"], true);
    assert_eq!(v["provider"], "xai");
    assert_eq!(v["name"], "xAI (Grok)");
    assert_eq!(v["key_saved"], true);
    assert_eq!(v["model_saved"], false);
    assert_eq!(v["status"]["key_source"], "secrets.json");
    assert!(!raw.contains(k_xai));

    let (status, v, raw) = post_json(
        "/api/keys",
        json!({"provider": "perplexity", "key": k_pplx}),
    );
    assert_eq!(status, 200, "{v}");
    assert_eq!(v["key_saved"], true);
    assert_eq!(v["status"]["key_source"], "secrets.json");
    assert!(!raw.contains(k_pplx));

    let (status, v, raw) = post_json(
        "/api/keys",
        json!({"provider": "muse", "key": k_muse, "model": "muse-ember-test"}),
    );
    assert_eq!(status, 200, "{v}");
    assert_eq!(v["key_saved"], true);
    assert_eq!(v["model_saved"], true);
    assert_eq!(v["status"]["model"], "muse-ember-test");
    assert_eq!(v["status"]["model_source"], "models.json");
    assert_eq!(v["status"]["key_source"], "secrets.json");
    assert!(!raw.contains(k_muse));

    // secrets.json holds all three under the right provider ids, owner-only.
    assert_eq!(file_mode(&dir.path().join("secrets.json")), 0o600);
    let stored: HashMap<String, String> =
        serde_json::from_str(&fs::read_to_string(dir.path().join("secrets.json")).unwrap())
            .unwrap();
    assert_eq!(stored.get("xai").map(|s| s.as_str()), Some(k_xai));
    assert_eq!(stored.get("perplexity").map(|s| s.as_str()), Some(k_pplx));
    assert_eq!(stored.get("muse").map(|s| s.as_str()), Some(k_muse));

    // Testing all connections hits the fake provider endpoints per row and
    // reports model/reply/latency without leaking any key.
    let before = chat_calls(&fake);
    let (status, v, raw) = post_json("/api/models/test", json!({}));
    assert_eq!(status, 200, "{v}");
    assert_eq!(v["ok"], true);
    assert_eq!(v["any_configured"], true);
    assert_eq!(v["all_configured_ok"], true);
    assert_eq!(chat_calls(&fake) - before, 3);
    secrets_absent(&raw);
    let results = v["results"].as_array().unwrap();
    assert_eq!(results.len(), 4);
    for r in results {
        if r["provider"] == "opencode" {
            assert_eq!(r["configured"], false, "{r}");
            continue;
        }
        assert_eq!(r["configured"], true, "{r}");
        assert_eq!(r["ok"], true, "{r}");
        assert!(r["reply"].as_str().unwrap().contains("ANSWER"));
        assert!(r["latency_ms"].is_u64() || r["latency_ms"].is_f64());
    }
    let by: HashMap<&str, &Value> = results
        .iter()
        .map(|r| (r["provider"].as_str().unwrap(), r))
        .collect();
    assert_eq!(by["muse"]["model"], "muse-ember-test");
    assert_eq!(by["xai"]["name"], "xAI (Grok)");
    assert_eq!(by["perplexity"]["name"], "Perplexity");

    // Test a single provider row.
    let before = chat_calls(&fake);
    let (status, v, _) = post_json("/api/models/test", json!({"providers": ["xai"]}));
    assert_eq!(status, 200);
    assert_eq!(v["results"].as_array().unwrap().len(), 1);
    assert_eq!(v["results"][0]["provider"], "xai");
    assert_eq!(chat_calls(&fake) - before, 1);

    // Remove saved xAI key; status reflects it and testing reports the gap.
    let (status, v, raw) = post_json("/api/keys/remove", json!({"provider": "xai"}));
    assert_eq!(status, 200, "{v}");
    assert_eq!(v["ok"], true);
    assert_eq!(v["removed_from_secrets_file"], true);
    assert_eq!(v["key_configured"], false);
    assert_eq!(v["models"]["configured"], json!(["muse", "perplexity"]));
    assert!(!raw.contains(k_xai) && !raw.contains(k_pplx) && !raw.contains(k_muse));
    let (status, v, _) = post_json("/api/models/test", json!({}));
    assert_eq!(status, 200);
    assert_eq!(v["all_configured_ok"], true); // remaining configured providers pass
    let by: HashMap<&str, &Value> = v["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["provider"].as_str().unwrap(), r))
        .collect();
    assert_eq!(by["xai"]["configured"], false);
    assert_eq!(by["xai"]["ok"], false);
    assert!(by["xai"]["error"]
        .as_str()
        .unwrap()
        .contains("No API key configured"));
    assert_eq!(by["muse"]["ok"], true);
    assert_eq!(by["perplexity"]["ok"], true);

    // Validation errors.
    let (status, v, _) = post_json("/api/keys", json!({}));
    assert_eq!(status, 400);
    assert!(v["error"]
        .as_str()
        .unwrap()
        .contains("unknown model provider"));
    let (status, v, _) = post_json(
        "/api/keys",
        json!({"provider": "muse", "model": "muse-ember-test"}),
    );
    assert_eq!(status, 400);
    assert!(v["error"].as_str().unwrap().contains("Nothing to save"));

    // Reloaded page still carries the panel and the 7 plays.
    let (status, _, body) = dashboard_request(&addr, "GET", "/");
    assert_eq!(status, 200);
    assert!(body.contains("id=\"keys-modal\""));
    assert_eq!(body.matches("data-play=").count(), 7);

    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn opencode_go_provider_uses_session_header_and_deepseek_model() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let mut env = fake.env(dir.path());
    env.push(("OPENCODE_API_KEY".into(), SECRET_OPENCODE.into()));
    env.push((
        "INVESTOR_OPENCODE_BASE".into(),
        format!("{}/inference/go/openai/v1", fake.base),
    ));
    env.push(("INVESTOR_TRADE_MIND_AI".into(), "0".into()));

    // Status shows the OpenCode Go default model/base without needing a call.
    let (code, out, err) = run_bin(&["models", "--json"], &env, None);
    assert_eq!(code, 0, "{err}");
    assert!(!out.contains(SECRET_OPENCODE) && !err.contains(SECRET_OPENCODE));
    let st: Value = serde_json::from_str(&out).unwrap();
    let oc = st["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "opencode")
        .unwrap();
    assert_eq!(oc["model"], "deepseek-v4.1-flash");
    assert_eq!(oc["key_configured"], true);
    assert_eq!(oc["key_source"], "env:OPENCODE_API_KEY");
    assert_eq!(
        oc["base_url"],
        format!("{}/inference/go/openai/v1", fake.base)
    );
    assert_eq!(st["configured"], json!(["opencode"]));

    // Connectivity test calls the OpenAI-compatible Go path; the fake server
    // rejects the request unless x-opencode-session was sent.
    let before = chat_calls(&fake);
    let (code, out, err) = run_bin(&["models", "test", "opencode", "--json"], &env, None);
    assert_eq!(code, 0, "{err}");
    assert!(!out.contains(SECRET_OPENCODE) && !err.contains(SECRET_OPENCODE));
    let test: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(test["results"][0]["provider"], "opencode");
    assert_eq!(test["results"][0]["name"], "OpenCode Go");
    assert_eq!(test["results"][0]["model"], "deepseek-v4.1-flash");
    assert_eq!(test["results"][0]["ok"], true);
    assert!(test["results"][0]["reply"]
        .as_str()
        .unwrap()
        .contains("ANSWER"));
    assert_eq!(chat_calls(&fake), before + 1);

    // Alias + model override work (deepseek-v4-pro is another Go model).
    let (code, out, err) = run_bin(
        &["models", "set-model", "opencode-go", "deepseek-v4-pro"],
        &env,
        None,
    );
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("deepseek-v4-pro"), "{out}");
    let st = run_json(&["models", "--json"], &env, None);
    let oc = st["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "opencode")
        .unwrap();
    assert_eq!(oc["model"], "deepseek-v4-pro");
    let (code, out, _) = run_bin(&["models", "test", "opencode", "--json"], &env, None);
    assert_eq!(code, 0);
    let test: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(test["results"][0]["model"], "deepseek-v4-pro");

    // Research with only the OpenCode provider works end-to-end.
    let before = chat_calls(&fake);
    let r = run_json(&["research", "--models", "opencode", "--json"], &env, None);
    assert_eq!(r["providers_requested"], json!(["opencode"]));
    assert_eq!(r["models"].as_array().unwrap().len(), 1);
    assert_eq!(r["models"][0]["provider"], "opencode");
    assert_eq!(r["models"][0]["ok"], true);
    assert!(chat_calls(&fake) > before);
    let out = r.to_string();
    assert!(!out.contains(SECRET_OPENCODE));
}

#[test]
fn play_ai_check_endpoint_uses_saved_play_and_returns_model_answers() {
    let fake = FakeServer::start(market_router());
    let dir = tempdir().unwrap();
    let env = model_env(&fake, dir.path());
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
        let n = reader.read_line(&mut line).unwrap();
        assert!(n > 0, "dashboard exited before printing URL");
        if let Some(u) = line.trim().strip_prefix("7 Plays dashboard: ") {
            url = u.to_string();
            break;
        }
    }
    let addr = url
        .trim_start_matches("http://")
        .trim_end_matches('/')
        .to_string();
    let post = |path: &str, payload: Value| -> (u16, Value, String) {
        let mut stream = TcpStream::connect(&addr).expect("connect dashboard");
        stream
            .set_read_timeout(Some(Duration::from_secs(30)))
            .unwrap();
        let body = payload.to_string();
        let req = format!(
            "POST {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(req.as_bytes()).unwrap();
        let mut buf = String::new();
        stream.read_to_string(&mut buf).unwrap();
        let (head, b) = buf.split_once("\r\n\r\n").unwrap_or(("", ""));
        let status = head
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        (
            status,
            serde_json::from_str(b).unwrap_or(Value::Null),
            b.to_string(),
        )
    };
    let (status, _, body) = dashboard_request(&addr, "GET", "/api/daily-mover");
    assert_eq!(status, 200, "{body}");
    let slate_api: Value = serde_json::from_str(&body).unwrap();
    let slate = &slate_api["slate"];
    let play = &slate["plays"][0];
    let session = slate["session_date"].as_str().unwrap();
    let play_id = play["id"].as_str().unwrap();
    let symbol = play["symbol"].as_str().unwrap();
    let (status, _, page) = dashboard_request(&addr, "GET", "/daily-mover");
    assert_eq!(status, 200);
    assert!(page.contains("class=\"ai-check-btn\""));
    assert!(page.contains("data-symbol=\"") || page.contains("data-symbol"));
    assert!(page.contains("checkPlayWithAI(this)"));

    let before = chat_calls(&fake);
    let (status, v, body) = post(
        "/api/play-ai-check",
        json!({"symbol": symbol, "strategy_id": "daily_mover", "play_id": play_id, "session_date": session}),
    );
    assert_eq!(status, 200, "{body}");
    assert_eq!(v["kind"], "investor-mcp/model-play-check");
    assert_eq!(v["symbol"], symbol);
    assert_eq!(v["play_id"], play_id);
    assert_eq!(v["strategy_id"], "daily_mover");
    assert_eq!(v["answers"].as_array().unwrap().len(), 3, "{v}");
    assert!(v["answers"]
        .as_array()
        .unwrap()
        .iter()
        .all(|a| a["ok"] == true));
    assert_eq!(chat_calls(&fake) - before, 3);
    assert!(v["plan_summary"].as_str().unwrap().contains(symbol));

    let (status, v, _) = post("/api/play-ai-check", json!({"symbol": ""}));
    assert_eq!(status, 400);
    assert!(
        v["error"].as_str().unwrap().contains("symbol is required"),
        "{v}"
    );

    let _ = child.kill();
    let _ = child.wait();
}
