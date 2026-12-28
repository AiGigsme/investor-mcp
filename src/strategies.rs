//! Strategy registry, storage, HTML page rendering and shadow-performance
//! orchestration for the three strategies:
//! - `seven_plays` (7 Plays, daily multi-day swing slate)
//! - `daily_mover` (same-session $1–4+ movers)
//! - `ride_sell` (pre-earnings run-up, sell before the release)

use crate::config::Config;
use crate::daily_mover;
use crate::http::HttpClient;
use crate::performance::{self, StrategyMeta};
use crate::playbook;
use crate::playbook_html::{self, dashboard_links, PageOptions};
use crate::ride_sell;
use crate::util::{next_session_date, write_private_atomic};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

pub const SEVEN_PLAYS: &str = "seven_plays";
pub const DAILY_MOVER: &str = "daily_mover";
pub const RIDE_SELL: &str = "ride_sell";

pub const METAS: &[StrategyMeta] = &[
    StrategyMeta {
        id: SEVEN_PLAYS,
        name: "7 Plays",
        description: "Seven conditional stock/ETF swing plans every trading day — 3 morning, 2 midday, 2 afternoon US/Eastern windows, max 7-day hold.",
        route: "/",
        static_page: "../playbooks/latest.html",
    },
    StrategyMeta {
        id: DAILY_MOVER,
        name: "Daily Mover",
        description: "High-dollar-range stocks ($1–4+ daily swings) traded as same-session dip/breakout plays; exit by 15:50 ET, no overnight hold.",
        route: "/daily-mover",
        static_page: "daily_mover/latest.html",
    },
    StrategyMeta {
        id: RIDE_SELL,
        name: "Ride & Sell",
        description: "Pre-earnings run-up: enter constructive gradual climbers 2–21 days before the report, ride strength, and sell before the earnings release.",
        route: "/ride-sell",
        static_page: "ride_sell/latest.html",
    },
];

pub fn normalize_strategy(raw: &str) -> Result<&'static str, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "seven_plays" | "seven-plays" | "7plays" | "7-plays" | "plays" | "playbook" => {
            Ok(SEVEN_PLAYS)
        }
        "daily_mover" | "daily-mover" | "dailymover" | "mover" | "movers" => Ok(DAILY_MOVER),
        "ride_sell" | "ride-sell" | "ridesell" | "ride" | "earnings" => Ok(RIDE_SELL),
        other => Err(format!(
            "unknown strategy '{other}'; use seven_plays, daily_mover or ride_sell"
        )),
    }
}

pub fn meta(id: &str) -> Option<&'static StrategyMeta> {
    METAS.iter().find(|m| m.id == id)
}

pub fn session_slate_paths(
    cfg: &Config,
    strategy_id: &str,
    session_date: &str,
) -> (PathBuf, PathBuf) {
    if strategy_id == SEVEN_PLAYS {
        playbook::playbook_paths(cfg, session_date)
    } else {
        let dir = performance::strategy_dir(cfg, strategy_id);
        (
            dir.join(format!("{session_date}.json")),
            dir.join(format!("{session_date}.html")),
        )
    }
}

fn f(v: &Value, key: &str) -> f64 {
    v[key].as_f64().unwrap_or(0.0)
}

fn n_at(v: &Value, path: &[&str]) -> f64 {
    let mut cur = v;
    for k in path {
        match cur.get(*k) {
            Some(x) => cur = x,
            None => return 0.0,
        }
    }
    cur.as_f64().unwrap_or(0.0)
}

fn s<'a>(v: &'a Value, path: &[&str]) -> &'a str {
    let mut cur = v;
    for k in path {
        match cur.get(*k) {
            Some(x) => cur = x,
            None => return "",
        }
    }
    cur.as_str().unwrap_or("")
}

pub struct StrategyBundle {
    pub strategy_id: String,
    pub name: String,
    pub session_date: String,
    pub slate: Value,
    pub review: Value,
    pub research: Option<Value>,
    pub generated: bool,
    pub json_path: PathBuf,
    pub html_path: PathBuf,
    pub performance: Value,
}

fn page_strings(meta: &StrategyMeta, slate: &Value) -> (&'static str, String, &'static str) {
    let weekday = s(slate, &["session_weekday"]);
    match meta.id {
        DAILY_MOVER => (
            "DAILY MOVER",
            format!("Daily <span>Mover</span> · {weekday} same-session plays"),
            "High-dollar-range stocks with repeated $1–4+ daily swings: buy the dip or breakout inside the assigned window, sell 50% at target 1, exit the rest by 15:50 ET — no overnight hold.",
        ),
        RIDE_SELL => (
            "RIDE & SELL",
            "Ride <span>&amp; Sell</span> · pre-earnings climbs".to_string(),
            "Constructive gradual climbers heading into earnings: enter a controlled pullback zone, ride the pre-earnings drift, sell 50% at target 1, and exit the remainder by 15:40 ET on exit_by — before the release, never through the binary event.",
        ),
        _ => (
            "7 PLAYS",
            format!("Your <span>7 plays</span> for {weekday}"),
            "3 morning, 2 midday and 2 afternoon windows — a fresh slate every trading day. Each play has a conditional entry, a defined stop, two profit targets, an example 1%-risk size and a hard exit within 7 days. Act only inside each play's window.",
        ),
    }
}

pub fn render_dashboard_strategy(
    meta: &StrategyMeta,
    slate: &Value,
    review: &Value,
    research: Option<&Value>,
    perf: Option<&Value>,
) -> String {
    let (badge, h1_html, lede) = page_strings(meta, slate);
    let links = dashboard_links();
    let opts = PageOptions {
        dashboard: true,
        badge,
        h1_html: &h1_html,
        lede,
        nav_active: meta.id,
        links: Some(&links),
        performance: perf,
    };
    playbook_html::render_strategy_page(slate, review, research, &opts)
}

fn render_static_strategy(
    meta: &StrategyMeta,
    slate: &Value,
    review: &Value,
    research: Option<&Value>,
    perf: Option<&Value>,
) -> String {
    let (badge, h1_html, lede) = page_strings(meta, slate);
    let opts = PageOptions {
        dashboard: false,
        badge,
        h1_html: &h1_html,
        lede,
        nav_active: meta.id,
        links: None,
        performance: perf,
    };
    playbook_html::render_strategy_page(slate, review, research, &opts)
}

fn strategy_perf(
    cfg: &Config,
    http: &HttpClient,
    meta: &StrategyMeta,
    now: f64,
) -> Result<Value, String> {
    let summary = performance::summarize(cfg, http, std::slice::from_ref(meta), now)?;
    Ok(summary["strategies"][0].clone())
}

/// Load the saved slate for this session (or generate it), record every play
/// in the shadow-performance ledger, review it against live quotes, compute its
/// performance entry, and persist JSON + static HTML.
pub fn load_or_generate(
    cfg: &Config,
    http: &HttpClient,
    raw_id: &str,
    refresh: bool,
    now: f64,
) -> Result<StrategyBundle, String> {
    let strategy_id = normalize_strategy(raw_id)?;
    let meta = meta(strategy_id).ok_or_else(|| format!("unknown strategy {strategy_id}"))?;
    if strategy_id == SEVEN_PLAYS {
        let b = playbook::load_or_generate(cfg, http, refresh, now)?;
        let perf = strategy_perf(cfg, http, meta, now)?;
        // Re-render the static page with the shadow-performance panel.
        let html = render_static_strategy(
            meta,
            &b.playbook,
            &b.review,
            b.research.as_ref(),
            Some(&perf),
        );
        let _ = write_private_atomic(&b.html_path, html.as_bytes());
        let _ = write_private_atomic(
            &playbook::playbook_dir(cfg).join("latest.html"),
            html.as_bytes(),
        );
        return Ok(StrategyBundle {
            strategy_id: strategy_id.to_string(),
            name: meta.name.to_string(),
            session_date: b.session_date,
            slate: b.playbook,
            review: b.review,
            research: b.research,
            generated: b.generated,
            json_path: b.json_path,
            html_path: b.html_path,
            performance: perf,
        });
    }
    let (session_date, _) = next_session_date(now);
    let (json_path, html_path) = session_slate_paths(cfg, strategy_id, &session_date);
    let mut generated = false;
    let mut slate: Option<Value> = None;
    if !refresh && json_path.exists() {
        if let Some(dir) = json_path.parent() {
            let _ = fs::create_dir_all(dir);
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
            }
        }
        if let Ok(text) = fs::read_to_string(&json_path) {
            if let Ok(v) = serde_json::from_str::<Value>(&text) {
                if s(&v, &["session_date"]) == session_date && v["plays"].is_array() {
                    slate = Some(v);
                }
            }
        }
    }
    let slate = match slate {
        Some(v) => v,
        None => {
            generated = true;
            let v = match strategy_id {
                DAILY_MOVER => daily_mover::generate_daily_mover(cfg, http, &session_date, now)?,
                RIDE_SELL => ride_sell::generate_ride_sell(cfg, http, &session_date, now)?,
                other => return Err(format!("unknown strategy {other}")),
            };
            let body = serde_json::to_string_pretty(&v)
                .map_err(|e| format!("could not serialize slate: {e}"))?;
            write_private_atomic(&json_path, body.as_bytes())?;
            v
        }
    };
    let _ = performance::record_slate(cfg, strategy_id, &slate);
    let review = playbook::review_playbook(&slate, http, &cfg.robinhood_base, now);
    let perf = strategy_perf(cfg, http, meta, now)?;
    let html = render_static_strategy(meta, &slate, &review, None, Some(&perf));
    write_private_atomic(&html_path, html.as_bytes())?;
    let latest = performance::strategy_dir(cfg, strategy_id).join("latest.html");
    write_private_atomic(&latest, html.as_bytes())?;
    Ok(StrategyBundle {
        strategy_id: strategy_id.to_string(),
        name: meta.name.to_string(),
        session_date,
        slate,
        review,
        research: None,
        generated,
        json_path,
        html_path,
        performance: perf,
    })
}

fn record_saved_slates(cfg: &Config) {
    // Backfill 7 Plays slates saved under playbooks/YYYY-MM-DD.json.
    for file in performance::legacy_playbook_files(cfg) {
        if let Ok(text) = fs::read_to_string(&file) {
            if let Ok(v) = serde_json::from_str::<Value>(&text) {
                let _ = performance::record_slate(cfg, SEVEN_PLAYS, &v);
            }
        }
    }
    for id in [DAILY_MOVER, RIDE_SELL] {
        let dir = performance::strategy_dir(cfg, id);
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.filter_map(|e| e.ok()) {
            let p = entry.path();
            let name = p.file_name().and_then(|x| x.to_str()).unwrap_or("");
            if name.len() == 15 && name.ends_with(".json") {
                if let Ok(text) = fs::read_to_string(&p) {
                    if let Ok(v) = serde_json::from_str::<Value>(&text) {
                        let _ = performance::record_slate(cfg, id, &v);
                    }
                }
            }
        }
    }
}

pub fn static_summary_links() -> HashMap<String, String> {
    let mut m = HashMap::new();
    m.insert(SEVEN_PLAYS.into(), "../playbooks/latest.html".into());
    m.insert(DAILY_MOVER.into(), "daily_mover/latest.html".into());
    m.insert(RIDE_SELL.into(), "ride_sell/latest.html".into());
    m.insert("summary".into(), "summary.html".into());
    m
}

pub fn summary_path(cfg: &Config) -> PathBuf {
    performance::strategies_dir(cfg).join("summary.html")
}

/// Multi-strategy summary with shadow performance for every generated play,
/// including current-slate status, and persist the static summary HTML.
pub fn strategy_summary(cfg: &Config, http: &HttpClient, now: f64) -> Result<Value, String> {
    record_saved_slates(cfg);
    let mut summary = performance::summarize(cfg, http, METAS, now)?;
    let (session_date, _) = next_session_date(now);
    if let Some(arr) = summary["strategies"].as_array_mut() {
        for st in arr {
            let id = s(st, &["id"]).to_string();
            let (json_path, html_path) = session_slate_paths(cfg, &id, &session_date);
            let mut current = json!({
                "exists": false,
                "session_date": session_date,
                "json_path": json_path.display().to_string(),
                "html_path": html_path.display().to_string(),
            });
            if json_path.exists() {
                if let Ok(text) = fs::read_to_string(&json_path) {
                    if let Ok(v) = serde_json::from_str::<Value>(&text) {
                        if s(&v, &["session_date"]) == session_date {
                            current["exists"] = json!(true);
                            current["session_date"] = json!(s(&v, &["session_date"]));
                            current["generated_at"] = json!(s(&v, &["generated_at"]));
                            current["generated_at_et"] = json!(s(&v, &["generated_at_et"]));
                            current["plays"] =
                                json!(v["plays"].as_array().map(|a| a.len()).unwrap_or(0));
                        }
                    }
                }
            }
            if let Some(obj) = st.as_object_mut() {
                obj.insert("current_slate".into(), current);
            }
        }
    }
    let links = static_summary_links();
    let html = playbook_html::render_summary_page(&summary, false, &links);
    write_private_atomic(&summary_path(cfg), html.as_bytes())?;
    Ok(summary)
}

/// Human-readable performance summary text for the CLI.
pub fn print_summary_text(summary: &Value) {
    let o = &summary["overall"];
    println!();
    println!(
        "STRATEGY SUMMARY · shadow performance (every generated play, taken or not) · as of {} ET",
        s(summary, &["generated_at_et"])
    );
    println!(
        "Overall: {} tracked · {} entered · {} closed · win rate {} · avg R {} · total R {} · hypothetical {:+.2}% @ 1% risk/play (${:+.2} on $10k)",
        o["plays_tracked"].as_i64().unwrap_or(0),
        o["entered"].as_i64().unwrap_or(0),
        o["closed"].as_i64().unwrap_or(0),
        match o["win_rate_pct"].as_f64() { Some(x) => format!("{x:.1}%"), None => "—".into() },
        match o["avg_r"].as_f64() { Some(x) => format!("{x:+.2}R"), None => "—".into() },
        match o["total_r"].as_f64() { Some(x) => format!("{x:+.2}R"), None => "—".into() },
        o["hypothetical_account_pct_at_1pct_risk"].as_f64().unwrap_or(0.0),
        o["hypothetical_usd_on_10k"].as_f64().unwrap_or(0.0),
    );
    for st in summary["strategies"].as_array().into_iter().flatten() {
        let m = &st["metrics"];
        println!();
        println!(
            "── {} ─────────────────────────────────────────────",
            s(st, &["name"])
        );
        println!("   {}", s(st, &["description"]));
        let cs = &st["current_slate"];
        if cs["exists"].as_bool().unwrap_or(false) {
            println!(
                "   Current slate: {} plays for {} (generated {})",
                cs["plays"].as_i64().unwrap_or(0),
                s(cs, &["session_date"]),
                s(cs, &["generated_at_et"])
            );
        } else {
            println!(
                "   Current slate: not generated yet for {}",
                s(cs, &["session_date"])
            );
        }
        println!(
            "   Shadow: {} tracked · {} pending · {} no entry · {} entered ({} closed, {} open)",
            m["plays_tracked"].as_i64().unwrap_or(0),
            m["pending"].as_i64().unwrap_or(0),
            m["no_entry"].as_i64().unwrap_or(0),
            m["entered"].as_i64().unwrap_or(0),
            m["closed"].as_i64().unwrap_or(0),
            m["open"].as_i64().unwrap_or(0),
        );
        println!(
            "   Closed trades: win rate {} · avg R {} · total R {} · avg win {} · avg loss {} · hypo {:+.2}% (${:+.2} on $10k)",
            match m["win_rate_pct"].as_f64() { Some(x) => format!("{x:.1}%"), None => "—".into() },
            match m["avg_r"].as_f64() { Some(x) => format!("{x:+.2}R"), None => "—".into() },
            match m["total_r"].as_f64() { Some(x) => format!("{x:+.2}R"), None => "—".into() },
            match m["avg_win_r"].as_f64() { Some(x) => format!("{x:+.2}R"), None => "—".into() },
            match m["avg_loss_r"].as_f64() { Some(x) => format!("{x:+.2}R"), None => "—".into() },
            m["hypothetical_account_pct_at_1pct_risk"].as_f64().unwrap_or(0.0),
            m["hypothetical_usd_on_10k"].as_f64().unwrap_or(0.0),
        );
        let recent = st["recent_plays"].as_array().cloned().unwrap_or_default();
        if !recent.is_empty() {
            println!("   Recent tracked plays:");
            for r in recent.iter().take(6) {
                println!(
                    "     {} {} · {} · {} · {}",
                    s(r, &["session_date"]),
                    s(r, &["symbol"]),
                    s(r, &["style"]),
                    s(r, &["status"]),
                    match r["r_multiple"].as_f64() {
                        Some(x) => format!("{x:+.2}R"),
                        None => "—".into(),
                    }
                );
            }
        }
    }
    println!();
    println!("Shadow performance only — hypothetical, not your fills and not investment advice. Uses daily-bar simulation (stop-first when stop and target touch same day); no fees/slippage. NO_ENTRY/PENDING excluded from win rate; OPEN excluded from closed metrics.");
}

/// Human-readable text for a new strategy slate (Daily Mover / Ride & Sell).
pub fn print_strategy_text(meta: &StrategyMeta, b: &StrategyBundle) {
    let sl = &b.slate;
    println!();
    println!(
        "{} · {} {}  ·  [{}]",
        meta.name.to_uppercase(),
        s(sl, &["session_weekday"]),
        b.session_date,
        if b.generated {
            "NEW SLATE"
        } else {
            "SAVED SLATE"
        }
    );
    let regime = s(&sl["market_regime"], &["label"]);
    if !regime.is_empty() {
        println!("Market regime: {regime}");
    }
    println!(
        "Generated {} · {} plays · shadow tracked {} ({} entered, {} closed, win rate {}) · total R {}",
        s(sl, &["generated_at_et"]),
        sl["plays"].as_array().map(|a| a.len()).unwrap_or(0),
        b.performance["metrics"]["plays_tracked"].as_i64().unwrap_or(0),
        b.performance["metrics"]["entered"].as_i64().unwrap_or(0),
        b.performance["metrics"]["closed"].as_i64().unwrap_or(0),
        match b.performance["metrics"]["win_rate_pct"].as_f64() { Some(x) => format!("{x:.1}%"), None => "—".into() },
        match b.performance["metrics"]["total_r"].as_f64() { Some(x) => format!("{x:+.2}R"), None => "—".into() },
    );
    let live = b.review["plays"].as_array().cloned().unwrap_or_default();
    let live_map: HashMap<&str, &Value> = live.iter().map(|r| (s(r, &["id"]), r)).collect();
    let plays = sl["plays"].as_array().cloned().unwrap_or_default();
    if plays.is_empty() {
        println!(
            "\nNo qualifying plays were found for this session — see the criteria note below."
        );
    }
    for slot in [
        playbook::Slot::Morning,
        playbook::Slot::Midday,
        playbook::Slot::Afternoon,
    ] {
        let slot_plays: Vec<&Value> = plays
            .iter()
            .filter(|p| s(p, &["slot"]) == slot.key())
            .collect();
        if slot_plays.is_empty() {
            continue;
        }
        println!();
        println!(
            "── {} · {} ─────────────────────────────────────────",
            slot.label(),
            slot.window_et()
        );
        for p in slot_plays {
            let id = s(p, &["id"]);
            println!(
                "  #{} {}  · {} · {} · grade {} ({:.1} conviction)  · {}",
                p["rank"],
                s(p, &["symbol"]),
                s(p, &["style"]),
                s(p, &["direction"]),
                s(p, &["grade"]),
                f(p, "conviction"),
                s(p, &["timing"])
            );
            let etype = s(p, &["entry", "type"]);
            let low = f(&p["entry"], "low");
            let high = f(&p["entry"], "high");
            let trig = p["entry"]["trigger"].as_f64();
            if etype == "STOP_BREAKOUT" {
                println!(
                    "     Entry:   buy-stop trigger ${} (zone ${}–${})",
                    playbook::price_str(trig.unwrap_or(low)),
                    playbook::price_str(low),
                    playbook::price_str(high)
                );
            } else {
                println!(
                    "     Entry:   buy-limit ${}–${}",
                    playbook::price_str(low),
                    playbook::price_str(high)
                );
            }
            println!(
                "     Risk:    stop ${} ({:.2}%) · T1 ${} (+{:.1}%) · T2 ${} (+{:.1}%) · exit by {} 15:{} ET",
                playbook::price_str(f(p, "stop")),
                f(p, "stop_pct_from_entry"),
                playbook::price_str(f(p, "target_1")),
                f(p, "upside_to_t1_pct"),
                playbook::price_str(f(p, "target_2")),
                f(p, "upside_to_t2_pct"),
                s(p, &["exit_by"]),
                if meta.id == DAILY_MOVER { "50" } else { "40" },
            );
            if meta.id == DAILY_MOVER {
                println!(
                    "     Swing:   avg daily range ${:.2} · {} of 20 days moved $1+ · avg $vol ${:.0}M · same-day exit",
                    n_at(p, &["mover_metrics", "avg_daily_range_usd_20d"]),
                    p["mover_metrics"]["days_over_1usd_20d"].as_i64().unwrap_or(0),
                    n_at(p, &["mover_metrics", "avg_dollar_volume_20d"]) / 1_000_000.0,
                );
            }
            if meta.id == RIDE_SELL {
                println!(
                    "     Earnings: {} · {} ({}) · sell by {} 15:40 ET",
                    s(&p["earnings"], &["earnings_date"]),
                    s(&p["earnings"], &["timing"]),
                    s(&p["earnings"], &["timing_label"]),
                    s(&p["earnings"], &["sell_by_session"]),
                );
            }
            if let Some(l) = live_map.get(id) {
                if let Some(a) = l["action_now"].as_str() {
                    println!("     Do now:  {}", a);
                }
            }
            println!("     Why:     {}", s(p, &["thesis"]));
            println!("     Paper:   {}", s(p, &["paper_hint"]));
        }
    }
    println!();
    println!("Saved JSON: {}", b.json_path.display());
    println!("Saved HTML: {}", b.html_path.display());
    println!(
        "Latest HTML: {}",
        b.html_path.with_file_name("latest.html").display()
    );
    println!("Shadow performance covers every generated play whether or not you take it. Research plans only — not investment advice; no real orders are placed.");
}
