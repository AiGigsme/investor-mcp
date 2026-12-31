//! Command-line interface: stdio MCP server plus handy local commands.

use crate::config::Config;
use crate::dashboard;
use crate::guide;
use crate::http::HttpClient;
use crate::mcp;
use crate::models;
use crate::paper::PaperState;
use crate::playbook::{self, PlaybookBundle};
use crate::research;
use crate::robinhood;
use crate::strategies;
use crate::tools::{tool_definitions, Ctx};
use crate::util::{next_session_date, now_unix, truncate_chars};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::io::{IsTerminal, Read};
use std::time::{Duration, Instant};

const HELP: &str = "\
investor-mcp — local-first market research MCP server (public data + paper trading + daily 7 Plays)

USAGE:
    investor-mcp [serve] [--quiet]           Run the MCP server over stdio (default)
    investor-mcp playbook [--refresh] [--json] [--open]
                                             Today's / next session's 7 Plays slate (saves JSON + HTML)
    investor-mcp review [--json]             Live status & IF FLAT / IF IN action for the saved slate
    investor-mcp daily-mover [--refresh] [--json] [--open]
                                             Daily Mover slate: same-session $1–4+ stock swings, exit 15:50 ET
    investor-mcp ride-sell [--refresh] [--json] [--open]
                                             Ride & Sell slate: pre-earnings run-up, sell before the release
    investor-mcp smalls [--refresh] [--json] [--open]
                                             Smalls slate: $1–$5 stocks, max $50 risk / $100 per play, 24h cycle
    investor-mcp mind-move [--refresh] [--json] [--open]
                                             Mind Move slate: daily LLM/mind-map idea, reviewed for a 24h cycle
    investor-mcp check \"R\"                     Ask which strategies line up on a ticker; rules,
                                             its own history and AI take a crack at it
                                             (saved locally; review past runs via dashboard History)
    investor-mcp check \"buy 50 AAPL at 190, sell at 192.50, stop 188.75\"
                       [--account N] [--risk PCT] [--no-ai] [--json]
                                             Judge your specific trade: rules, its own history, live news
    investor-mcp ideas [--min 1] [--max 3] [--hold 3] [--symbols A,B] [--account N] [--risk PCT]
                       [--max-price N]                        [--top 3] [--no-ai] [--json]
                                             Find swing trades that fit a $ move and tested well
    investor-mcp knowledge [--json] [--open] The sourced knowledge map behind check and ideas
    investor-mcp core [--json] [--open]       Three systematic ETF models: factor rotation, risk parity, income overlay
    investor-mcp summary [--json] [--open]   Strategy summary: shadow performance of every strategy/play
    investor-mcp dashboard [--port 8787] [--open] [--refresh]
                                             Local app on 127.0.0.1: 7 Plays, Daily Mover, Ride & Sell, Smalls,
                                             Mind Move, Summary, AI keys and Connect Robinhood
    investor-mcp models [--json]             List optional AI providers: Muse 1.1, xAI, Perplexity, OpenCode Go
    investor-mcp models set-key <provider> [--stdin]
                                             Save an API key (hidden prompt; never printed) to secrets.json
                                             (or use 🔑 Models & keys inside `investor-mcp dashboard`)
    investor-mcp models remove-key <provider>
    investor-mcp models set-model <provider> <model>
    investor-mcp models set-base <provider> <url>
    investor-mcp models test [providers...] [--json]
                                             Tiny live connectivity test for configured providers
    investor-mcp research [--models muse,xai,perplexity,opencode] [--refresh] [--no-web] [--json]
                                             Have AI models research the 7 plays + suggest a new strategy
    investor-mcp ask <question...> [--models ...] [--no-web] [--no-context] [--json]
                                             Ask the models a free-form question (with slate context)
    investor-mcp strategy [idea...] [--models ...] [--no-web] [--json]
                                             Ask the models for a new, testable 7-day strategy
    investor-mcp tools [--json]              List available MCP tools
    investor-mcp call <tool> [json|--args-file FILE] [--json]
                                             Call one tool directly and print JSON
    investor-mcp resources                   List MCP resources (markdown guides)
    investor-mcp resource <uri>              Print one resource, e.g. investor://guide
    investor-mcp doctor                      Check local state and public data sources
    investor-mcp help | version

EXAMPLES:
    investor-mcp playbook --open
    investor-mcp daily-mover --open
    investor-mcp ride-sell --open
    investor-mcp smalls --open
    investor-mcp mind-move --open
    investor-mcp core --open
    investor-mcp summary --open
    investor-mcp dashboard --open
    investor-mcp models set-key perplexity        # paste key at hidden prompt (never printed)
    investor-mcp models set-key xai
    investor-mcp models set-key muse
    investor-mcp models test
    investor-mcp research                           # AI research on the 7 plays + new strategy ideas
    investor-mcp ask \"What earnings or news risks hit today's 7 plays?\"
    investor-mcp strategy \"A gap-and-go momentum strategy for the first 7 days\"
    investor-mcp call daily_playbook '{\"refresh\":true}'
    investor-mcp call robinhood_quote '{\"symbols\":[\"AAPL\",\"SPY\"]}'
    investor-mcp call paper_buy '{\"symbol\":\"AAPL\",\"notional\":1000}'
    investor-mcp doctor

MCP CLIENT CONFIG (Claude Code):
    claude mcp add investor -- /absolute/path/to/investor-mcp serve

ENVIRONMENT:
    INVESTOR_MCP_HOME         State directory (default ~/.investor-mcp)
    INVESTOR_HTTP_TIMEOUT     Per-request timeout seconds (default 25)
    INVESTOR_LLM_TIMEOUT      AI provider request timeout seconds (default 120)
    INVESTOR_CACHE_TTL        In-memory JSON GET cache seconds (default 10, 0 = off)
    INVESTOR_ROBINHOOD_BASE   Default https://api.robinhood.com
    INVESTOR_ROBINHOOD_MCP_URL Default https://agent.robinhood.com/mcp/trading
    INVESTOR_GAMMA_BASE / INVESTOR_CLOB_BASE / INVESTOR_KALSHI_BASE
    INVESTOR_STOCKTWITS_BASE / INVESTOR_GOOGLE_NEWS_BASE   (mostly for testing)
    INVESTOR_YAHOO_BASE       Dividend Bank chart-dividend source (default Yahoo Finance)
    XAI_API_KEY / PERPLEXITY_API_KEY / MUSE_API_KEY (or MODEL_API_KEY) / OPENCODE_API_KEY (or OPENCODE_GO_API_KEY)
                                             optional AI keys; env wins over secrets.json
    INVESTOR_XAI_MODEL / INVESTOR_PERPLEXITY_MODEL / INVESTOR_MUSE_MODEL / INVESTOR_OPENCODE_MODEL
                                             override model ids
    INVESTOR_XAI_BASE / INVESTOR_PERPLEXITY_BASE / INVESTOR_MUSE_BASE / INVESTOR_OPENCODE_BASE
                                             override API base URLs

AI providers (optional, for research on the 7 plays and asking for new strategies):
    Muse 1.1 (Meta)   default model muse-ember-1.1
    xAI (Grok)        default model grok-4.20-0309-reasoning
    Perplexity        default effort fast (Agent API, live web search + citations)
    OpenCode Go       default model deepseek-v4.1-flash (OpenAI-compatible Go API; sends x-opencode-session)
    Keys are stored owner-only (0600) in ~/.investor-mcp/secrets.json or read from env; they are
    never printed or returned. Models can be wrong or hallucinate — verify facts and citations.

The 7 Plays slate is a new set of seven conditional stock/ETF trade plans for every
trading day (3 morning, 2 midday, 2 afternoon US/Eastern windows), each with an entry
rule, stop, two targets, a day-by-day management plan and a hard exit within 7 days.
It is research, not advice, and this server never places real trades. Paper trades
are simulated locally.";

pub fn run() -> i32 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    run_with_args(&args)
}

pub fn run_with_args(args: &[String]) -> i32 {
    let Some(cmd) = args.first().map(|s| s.as_str()) else {
        return serve(&[]);
    };
    match cmd {
        "serve" => serve(&args[1..]),
        "playbook" => cmd_playbook(&args[1..]),
        "review" | "play-review" => cmd_review(&args[1..]),
        "daily-mover" | "dailymover" | "mover" => cmd_strategy_cli(&args[1..], "daily_mover"),
        "ride-sell" | "ridesell" | "ride" => cmd_strategy_cli(&args[1..], "ride_sell"),
        "smalls" | "small" => cmd_strategy_cli(&args[1..], "smalls"),
        "mind-move" | "mindmove" | "mind" => cmd_strategy_cli(&args[1..], "mind_move"),
        "core" | "core-strategies" => cmd_core(&args[1..]),
        "check" | "trade-check" => cmd_check(&args[1..]),
        "ideas" | "trade-ideas" => cmd_ideas(&args[1..]),
        "knowledge" => cmd_knowledge(&args[1..]),
        "summary" | "strategy-summary" => cmd_summary(&args[1..]),
        "dashboard" => cmd_dashboard(&args[1..]),
        "models" => cmd_models(&args[1..]),
        "research" => cmd_research(&args[1..]),
        "ask" => cmd_ask(&args[1..]),
        "strategy" => cmd_strategy(&args[1..]),
        "tools" => cmd_tools(&args[1..]),
        "call" => cmd_call(&args[1..]),
        "resources" => cmd_resources(),
        "resource" => cmd_resource(&args[1..]),
        "doctor" => cmd_doctor(),
        "help" | "--help" | "-h" => {
            println!("{HELP}");
            0
        }
        "version" | "--version" | "-V" => {
            println!("investor-mcp {}", env!("CARGO_PKG_VERSION"));
            0
        }
        other => {
            eprintln!("unknown command '{other}'\n");
            eprintln!("{HELP}");
            2
        }
    }
}

fn serve(rest: &[String]) -> i32 {
    let mut quiet = false;
    for a in rest {
        match a.as_str() {
            "--quiet" | "-q" => quiet = true,
            other => {
                eprintln!("unknown serve option '{other}'; supported: --quiet");
                return 2;
            }
        }
    }
    let ctx = Ctx::new(Config::from_env());
    mcp::serve_stdio(&ctx, quiet)
}

fn cmd_playbook(rest: &[String]) -> i32 {
    let mut refresh = false;
    let mut as_json = false;
    let mut open = false;
    for a in rest {
        match a.as_str() {
            "--refresh" => refresh = true,
            "--json" => as_json = true,
            "--open" => open = true,
            other => {
                eprintln!(
                    "unknown playbook option '{other}'; supported: --refresh, --json, --open"
                );
                return 2;
            }
        }
    }
    let cfg = Config::from_env();
    let http = HttpClient::new(cfg.http_timeout_secs);
    match playbook::load_or_generate(&cfg, &http, refresh, now_unix()) {
        Ok(b) => {
            if as_json {
                let out = json!({
                    "generated_now": b.generated,
                    "session_date": b.session_date,
                    "playbook": b.playbook,
                    "review": b.review,
                    "research": b.research,
                    "paths": {
                        "json": b.json_path.display().to_string(),
                        "html": b.html_path.display().to_string(),
                    }
                });
                println!(
                    "{}",
                    serde_json::to_string_pretty(&out).unwrap_or_else(|_| out.to_string())
                );
            } else {
                print_playbook_text(&b);
            }
            if open {
                let url = format!("file://{}", b.html_path.display());
                if dashboard::open_url(&url) {
                    if !as_json {
                        println!("\nOpened in your browser: {}", b.html_path.display());
                    }
                } else if !as_json {
                    eprintln!(
                        "Could not launch a browser automatically. Open: {}",
                        b.html_path.display()
                    );
                }
            }
            0
        }
        Err(e) => {
            eprintln!("error: {e}");
            1
        }
    }
}

fn print_playbook_text(b: &PlaybookBundle) {
    let pb = &b.playbook;
    let rv = &b.review;
    let session_date = pb["session_date"].as_str().unwrap_or("");
    let weekday = pb["session_weekday"].as_str().unwrap_or("");
    let session_state = rv["session_status"].as_str().unwrap_or("");
    println!();
    println!(
        "7 PLAYS · {} {}  [{}]",
        weekday,
        session_date,
        playbook::session_status_label(session_state)
    );
    let regime = pb["market_regime"]["label"].as_str().unwrap_or("CAUTIOUS");
    print!("Market regime: {regime}");
    if let Some(spy) = pb["market_regime"]["spy"].as_object() {
        print!(
            "  ·  SPY ${:.2}  RSI {:.1}  5d {:+.2}%  1mo {:+.2}%",
            spy.get("price").and_then(|v| v.as_f64()).unwrap_or(0.0),
            spy.get("rsi14").and_then(|v| v.as_f64()).unwrap_or(0.0),
            spy.get("momentum_5d_pct")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0),
            spy.get("momentum_1mo_pct")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0),
        );
    }
    println!();
    println!(
        "Generated {}  ·  Live check {}  ·  A new slate every trading day",
        pb["generated_at_et"].as_str().unwrap_or(""),
        rv["as_of_et"].as_str().unwrap_or("")
    );
    println!("Summary: {}", rv["summary"].as_str().unwrap_or("—"));
    if let Some(m) = pb["mind"]["summary"].as_str().filter(|m| !m.is_empty()) {
        println!("{m}");
    }
    if let Some(r) = &b.research {
        let models = r["models"].as_array().cloned().unwrap_or_default();
        let ok = models
            .iter()
            .filter(|m| m["ok"].as_bool().unwrap_or(false))
            .count();
        println!(
            "AI research: {}/{} models ok · asked {} · {}",
            ok,
            models.len(),
            r["generated_at_et"].as_str().unwrap_or(""),
            if r["cached"].as_bool().unwrap_or(false) {
                "cached"
            } else {
                "fresh"
            }
        );
    }
    if let Some(notes) = pb["market_regime"]["notes"].as_array() {
        for note in notes {
            if let Some(n) = note.as_str() {
                println!("  {n}");
            }
        }
    }
    let live: HashMap<&str, &Value> = rv["plays"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .map(|r| (r["id"].as_str().unwrap_or(""), r))
                .collect()
        })
        .unwrap_or_default();
    let plays = pb["plays"].as_array().cloned().unwrap_or_default();
    let slot_defs = [
        ("MORNING", "Morning", "09:30–11:00 ET"),
        ("MIDDAY", "Midday", "11:00–14:00 ET"),
        ("AFTERNOON", "Afternoon", "14:00–15:45 ET"),
    ];
    for (key, label, window) in slot_defs {
        println!();
        println!("── {label} · {window} ─────────────────────────────────────────");
        for p in plays.iter().filter(|p| p["slot"].as_str() == Some(key)) {
            let entry_type = p["entry"]["type"].as_str().unwrap_or("");
            let low = p["entry"]["low"].as_f64().unwrap_or(0.0);
            let high = p["entry"]["high"].as_f64().unwrap_or(0.0);
            let trigger = p["entry"]["trigger"].as_f64();
            let entry_line = if entry_type == "STOP_BREAKOUT" {
                format!(
                    "buy-stop trigger ${} (zone ${}–${})",
                    playbook::price_str(trigger.unwrap_or(low)),
                    playbook::price_str(low),
                    playbook::price_str(high)
                )
            } else if entry_type == "LIMIT_SUPPORT" {
                format!(
                    "buy-limit ${}–${} after stabilization",
                    playbook::price_str(low),
                    playbook::price_str(high)
                )
            } else {
                format!(
                    "buy-limit ${}–${}",
                    playbook::price_str(low),
                    playbook::price_str(high)
                )
            };
            println!(
                "  #{} {}  · {} · {} · grade {} ({:.1} conviction)",
                p["rank"],
                p["symbol"].as_str().unwrap_or(""),
                p["style"].as_str().unwrap_or(""),
                p["direction"].as_str().unwrap_or("LONG"),
                p["grade"].as_str().unwrap_or("C"),
                p["conviction"].as_f64().unwrap_or(0.0)
            );
            println!("     Entry:   {entry_line}");
            println!(
                "     Risk:    stop ${} ({:.2}%)  ·  T1 ${} (+{:.1}% / {:.1}R, sell 50%)  ·  T2 ${} (+{:.1}% / {:.1}R)",
                playbook::price_str(p["stop"].as_f64().unwrap_or(0.0)),
                p["stop_pct_from_entry"].as_f64().unwrap_or(0.0),
                playbook::price_str(p["target_1"].as_f64().unwrap_or(0.0)),
                p["upside_to_t1_pct"].as_f64().unwrap_or(0.0),
                p["reward_risk_t1"].as_f64().unwrap_or(0.0),
                playbook::price_str(p["target_2"].as_f64().unwrap_or(0.0)),
                p["upside_to_t2_pct"].as_f64().unwrap_or(0.0),
                p["reward_risk_t2"].as_f64().unwrap_or(0.0),
            );
            println!(
                "     Size:    {:.0} sh ≈ ${:.2} (${:.2} at risk on a ${:.0} account)  ·  exit by {} 15:30 ET",
                p["sizing_example"]["shares"].as_f64().unwrap_or(0.0),
                p["sizing_example"]["position_value"].as_f64().unwrap_or(0.0),
                p["sizing_example"]["risk_dollars"].as_f64().unwrap_or(0.0),
                p["sizing_example"]["account_size"].as_f64().unwrap_or(0.0),
                p["exit_by"].as_str().unwrap_or("")
            );
            if let Some(l) = live.get(p["id"].as_str().unwrap_or("")) {
                let price = l["current_price"]
                    .as_f64()
                    .map(|x| {
                        format!(
                            "${} ({:+.2}%)",
                            playbook::price_str(x),
                            l["change_pct"].as_f64().unwrap_or(0.0)
                        )
                    })
                    .unwrap_or_else(|| "live price n/a".into());
                println!(
                    "     Live:    {} · {price}",
                    l["status"].as_str().unwrap_or("UNKNOWN")
                );
                if let Some(a) = l["action_now"].as_str() {
                    println!("     Do now:  {a}");
                }
            }
            println!("     Why:     {}", p["thesis"].as_str().unwrap_or(""));
            if let Some(r) = &b.research {
                if let Some(line) = ai_line_for(r, p["id"].as_str().unwrap_or("")) {
                    println!("     {line}");
                }
            }
            println!("     Paper:   {}", p["paper_hint"].as_str().unwrap_or(""));
        }
    }
    if let Some(r) = &b.research {
        if let Some(models) = r["models"].as_array() {
            let ideas: Vec<String> = models
                .iter()
                .filter(|m| m["ok"].as_bool().unwrap_or(false))
                .filter_map(|m| {
                    m["strategy_idea"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .map(|s| {
                            format!(
                                "{:<12} {}",
                                m["label"].as_str().unwrap_or("AI"),
                                truncate_chars(s, 460)
                            )
                        })
                })
                .collect();
            if !ideas.is_empty() {
                println!();
                println!("New strategy ideas from the AI panel:");
                for idea in ideas {
                    println!("  {idea}");
                }
            }
        }
    }
    println!();
    println!("Saved JSON: {}", b.json_path.display());
    println!("Saved HTML: {}", b.html_path.display());
    println!(
        "Latest HTML: {}",
        b.html_path.with_file_name("latest.html").display()
    );
    println!(
        "Tip: `investor-mcp playbook --open` opens the card view; `investor-mcp dashboard --open` serves a live local app."
    );
    println!(
        "Conditional research plans only — not investment advice. If an entry does not trigger inside its window, skip it; honor stops and the 7-day exit. No real orders are placed."
    );
}

fn cmd_review(rest: &[String]) -> i32 {
    let mut as_json = false;
    for a in rest {
        match a.as_str() {
            "--json" => as_json = true,
            other => {
                eprintln!("unknown review option '{other}'; supported: --json");
                return 2;
            }
        }
    }
    let cfg = Config::from_env();
    let http = HttpClient::new(cfg.http_timeout_secs);
    let now = now_unix();
    let (session_date, _) = next_session_date(now);
    let (json_path, _) = playbook::playbook_paths(&cfg, &session_date);
    if !json_path.exists() {
        eprintln!(
            "no 7 Plays slate saved for {session_date} yet. Run `investor-mcp playbook` first."
        );
        return 1;
    }
    let pb: Value = match fs::read_to_string(&json_path)
        .map_err(|e| e.to_string())
        .and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string()))
    {
        Ok(v) => v,
        Err(e) => {
            eprintln!("could not read {}: {e}", json_path.display());
            return 1;
        }
    };
    let review = playbook::review_playbook(&pb, &http, &cfg.robinhood_base, now);
    if as_json {
        let out = json!({"session_date": session_date, "review": review});
        println!(
            "{}",
            serde_json::to_string_pretty(&out).unwrap_or_else(|_| out.to_string())
        );
    } else {
        println!(
            "7 PLAYS · LIVE REVIEW — {} [{}] as of {}",
            session_date,
            review["session_status_label"].as_str().unwrap_or(""),
            review["as_of_et"].as_str().unwrap_or("")
        );
        println!("Summary: {}", review["summary"].as_str().unwrap_or("—"));
        for row in review["plays"].as_array().into_iter().flatten() {
            let price = row["current_price"]
                .as_f64()
                .map(|x| {
                    format!(
                        "${} ({:+.2}%)",
                        playbook::price_str(x),
                        row["change_pct"].as_f64().unwrap_or(0.0)
                    )
                })
                .unwrap_or_else(|| "live price n/a".into());
            println!(
                "  #{} {} · {} [{}] · {price}",
                row["rank"],
                row["symbol"].as_str().unwrap_or(""),
                row["status"].as_str().unwrap_or("UNKNOWN"),
                row["timing"].as_str().unwrap_or("")
            );
            println!("     {}", row["action_now"].as_str().unwrap_or(""));
        }
    }
    0
}

fn cmd_strategy_cli(rest: &[String], id: &str) -> i32 {
    let mut refresh = false;
    let mut as_json = false;
    let mut open = false;
    for a in rest {
        match a.as_str() {
            "--refresh" => refresh = true,
            "--json" => as_json = true,
            "--open" => open = true,
            other => {
                eprintln!("unknown option '{other}'; supported: --refresh, --json, --open");
                return 2;
            }
        }
    }
    let cfg = Config::from_env();
    let http = HttpClient::new(cfg.http_timeout_secs);
    let meta = match strategies::meta(strategies::normalize_strategy(id).unwrap_or(id)) {
        Some(m) => m,
        None => {
            eprintln!("unknown strategy '{id}'");
            return 2;
        }
    };
    match strategies::load_or_generate(&cfg, &http, id, refresh, now_unix()) {
        Ok(b) => {
            if as_json {
                let out = json!({
                    "generated_now": b.generated,
                    "strategy_id": b.strategy_id,
                    "strategy_name": b.name,
                    "session_date": b.session_date,
                    "slate": b.slate,
                    "review": b.review,
                    "performance": b.performance,
                    "paths": {
                        "json": b.json_path.display().to_string(),
                        "html": b.html_path.display().to_string(),
                    }
                });
                println!("{}", pretty_json(&out));
            } else {
                strategies::print_strategy_text(meta, &b);
            }
            if open {
                let url = format!("file://{}", b.html_path.display());
                if dashboard::open_url(&url) {
                    if !as_json {
                        println!("\nOpened in your browser: {}", b.html_path.display());
                    }
                } else if !as_json {
                    eprintln!(
                        "Could not launch a browser automatically. Open: {}",
                        b.html_path.display()
                    );
                }
            }
            0
        }
        Err(e) => {
            eprintln!("error: {e}");
            1
        }
    }
}

/// Split `--flag value` pairs and bare switches from free text.
fn split_flags(
    rest: &[String],
    valued: &[&str],
    switches: &[&str],
) -> Result<(HashMap<String, String>, Vec<String>), String> {
    let mut flags = HashMap::new();
    let mut words = Vec::new();
    let mut it = rest.iter();
    while let Some(a) = it.next() {
        if switches.contains(&a.as_str()) {
            flags.insert(a.clone(), String::new());
        } else if valued.contains(&a.as_str()) {
            let v = it.next().ok_or_else(|| format!("{a} needs a value"))?;
            flags.insert(a.clone(), v.clone());
        } else if a.starts_with("--") {
            return Err(format!(
                "unknown option '{a}'; supported: {}",
                [valued, switches].concat().join(", ")
            ));
        } else {
            words.push(a.clone());
        }
    }
    Ok((flags, words))
}

fn flag_num(flags: &HashMap<String, String>, key: &str) -> Result<Option<f64>, String> {
    flags
        .get(key)
        .map(|v| {
            v.replace(['$', ','], "")
                .parse::<f64>()
                .map_err(|_| format!("{key} must be a number, got '{v}'"))
        })
        .transpose()
}

fn run_trade_tool(tool: &str, args: Result<(Value, bool), String>, show: fn(&Value)) -> i32 {
    let (args, as_json) = match args {
        Ok(x) => x,
        Err(e) => {
            eprintln!("error: {e}");
            return 2;
        }
    };
    match Ctx::new(Config::from_env()).call(tool, &args) {
        Ok(v) if as_json => {
            println!(
                "{}",
                serde_json::to_string_pretty(&v).unwrap_or_else(|_| v.to_string())
            );
            0
        }
        Ok(v) => {
            show(&v);
            0
        }
        Err(e) => {
            eprintln!("error: {e}");
            1
        }
    }
}

fn cmd_check(rest: &[String]) -> i32 {
    let args = split_flags(rest, &["--account", "--risk"], &["--no-ai", "--json"]).and_then(
        |(flags, words)| {
            if words.is_empty() {
                return Err("enter a ticker or describe the trade, for example: investor-mcp check \"R\" or investor-mcp check \"buy 50 AAPL at 190, sell at 192.50, stop 188.75\"".into());
            }
            Ok((
                json!({
                    "text": words.join(" "),
                    "account": flag_num(&flags, "--account")?,
                    "risk_pct": flag_num(&flags, "--risk")?,
                    "ai": !flags.contains_key("--no-ai"),
                }),
                flags.contains_key("--json"),
            ))
        },
    );
    run_trade_tool("trade_check", args, |v| {
        print_trade(v);
        println!("\n{}", v["disclaimer"].as_str().unwrap_or(""));
    })
}

fn cmd_ideas(rest: &[String]) -> i32 {
    let args = split_flags(
        rest,
        &[
            "--max-price",
            "--min",
            "--max",
            "--hold",
            "--symbols",
            "--account",
            "--risk",
            "--top",
        ],
        &["--no-ai", "--json"],
    )
    .and_then(|(flags, words)| {
        if let Some(w) = words.first() {
            return Err(format!(
                "unexpected '{w}'; use --symbols {w} to pick stocks"
            ));
        }
        let mut args = json!({"ai": !flags.contains_key("--no-ai")});
        for (flag, key) in [
            ("--max-price", "max_price"),
            ("--min", "min_move"),
            ("--max", "max_move"),
            ("--hold", "max_hold_sessions"),
            ("--account", "account"),
            ("--risk", "risk_pct"),
            ("--top", "top"),
        ] {
            if let Some(x) = flag_num(&flags, flag)? {
                args[key] = if matches!(flag, "--hold" | "--top") {
                    json!(x as i64)
                } else {
                    json!(x)
                };
            }
        }
        if let Some(s) = flags.get("--symbols") {
            args["symbols"] = json!(s.split(',').map(str::trim).collect::<Vec<_>>());
        }
        Ok((args, flags.contains_key("--json")))
    });
    run_trade_tool("trade_ideas", args, |v| {
        println!("\n{}", v["headline"].as_str().unwrap_or(""));
        let f = &v["funnel"];
        println!(
            "Scanned {} stocks, {} live setups, {} fit your range, {} of those made money when replayed.",
            f["stocks_scanned"], f["setups_live"], f["priced"], f["made_money_in_replay"]
        );
        for i in v["ideas"].as_array().into_iter().flatten() {
            print_trade(i);
        }
        println!("\n{}", v["disclaimer"].as_str().unwrap_or(""));
    })
}

fn print_plan(p: &Value) {
    let usd = |k: &str| format!("${:.2}", p[k].as_f64().unwrap_or(0.0));
    print!(
        "  {} {} · sell {} · stop {} · out by {}",
        p["order"].as_str().unwrap_or("Buy"),
        usd("entry"),
        usd("target"),
        usd("stop"),
        p["exit_by"].as_str().unwrap_or("")
    );
    match p["shares"].as_f64() {
        Some(s) => println!(
            " · {s} shares (+{} / -{})",
            usd("gain_at_target"),
            usd("loss_at_stop")
        ),
        None => println!(),
    }
}

fn print_trade(v: &Value) {
    let text = |x: &Value| x.as_str().unwrap_or("").to_string();
    println!("\n{}", text(&v["headline"]));
    if v["mode"] == "symbol_scan" {
        for s in v["strategies"].as_array().into_iter().flatten() {
            let tag = if s["lines_up"] == true {
                "LINES UP"
            } else if s["active"] == true {
                "active, not confirmed"
            } else {
                "not live now"
            };
            println!(
                "  Strategy · {} — {} · verdict {} ({}). {}",
                text(&s["label"]),
                tag,
                text(&s["verdict"]),
                s["score"],
                text(&s["summary"])
            );
        }
        for p in v["saved_plays"].as_array().into_iter().flatten() {
            println!(
                "  Saved slate: {} · {} · grade {} · mind {} — entry {}, stop {}, T1 {}, exit {}",
                text(&p["strategy_name"]),
                text(&p["style"]),
                text(&p["grade"]),
                text(&p["mind_verdict"]),
                p["entry"],
                p["stop"],
                p["target_1"],
                text(&p["exit_by"])
            );
        }
    }
    print_plan(&v["plan"]);
    println!("  {}", text(&v["evidence_text"]));
    if v["strategy"].is_object() {
        println!(
            "  Strategy: {}. {} {}",
            text(&v["strategy"]["label"]),
            text(&v["strategy"]["summary"]),
            text(&v["strategy"]["why_better"])
        );
        println!("  {}", text(&v["edge_text"]));
    }
    for n in v["notes"].as_array().into_iter().flatten() {
        println!("  ! {}", text(n));
    }
    for c in v["checks"].as_array().into_iter().flatten() {
        match c["status"].as_str() {
            Some("FAIL") => println!("  x {}", text(&c["message"])),
            Some("UNKNOWN") => println!("  ? {}", text(&c["message"])),
            _ => {}
        }
    }
    let r = &v["research"];
    if r["status"] == "ok" {
        println!(
            "  Live research ({}): {}",
            text(&r["verdict"]),
            text(&r["summary"])
        );
        for x in r["risks"].as_array().into_iter().flatten() {
            println!("    risk: {}", text(x));
        }
        for x in r["citations"].as_array().into_iter().flatten().take(5) {
            println!("    {}", text(x));
        }
    } else {
        println!("  Live research: {}", text(&r["message"]));
    }
    for o in v["second_opinions"].as_array().into_iter().flatten() {
        let said = if o["status"] == "ok" {
            &o["summary"]
        } else {
            &o["message"]
        };
        println!(
            "  Blind review, {} ({}): {}",
            text(&o["name"]),
            o["verdict"].as_str().unwrap_or("no answer"),
            text(said)
        );
    }
    let s = &v["suggestion"];
    if s.is_object() {
        println!("  Suggestion: {}", text(&s["text"]));
        if s["found"] != true && s["changes"].as_array().is_some_and(|c| !c.is_empty()) {
            println!("  These changes would fix its structure, but the fixed version did not test well enough either:");
        }
        for c in s["changes"].as_array().into_iter().flatten() {
            println!("    - {}", text(c));
        }
        if s["found"] == true {
            print!("  ");
            print_plan(&s["plan"]);
            println!("    {}", text(&s["evidence_text"]));
        }
    }
}

fn cmd_knowledge(rest: &[String]) -> i32 {
    let flags = match split_flags(rest, &[], &["--json", "--open"]) {
        Ok((f, w)) if w.is_empty() => f,
        Ok((_, w)) => {
            eprintln!("error: unexpected '{}'", w[0]);
            return 2;
        }
        Err(e) => {
            eprintln!("error: {e}");
            return 2;
        }
    };
    let cfg = Config::from_env();
    let map = crate::knowledge::load(&cfg);
    if flags.contains_key("--json") {
        println!("{}", serde_json::to_string_pretty(&map).unwrap_or_default());
    } else {
        for b in &map.branches {
            println!("\n{}: {}", b.label, b.summary);
            for n in map.nodes.iter().filter(|n| n.branch == b.id) {
                println!("  - {}. {}", n.label, n.claim);
            }
        }
        println!("\nStrategies:");
        for s in &map.strategies {
            println!("  - {}. {}", s.label, s.summary);
        }
        for w in &map.warnings {
            eprintln!("warning: {w}");
        }
        println!(
            "\nAdd your own as JSON files in {}",
            crate::knowledge::knowledge_dir(&cfg).display()
        );
    }
    if flags.contains_key("--open") {
        match crate::intelligence_html::save_static(&cfg) {
            Ok(p) => {
                dashboard::open_url(&format!("file://{}", p.display()));
            }
            Err(e) => {
                eprintln!("error: {e}");
                return 1;
            }
        }
    }
    0
}

fn cmd_core(rest: &[String]) -> i32 {
    let mut as_json = false;
    let mut open = false;
    for a in rest {
        match a.as_str() {
            "--json" => as_json = true,
            "--open" => open = true,
            other => {
                eprintln!("unknown core option '{other}'; supported: --json, --open");
                return 2;
            }
        }
    }
    let cfg = Config::from_env();
    let http = HttpClient::new(cfg.http_timeout_secs);
    let v = crate::core::build_cached(&cfg, &http, now_unix());
    let path = crate::performance::strategies_dir(&cfg)
        .join(crate::core::CORE_STRATEGIES_ID)
        .join("latest.html");
    let html = crate::core_html::render(&v, false, None);
    let _ = crate::util::write_private_atomic(&path, html.as_bytes());
    if as_json {
        println!("{}", pretty_json(&v));
    } else {
        println!();
        println!(
            "CORE STRATEGIES · systematic ETF models · as of {}",
            v["as_of_date"].as_str().unwrap_or("")
        );
        println!("  {}", v["note"].as_str().unwrap_or(""));
        for st in v["strategies"].as_array().into_iter().flatten() {
            let m = &st["metrics"];
            let b = &st["benchmark"];
            println!();
            println!(
                "── {} ──────────────────────────────",
                st["name"].as_str().unwrap_or("")
            );
            println!("   {}", st["description"].as_str().unwrap_or(""));
            println!(
                "   CAGR {:+.2}% (SPY {:+.2}%) · vol {:.2}% · Sharpe {:.2} · max DD {:+.2}%",
                m["cagr_pct"].as_f64().unwrap_or(0.0),
                b["cagr_pct"].as_f64().unwrap_or(0.0),
                m["volatility_pct"].as_f64().unwrap_or(0.0),
                m["sharpe"].as_f64().unwrap_or(0.0),
                m["max_drawdown_pct"].as_f64().unwrap_or(0.0)
            );
            println!(
                "   Regime: {}",
                st["regime"]["label"].as_str().unwrap_or("")
            );
            println!("   Allocation:");
            for a in st["allocation"].as_array().into_iter().flatten() {
                println!(
                    "     {:<6} {:>5.1}%  {}",
                    a["symbol"].as_str().unwrap_or(""),
                    a["weight_pct"].as_f64().unwrap_or(0.0),
                    a["name"].as_str().unwrap_or("")
                );
            }
        }
        if !v["errors"].as_array().map(|a| a.is_empty()).unwrap_or(true) {
            println!();
            println!("Data gaps:");
            for e in v["errors"].as_array().into_iter().flatten() {
                println!("  - {}", e.as_str().unwrap_or(""));
            }
        }
        println!();
        println!("Saved HTML: {}", path.display());
    }
    if open {
        let url = format!("file://{}", path.display());
        if dashboard::open_url(&url) && !as_json {
            println!("Opened in your browser: {}", path.display());
        }
    }
    0
}

fn cmd_summary(rest: &[String]) -> i32 {
    let mut as_json = false;
    let mut open = false;
    for a in rest {
        match a.as_str() {
            "--json" => as_json = true,
            "--open" => open = true,
            other => {
                eprintln!("unknown summary option '{other}'; supported: --json, --open");
                return 2;
            }
        }
    }
    let cfg = Config::from_env();
    let http = HttpClient::new(cfg.http_timeout_secs);
    match strategies::strategy_summary(&cfg, &http, now_unix()) {
        Ok(summary) => {
            if as_json {
                println!("{}", pretty_json(&summary));
            } else {
                strategies::print_summary_text(&summary);
                println!();
                println!(
                    "Saved summary HTML: {}",
                    strategies::summary_path(&cfg).display()
                );
            }
            if open {
                let url = format!("file://{}", strategies::summary_path(&cfg).display());
                if dashboard::open_url(&url) {
                    if !as_json {
                        println!(
                            "Opened in your browser: {}",
                            strategies::summary_path(&cfg).display()
                        );
                    }
                } else if !as_json {
                    eprintln!(
                        "Could not launch a browser automatically. Open: {}",
                        strategies::summary_path(&cfg).display()
                    );
                }
            }
            0
        }
        Err(e) => {
            eprintln!("error: {e}");
            1
        }
    }
}

fn cmd_dashboard(rest: &[String]) -> i32 {
    let mut port: u16 = 8787;
    let mut open = false;
    let mut refresh = false;
    let mut i = 0;
    while i < rest.len() {
        match rest[i].as_str() {
            "--open" => open = true,
            "--refresh" => refresh = true,
            "--port" => {
                i += 1;
                if i >= rest.len() {
                    eprintln!("--port requires a number");
                    return 2;
                }
                match rest[i].parse::<u16>() {
                    Ok(p) => port = p,
                    Err(_) => {
                        eprintln!("invalid port '{}'", rest[i]);
                        return 2;
                    }
                }
            }
            other => {
                eprintln!(
                    "unknown dashboard option '{other}'; supported: --port N, --open, --refresh"
                );
                return 2;
            }
        }
        i += 1;
    }
    let cfg = Config::from_env();
    let http = HttpClient::new(cfg.http_timeout_secs);
    match dashboard::serve_dashboard(&cfg, &http, port, open, refresh) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("error: {e}");
            1
        }
    }
}

fn ai_line_for(r: &Value, play_id: &str) -> Option<String> {
    let entries = r["per_play"].get(play_id)?.as_array()?;
    if entries.is_empty() {
        return None;
    }
    let mut parts = Vec::new();
    for e in entries {
        let verdict = e["verdict"].as_str().unwrap_or("UNKNOWN");
        let conf = e["confidence"]
            .as_i64()
            .map(|c| c.to_string())
            .unwrap_or_else(|| "n/a".into());
        parts.push(format!(
            "{} {} {}",
            e["label"].as_str().unwrap_or("AI"),
            verdict,
            conf
        ));
    }
    let cons = &r["consensus"][play_id];
    let mut line = format!("AI:      {}", parts.join(" · "));
    if cons.is_object() {
        line.push_str(&format!(
            " → consensus {} (avg {:.0})",
            cons["verdict"].as_str().unwrap_or("UNKNOWN"),
            cons["avg_confidence"].as_f64().unwrap_or(0.0)
        ));
    }
    Some(line)
}

fn add_model_list(list: &mut Vec<String>, raw: &str) -> Result<(), String> {
    for part in raw.split(',') {
        let t = part.trim();
        if t.is_empty() {
            continue;
        }
        let id = models::normalize_provider(t).ok_or_else(|| {
            format!("unknown model provider '{t}'; use muse, xai, perplexity or opencode")
        })?;
        if !list.iter().any(|x| x == id) {
            list.push(id.to_string());
        }
    }
    Ok(())
}

fn prompt_secret_key(spec: &models::ProviderSpec, model: &str) -> Result<String, String> {
    if std::io::stdin().is_terminal() {
        eprintln!("Add API key for {} (provider id: {})", spec.name, spec.id);
        eprintln!("  model: {model}");
        eprintln!("  {}", models::key_hint(spec));
        eprintln!("  env option: {}", spec.key_envs.join(" / "));
        eprintln!(
            "Paste the {} key and press Enter (input hidden, never printed):",
            spec.name
        );
        let _ = std::process::Command::new("stty").arg("-echo").status();
        let mut line = String::new();
        let res = std::io::stdin().read_line(&mut line);
        let _ = std::process::Command::new("stty").arg("echo").status();
        eprintln!();
        res.map_err(|e| format!("could not read key: {e}"))?;
        Ok(line.trim().to_string())
    } else {
        let mut input = String::new();
        std::io::stdin()
            .read_to_string(&mut input)
            .map_err(|e| format!("could not read key from stdin: {e}"))?;
        Ok(input.lines().next().unwrap_or("").trim().to_string())
    }
}

fn print_models_status(cfg: &Config, as_json: bool) {
    let st = models::status(cfg);
    if as_json {
        println!("{}", pretty_json(&st));
        return;
    }
    println!("AI research models (optional)");
    for p in st["providers"].as_array().into_iter().flatten() {
        let ready = p["key_configured"].as_bool().unwrap_or(false);
        if ready {
            println!(
                "[ready]     {:<11} {:<18} model {} ({}) · key {}",
                p["id"].as_str().unwrap_or(""),
                p["name"].as_str().unwrap_or(""),
                p["model"].as_str().unwrap_or(""),
                p["model_source"].as_str().unwrap_or(""),
                p["key_source"].as_str().unwrap_or("")
            );
        } else {
            println!(
                "[needs key] {:<11} {:<18} model {} — add: {}",
                p["id"].as_str().unwrap_or(""),
                p["name"].as_str().unwrap_or(""),
                p["model"].as_str().unwrap_or(""),
                p["set_key_command"].as_str().unwrap_or("")
            );
        }
        println!(
            "            base: {} ({}) · web: {}",
            p["base_url"].as_str().unwrap_or(""),
            p["base_source"].as_str().unwrap_or(""),
            p["web_support"].as_str().unwrap_or("")
        );
    }
    let configured: Vec<&str> = st["configured"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| x.as_str())
        .collect();
    println!();
    if configured.is_empty() {
        println!("Configured: none — AI research/ask/strategy need at least one key (the 7 Plays themselves work without any).");
    } else {
        println!("Configured: {}", configured.join(", "));
    }
    println!(
        "Add a key (hidden prompt, stored 0600): investor-mcp models set-key <muse|xai|perplexity|opencode>"
    );
    println!("  or env: MUSE_API_KEY / MODEL_API_KEY · XAI_API_KEY · PERPLEXITY_API_KEY · OPENCODE_API_KEY");
    println!(
        "Keys are never printed or returned. Secrets file: {}",
        st["secrets_file"].as_str().unwrap_or("")
    );
    println!("Verify connectivity with: investor-mcp models test");
}

fn cmd_models(rest: &[String]) -> i32 {
    let cfg = Config::from_env();
    if rest.is_empty() || rest[0] == "--json" {
        if rest.len() > 1 {
            eprintln!("unexpected argument '{}'", rest[1]);
            return 2;
        }
        print_models_status(&cfg, !rest.is_empty());
        return 0;
    }
    match rest[0].as_str() {
        "list" | "status" => {
            let mut as_json = false;
            for a in &rest[1..] {
                if a == "--json" {
                    as_json = true;
                } else {
                    eprintln!("unknown models list option '{a}'; supported: --json");
                    return 2;
                }
            }
            print_models_status(&cfg, as_json);
            0
        }
        "set-key" => {
            let mut provider: Option<&str> = None;
            let mut stdin_flag = false;
            let mut as_json = false;
            for a in &rest[1..] {
                match a.as_str() {
                    "--stdin" => stdin_flag = true,
                    "--json" => as_json = true,
                    other if other.starts_with("--") => {
                        eprintln!("unknown option '{other}'; supported: --stdin, --json");
                        return 2;
                    }
                    other => {
                        if provider.is_none() {
                            provider = Some(other);
                        } else {
                            eprintln!("unexpected argument '{other}'");
                            return 2;
                        }
                    }
                }
            }
            let Some(p) = provider else {
                eprintln!(
                    "usage: investor-mcp models set-key <muse|xai|perplexity|opencode> [--stdin]"
                );
                return 2;
            };
            let spec = match models::resolve_spec(p) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("{e}");
                    return 2;
                }
            };
            let (model, _) = models::effective_model(&cfg, spec);
            let key = if stdin_flag {
                let mut input = String::new();
                if let Err(e) = std::io::stdin().read_to_string(&mut input) {
                    eprintln!("could not read key from stdin: {e}");
                    return 1;
                }
                input.lines().next().unwrap_or("").trim().to_string()
            } else {
                match prompt_secret_key(spec, &model) {
                    Ok(k) => k,
                    Err(e) => {
                        eprintln!("error: {e}");
                        return 1;
                    }
                }
            };
            match models::set_key(&cfg, p, &key) {
                Ok(v) => {
                    if as_json {
                        println!("{}", pretty_json(&v));
                    } else {
                        println!(
                            "Saved key for {} ({}) in {}.",
                            v["name"].as_str().unwrap_or(""),
                            v["provider"].as_str().unwrap_or(""),
                            v["stored_in"].as_str().unwrap_or("")
                        );
                        println!(
                            "  Value is never printed. Check connectivity with: investor-mcp models test {}",
                            v["provider"].as_str().unwrap_or("")
                        );
                    }
                    0
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    1
                }
            }
        }
        "remove-key" => {
            let Some(p) = rest.get(1) else {
                eprintln!("usage: investor-mcp models remove-key <muse|xai|perplexity|opencode>");
                return 2;
            };
            match models::remove_key(&cfg, p) {
                Ok(v) => {
                    println!(
                        "Removed stored key for {}: {} (configured now: {})",
                        v["provider"].as_str().unwrap_or(""),
                        v["removed_from_secrets_file"],
                        v["key_configured"]
                    );
                    if let Some(n) = v["note"].as_str() {
                        println!("  {n}");
                    }
                    0
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    1
                }
            }
        }
        "set-model" => {
            let (Some(p), Some(m)) = (rest.get(1), rest.get(2)) else {
                eprintln!("usage: investor-mcp models set-model <muse|xai|perplexity|opencode> <model-id>");
                return 2;
            };
            match models::set_model(&cfg, p, m) {
                Ok(v) => {
                    println!(
                        "Set model for {} to {} (source: {})",
                        v["id"].as_str().unwrap_or(""),
                        v["model"].as_str().unwrap_or(""),
                        v["model_source"].as_str().unwrap_or("")
                    );
                    if let Some(n) = v["note"].as_str() {
                        println!("  {n}");
                    }
                    0
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    1
                }
            }
        }
        "set-base" => {
            let (Some(p), Some(b)) = (rest.get(1), rest.get(2)) else {
                eprintln!(
                    "usage: investor-mcp models set-base <muse|xai|perplexity|opencode> <base-url>"
                );
                return 2;
            };
            match models::set_base(&cfg, p, b) {
                Ok(v) => {
                    println!(
                        "Set base URL for {} to {} (source: {})",
                        v["id"].as_str().unwrap_or(""),
                        v["base_url"].as_str().unwrap_or(""),
                        v["base_source"].as_str().unwrap_or("")
                    );
                    if let Some(n) = v["note"].as_str() {
                        println!("  {n}");
                    }
                    0
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    1
                }
            }
        }
        "test" => {
            let mut providers: Vec<String> = Vec::new();
            let mut as_json = false;
            for a in &rest[1..] {
                if a == "--json" {
                    as_json = true;
                } else if let Err(e) = add_model_list(&mut providers, a) {
                    eprintln!("{e}");
                    return 2;
                }
            }
            let requested = if providers.is_empty() {
                None
            } else {
                Some(providers.clone())
            };
            let selected = match models::select_providers(&cfg, requested.as_deref()) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("error: {e}");
                    return 1;
                }
            };
            let mut results = Vec::new();
            let mut all_ok = true;
            for spec in selected {
                match models::test_provider(&cfg, spec.id) {
                    Ok(v) => {
                        if !as_json {
                            println!(
                                "[ok]   {} · {} · replied {:?} · {} ms",
                                spec.name,
                                v["model"].as_str().unwrap_or(""),
                                truncate_chars(v["reply"].as_str().unwrap_or(""), 48),
                                v["latency_ms"].as_u64().unwrap_or(0)
                            );
                        }
                        results.push(v);
                    }
                    Err(e) => {
                        all_ok = false;
                        if !as_json {
                            println!("[FAIL] {} · {}", spec.name, e);
                        }
                        results.push(json!({"provider": spec.id, "name": spec.name, "ok": false, "error": e}));
                    }
                }
            }
            if as_json {
                println!(
                    "{}",
                    pretty_json(&json!({"ok": all_ok, "results": results}))
                );
            }
            if all_ok {
                0
            } else {
                1
            }
        }
        other => {
            eprintln!("unknown models subcommand '{other}'; use list, set-key, remove-key, set-model, set-base, test");
            2
        }
    }
}

fn pretty_json(v: &Value) -> String {
    serde_json::to_string_pretty(v).unwrap_or_else(|_| v.to_string())
}

fn print_research_text(cfg: &Config, r: &Value, html_path: &std::path::Path) {
    let session_date = r["session_date"].as_str().unwrap_or("");
    println!();
    println!(
        "AI RESEARCH · 7 PLAYS · {} · asked {} ({})",
        session_date,
        r["generated_at_et"].as_str().unwrap_or(""),
        if r["cached"].as_bool().unwrap_or(false) {
            "cached — add --refresh to ask again"
        } else {
            "fresh"
        }
    );
    println!(
        "Models requested: {}",
        r["providers_requested"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|x| x.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    );
    println!();
    for m in r["models"].as_array().into_iter().flatten() {
        if m["ok"].as_bool().unwrap_or(false) {
            println!(
                "[ok]   {} · {} · {} ms · citations {} · parsed {}",
                m["name"].as_str().unwrap_or(""),
                m["model"].as_str().unwrap_or(""),
                m["latency_ms"].as_u64().unwrap_or(0),
                m["citations"].as_array().map(|a| a.len()).unwrap_or(0),
                m["parse_ok"].as_bool().unwrap_or(false)
            );
            if let Some(ov) = m["overall"].as_str().filter(|s| !s.is_empty()) {
                println!("       Overall: {}", truncate_chars(ov, 500));
            }
            if let Some(si) = m["strategy_idea"].as_str().filter(|s| !s.is_empty()) {
                println!("       New strategy idea: {}", truncate_chars(si, 500));
            }
        } else {
            println!(
                "[FAIL] {} · {}",
                m["name"].as_str().unwrap_or(""),
                m["error"].as_str().unwrap_or("")
            );
        }
    }
    if let Some(plays) = r["per_play"].as_object() {
        if !plays.is_empty() {
            println!();
            println!("Per-play AI verdicts:");
            for (id, entries) in plays {
                let cons = &r["consensus"][id];
                println!(
                    "  {}  → consensus {} (avg {:.0})",
                    id,
                    cons["verdict"].as_str().unwrap_or("UNKNOWN"),
                    cons["avg_confidence"].as_f64().unwrap_or(0.0)
                );
                for e in entries.as_array().into_iter().flatten() {
                    let conf = e["confidence"]
                        .as_i64()
                        .map(|c| c.to_string())
                        .unwrap_or_else(|| "n/a".into());
                    println!(
                        "     {:<12} {:<7} {} — {}",
                        e["label"].as_str().unwrap_or("AI"),
                        e["verdict"].as_str().unwrap_or("UNKNOWN"),
                        conf,
                        truncate_chars(e["summary"].as_str().unwrap_or(""), 220)
                    );
                    for risk in e["risks"].as_array().into_iter().flatten().take(2) {
                        println!(
                            "        risk: {}",
                            truncate_chars(risk.as_str().unwrap_or(""), 180)
                        );
                    }
                }
            }
        }
    }
    println!();
    let rp = research::research_path(cfg, session_date);
    println!("Saved research JSON: {}", rp.display());
    println!("Saved research MD:   {}", rp.with_extension("md").display());
    println!("Updated HTML cards:  {}", html_path.display());
    println!("Research input only — models can be wrong, stale or hallucinate. Verify facts and citations; not investment advice.");
}

fn cmd_research(rest: &[String]) -> i32 {
    let mut models_list: Vec<String> = Vec::new();
    let mut refresh = false;
    let mut web = true;
    let mut as_json = false;
    let mut i = 0;
    while i < rest.len() {
        match rest[i].as_str() {
            "--refresh" => refresh = true,
            "--no-web" => web = false,
            "--json" => as_json = true,
            "--models" => {
                i += 1;
                if i >= rest.len() {
                    eprintln!("--models requires a comma-separated list, e.g. xai,perplexity");
                    return 2;
                }
                if let Err(e) = add_model_list(&mut models_list, &rest[i]) {
                    eprintln!("{e}");
                    return 2;
                }
            }
            other => {
                eprintln!("unknown research option '{other}'; supported: --models, --refresh, --no-web, --json");
                return 2;
            }
        }
        i += 1;
    }
    let cfg = Config::from_env();
    let http = HttpClient::new(cfg.http_timeout_secs);
    let now = now_unix();
    let b = match playbook::load_or_generate(&cfg, &http, false, now) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("error: {e}");
            return 1;
        }
    };
    let requested = if models_list.is_empty() {
        None
    } else {
        Some(models_list.clone())
    };
    if !as_json {
        eprintln!("Asking AI models to research the 7 plays — this can take 15–120 seconds…");
    }
    let research =
        match research::ensure_research(&cfg, &b.playbook, requested.as_deref(), web, refresh, now)
        {
            Ok(r) => r,
            Err(e) => {
                eprintln!("error: {e}");
                return 1;
            }
        };
    let html_path = match playbook::save_html(&cfg, &b.playbook, &b.review, Some(&research)) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("error saving HTML: {e}");
            return 1;
        }
    };
    if as_json {
        println!("{}", pretty_json(&research));
    } else {
        print_research_text(&cfg, &research, &html_path);
    }
    0
}

fn finish_model_output(cfg: &Config, prefix: &str, value: Value, as_json: bool, now: f64) -> i32 {
    let (json_path, md_path) = match research::save_output(cfg, prefix, &value, now) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("error saving output: {e}");
            return 1;
        }
    };
    if as_json {
        let mut v = value;
        v["saved_json"] = json!(json_path.display().to_string());
        v["saved_md"] = json!(md_path.display().to_string());
        println!("{}", pretty_json(&v));
    } else {
        print_answers_text(&value);
        println!();
        println!("Saved JSON: {}", json_path.display());
        println!("Saved MD:   {}", md_path.display());
    }
    0
}

fn print_answers_text(v: &Value) {
    let is_strategy = v["kind"].as_str().unwrap_or("").ends_with("strategy");
    println!();
    println!(
        "{} · asked {}",
        if is_strategy {
            "AI NEW STRATEGY PROPOSALS"
        } else {
            "AI ANSWERS"
        },
        v["asked_at_et"].as_str().unwrap_or("")
    );
    if let Some(p) = v["prompt"].as_str() {
        println!("Question: {p}");
    }
    if let Some(idea) = v["idea"].as_str() {
        println!("Idea / focus: {idea}");
    }
    if v["context_included"].as_bool().unwrap_or(false) {
        println!(
            "Context: current 7 Plays slate for {}",
            v["context_session_date"].as_str().unwrap_or("")
        );
    }
    for a in v["answers"].as_array().into_iter().flatten() {
        println!();
        if a["ok"].as_bool().unwrap_or(false) {
            println!(
                "── {} · {} · {} ms ──",
                a["name"].as_str().unwrap_or(""),
                a["model"].as_str().unwrap_or(""),
                a["latency_ms"].as_u64().unwrap_or(0)
            );
            println!("{}", a["content"].as_str().unwrap_or(""));
            let cites = a["citations"].as_array().cloned().unwrap_or_default();
            if !cites.is_empty() {
                println!("Sources:");
                for c in cites.iter().take(8) {
                    println!("  - {}", c.as_str().unwrap_or(""));
                }
            }
        } else {
            println!("── {} · FAILED ──", a["name"].as_str().unwrap_or(""));
            println!("{}", a["error"].as_str().unwrap_or(""));
        }
    }
    println!();
    println!("{}", v["note"].as_str().unwrap_or(""));
}

fn cmd_ask(rest: &[String]) -> i32 {
    let mut models_list: Vec<String> = Vec::new();
    let mut web = true;
    let mut include_context = true;
    let mut as_json = false;
    let mut words: Vec<String> = Vec::new();
    let mut i = 0;
    while i < rest.len() {
        match rest[i].as_str() {
            "--models" => {
                i += 1;
                if i >= rest.len() {
                    eprintln!("--models requires a comma-separated list, e.g. xai,perplexity");
                    return 2;
                }
                if let Err(e) = add_model_list(&mut models_list, &rest[i]) {
                    eprintln!("{e}");
                    return 2;
                }
            }
            "--no-web" => web = false,
            "--no-context" => include_context = false,
            "--json" => as_json = true,
            other if other.starts_with("--") => {
                eprintln!("unknown ask option '{other}'; supported: --models, --no-web, --no-context, --json");
                return 2;
            }
            other => words.push(other.to_string()),
        }
        i += 1;
    }
    let question = words.join(" ").trim().to_string();
    if question.is_empty() {
        eprintln!("usage: investor-mcp ask <question...> [--models muse,xai,perplexity,opencode] [--no-web] [--no-context] [--json]");
        return 2;
    }
    let cfg = Config::from_env();
    let now = now_unix();
    let pb = if include_context {
        playbook::load_existing(&cfg, now)
    } else {
        None
    };
    let requested = if models_list.is_empty() {
        None
    } else {
        Some(models_list.clone())
    };
    if !as_json {
        eprintln!("Asking AI models — responses can take 10–120 seconds…");
    }
    match research::ask_models(
        &cfg,
        &question,
        requested.as_deref(),
        web,
        include_context,
        pb.as_ref(),
        now,
    ) {
        Ok(v) => finish_model_output(&cfg, "ask", v, as_json, now),
        Err(e) => {
            eprintln!("error: {e}");
            1
        }
    }
}

fn cmd_strategy(rest: &[String]) -> i32 {
    let mut models_list: Vec<String> = Vec::new();
    let mut web = true;
    let mut as_json = false;
    let mut words: Vec<String> = Vec::new();
    let mut i = 0;
    while i < rest.len() {
        match rest[i].as_str() {
            "--models" => {
                i += 1;
                if i >= rest.len() {
                    eprintln!("--models requires a comma-separated list, e.g. xai,perplexity");
                    return 2;
                }
                if let Err(e) = add_model_list(&mut models_list, &rest[i]) {
                    eprintln!("{e}");
                    return 2;
                }
            }
            "--no-web" => web = false,
            "--json" => as_json = true,
            other if other.starts_with("--") => {
                eprintln!(
                    "unknown strategy option '{other}'; supported: --models, --no-web, --json"
                );
                return 2;
            }
            other => words.push(other.to_string()),
        }
        i += 1;
    }
    let idea = words.join(" ").trim().to_string();
    let cfg = Config::from_env();
    let now = now_unix();
    let pb = playbook::load_existing(&cfg, now);
    let requested = if models_list.is_empty() {
        None
    } else {
        Some(models_list.clone())
    };
    if !as_json {
        eprintln!("Asking AI models for a new strategy — responses can take 15–120 seconds…");
    }
    let idea_opt = if idea.is_empty() {
        None
    } else {
        Some(idea.as_str())
    };
    match research::strategy_models(&cfg, idea_opt, requested.as_deref(), web, pb.as_ref(), now) {
        Ok(v) => finish_model_output(&cfg, "strategy", v, as_json, now),
        Err(e) => {
            eprintln!("error: {e}");
            1
        }
    }
}

fn cmd_tools(rest: &[String]) -> i32 {
    let mut as_json = false;
    for a in rest {
        match a.as_str() {
            "--json" => as_json = true,
            other => {
                eprintln!("unknown tools option '{other}'; supported: --json");
                return 2;
            }
        }
    }
    let defs = tool_definitions();
    if as_json {
        let arr: Vec<Value> = defs.iter().map(|t| t.to_mcp_json()).collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&arr).unwrap_or_else(|_| "[]".into())
        );
    } else {
        println!(
            "{} tools (investor-mcp {})",
            defs.len(),
            env!("CARGO_PKG_VERSION")
        );
        for t in &defs {
            println!("  {:<28} {}", t.name, t.title);
        }
    }
    0
}

fn cmd_call(rest: &[String]) -> i32 {
    let Some(tool) = rest.first() else {
        eprintln!("usage: investor-mcp call <tool> [json|--args-file FILE] [--json]");
        return 2;
    };
    let mut args_text: Option<String> = None;
    let mut args_file: Option<String> = None;
    let mut i = 1;
    while i < rest.len() {
        match rest[i].as_str() {
            "--json" => {}
            "--args-file" => {
                i += 1;
                if i >= rest.len() {
                    eprintln!("--args-file requires a path");
                    return 2;
                }
                args_file = Some(rest[i].clone());
            }
            other => {
                if args_text.is_none() {
                    args_text = Some(other.to_string());
                } else {
                    eprintln!("unexpected extra argument '{other}'");
                    return 2;
                }
            }
        }
        i += 1;
    }
    let raw = if let Some(path) = args_file {
        match fs::read_to_string(&path) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("could not read arguments file {path}: {e}");
                return 2;
            }
        }
    } else {
        args_text.unwrap_or_else(|| "{}".to_string())
    };
    let args: Value = match serde_json::from_str(&raw) {
        Ok(v @ Value::Object(_)) => v,
        Ok(_) => {
            eprintln!("tool arguments must be a JSON object, e.g. '{{\"symbol\":\"AAPL\"}}'");
            return 2;
        }
        Err(e) => {
            eprintln!("invalid JSON arguments: {e}");
            return 2;
        }
    };
    let ctx = Ctx::new(Config::from_env());
    match ctx.call(tool, &args) {
        Ok(value) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string())
            );
            0
        }
        Err(e) => {
            eprintln!("error: {e}");
            1
        }
    }
}

fn cmd_resources() -> i32 {
    let list = guide::resource_list();
    for r in list.as_array().into_iter().flatten() {
        println!(
            "{}  — {}",
            r["uri"].as_str().unwrap_or(""),
            r["description"].as_str().unwrap_or("")
        );
    }
    0
}

fn cmd_resource(rest: &[String]) -> i32 {
    let Some(uri) = rest.first() else {
        eprintln!("usage: investor-mcp resource <uri>   (try investor://guide, investor://methodology, investor://robinhood)");
        return 2;
    };
    match guide::resource_text(uri) {
        Some(text) => {
            println!("{text}");
            0
        }
        None => {
            eprintln!("unknown resource '{uri}'; try investor://guide, investor://methodology or investor://robinhood");
            2
        }
    }
}

fn probe_json(
    http: &HttpClient,
    label: &str,
    url: &str,
    describe: impl Fn(&Value) -> String,
) -> bool {
    let t = Instant::now();
    match http.get_json(url, Duration::ZERO) {
        Ok(v) => {
            println!(
                "[ok]   {label}: {} ({} ms)",
                describe(&v),
                t.elapsed().as_millis()
            );
            true
        }
        Err(e) => {
            println!("[FAIL] {label}: {e}");
            false
        }
    }
}

fn cmd_doctor() -> i32 {
    let cfg = Config::from_env();
    let http = HttpClient::new(cfg.http_timeout_secs);
    println!("investor-mcp {} doctor", env!("CARGO_PKG_VERSION"));
    println!(
        "home: {} (exists: {})",
        cfg.home.display(),
        cfg.home.exists()
    );
    match PaperState::load(&cfg.home) {
        Ok(s) => println!(
            "paper state: ok — cash ${:.2}, {} position(s), {} trade(s)",
            s.cash,
            s.positions.len(),
            s.trades.len()
        ),
        Err(e) => println!("paper state: {e}"),
    }

    let mut essential_ok = true;
    let t = Instant::now();
    match robinhood::quote(&http, &cfg.robinhood_base, "AAPL") {
        Ok(q) => println!(
            "[ok]   Robinhood public quotes: AAPL ${:.2} ({} ms)",
            q.price,
            t.elapsed().as_millis()
        ),
        Err(e) => {
            essential_ok = false;
            println!("[FAIL] Robinhood public quotes: {e}");
        }
    }

    match robinhood::trading_status(&http, &cfg.robinhood_mcp_url) {
        Ok(v) => {
            let auth = v["auth_required"].as_bool().unwrap_or(false);
            let oauth_ok = v["oauth"]["protected_resource"].is_object()
                && v["oauth"]["authorization_server"].is_object();
            println!(
                "[ok]   Official Robinhood Trading MCP: reachable, auth_required={auth}, oauth_metadata={}",
                if oauth_ok { "ok" } else { "partial" }
            );
            if let Some(issuer) = v["oauth"]["authorization_server"]["issuer"].as_str() {
                println!("       issuer: {issuer}");
            }
            if let Some(warnings) = v.get("warnings").and_then(|w| w.as_array()) {
                for w in warnings {
                    if let Some(s) = w.as_str() {
                        println!("       warning: {s}");
                    }
                }
            }
        }
        Err(e) => println!("[warn] Official Robinhood Trading MCP probe failed: {e}"),
    }

    probe_json(
        &http,
        "Polymarket Gamma",
        &format!(
            "{}/markets?limit=1&active=true&closed=false",
            cfg.gamma_base
        ),
        |v| {
            format!(
                "{} market(s) returned",
                v.as_array().map(|a| a.len()).unwrap_or(0)
            )
        },
    );
    probe_json(
        &http,
        "Kalshi public API",
        &format!(
            "{}/trade-api/v2/events?status=open&with_nested_markets=true&limit=1",
            cfg.kalshi_base
        ),
        |v| {
            format!(
                "{} event(s) returned",
                v.get("events")
                    .and_then(|e| e.as_array())
                    .map(|a| a.len())
                    .unwrap_or(0)
            )
        },
    );
    probe_json(
        &http,
        "StockTwits trending",
        &format!("{}/api/2/trending/symbols.json", cfg.stocktwits_base),
        |v| {
            format!(
                "{} symbol(s) returned",
                v.get("symbols")
                    .and_then(|e| e.as_array())
                    .map(|a| a.len())
                    .unwrap_or(0)
            )
        },
    );
    let news_url = format!(
        "{}/rss/search?q=stock+market+when:1d&hl=en-US&gl=US&ceid=US:en",
        cfg.google_news_base
    );
    let t = Instant::now();
    match http.get_text(&news_url, "application/rss+xml, application/xml, text/xml") {
        Ok(body) => println!(
            "[ok]   Google News RSS: {} item(s) ({} ms)",
            body.matches("<item>").count(),
            t.elapsed().as_millis()
        ),
        Err(e) => println!("[FAIL] Google News RSS: {e}"),
    }

    println!(
        "note: doctor probes public endpoints read-only; no login, no orders, no credentials."
    );
    if essential_ok {
        0
    } else {
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn help_and_version_work() {
        assert_eq!(run_with_args(&["version".into()]), 0);
        assert_eq!(run_with_args(&["help".into()]), 0);
        assert_eq!(run_with_args(&["definitely-not-a-command".into()]), 2);
    }
}
