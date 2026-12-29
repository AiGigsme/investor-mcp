//! Trade Intelligence page: the interactive knowledge map plus, when served by
//! the dashboard, the trade checker and idea finder.

use crate::config::Config;
use crate::knowledge::{self, KnowledgeMap};
use crate::performance::strategy_dir;
use crate::playbook_html::{dashboard_links, nav_html, CSS};
use crate::util::write_private_atomic;
use std::path::PathBuf;

const PAGE_CSS: &str = include_str!("intelligence.css");
const PAGE_JS: &str = include_str!("intelligence.js");

const FORMS: &str = r#"
<div class="ti-grid">
  <form class="ti-card" id="ti-check">
    <h2>Check a trade</h2>
    <p class="ti-sub">Enter <b>just a ticker</b> (e.g. <b>R</b>) to see which strategies line up on it right now — the trade mind (rules, own history and AI) takes a crack at it. Or include your buy price, sell price and stop / use the boxes to check a specific plan; any prices you enter are used instead of the live-data candidate.</p>
    <label for="ti-text">Ticker or trade</label>
    <textarea id="ti-text" maxlength="500" placeholder="R — or: Buy 50 AAPL at 190, sell at 192.50, stop 188.75, hold 24 hours"></textarea>
    <details id="ti-manual"><summary>Enter the numbers in boxes instead (ticker alone works)</summary>
      <div class="ti-fields">
        <label>Ticker<input id="ti-symbol" autocapitalize="characters" autocomplete="off" spellcheck="false"></label>
        <label>Shares<input id="ti-shares" inputmode="decimal" autocomplete="off"></label>
        <label>Buy at<input id="ti-entry" inputmode="decimal" autocomplete="off"></label>
        <label>Sell at<input id="ti-target" inputmode="decimal" autocomplete="off"></label>
        <label>Stop loss<input id="ti-stop" inputmode="decimal" autocomplete="off"></label>
        <label>Hold for<select id="ti-hold"><option value="1">Same day</option><option value="2" selected>About 24 hours</option><option value="3">3 sessions</option><option value="5">5 sessions</option></select></label>
      </div>
    </details>
    <div class="ti-actions"><button class="primary ti-go" id="ti-check-btn" type="submit">Check this stock / trade</button><button type="button" id="ti-history-btn" title="Review saved checks again without calling AI">History</button><span class="ti-msg" id="ti-check-msg" role="status"></span></div>
  </form>
  <form class="ti-card" id="ti-ideas">
    <h2>Find me a trade</h2>
    <p class="ti-sub">Scans about 190 stocks across every sector for setups that fit your move, your account size, and made money on that stock before.</p>
    <div class="ti-fields">
      <label>Smallest move ($)<input id="ti-min" inputmode="decimal" value="1"></label>
      <label>Largest move ($)<input id="ti-max" inputmode="decimal" value="3"></label>
      <label>Hold up to<select id="ti-maxhold"><option value="1">Same day</option><option value="2">About 24 hours</option><option value="3" selected>3 sessions</option><option value="5">5 sessions</option></select></label>
      <label>Highest share price ($)<input id="ti-maxprice" inputmode="decimal" autocomplete="off" placeholder="Fits account"></label>
    </div>
    <div class="ti-actions"><button class="ti-go" id="ti-ideas-btn" type="submit">Find ideas</button><span class="ti-msg" id="ti-ideas-msg" role="status"></span></div>
    <h3>Used for both</h3>
    <div class="ti-fields">
      <label>Account size ($)<input id="ti-account" inputmode="decimal" autocomplete="off" placeholder="10000"></label>
      <label>Risk per trade (%)<input id="ti-risk" inputmode="decimal" value="1"></label>
    </div>
    <label><input type="checkbox" id="ti-ai" checked>Use AI: Perplexity for news, Muse and Grok as blind reviewers (uses your API credit)</label>
  </form>
</div>
<section id="ti-results" aria-live="polite"></section>
"#;

pub fn render(map: &KnowledgeMap, dashboard: bool) -> String {
    // "<" is escaped so user-supplied knowledge files cannot close the script.
    let data = serde_json::to_string(map)
        .unwrap_or_else(|_| "{}".into())
        .replace('<', "\\u003c");
    let nav = if dashboard {
        nav_html("orchestrator", &dashboard_links())
    } else {
        String::new()
    };
    let lede = if dashboard {
        "Give it a ticker (or a full trade) and it answers which strategies line up, yes, no or change this, with reasons. The rules come from the map below, the odds from the stock's own history, and the news from Perplexity and the AI trade mind."
    } else {
        "This is a saved copy of the map. To check a trade or find ideas, run <code>investor-mcp dashboard --open</code> and choose Trade Intelligence."
    };
    let warnings = if map.warnings.is_empty() {
        String::new()
    } else {
        let list: String = map
            .warnings
            .iter()
            .map(|w| {
                let w = w.replace('&', "&amp;").replace('<', "&lt;");
                format!("<div>{w}</div>")
            })
            .collect();
        format!("<div class=\"banner amber\"><b>Some of your knowledge files were skipped.</b>{list}</div>")
    };
    format!(
        r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><meta name="color-scheme" content="dark">
<title>Trade Intelligence</title><style>{CSS}{PAGE_CSS}</style></head><body><div class="wrap">{nav}
<header class="hero"><h1>Trade <span>Intelligence</span></h1><p class="lede">{lede}</p></header>{auto_banner}{warnings}
{forms}
<section class="ti-map" id="ti-map"><h2 id="ti-map-title">The trading knowledge map</h2>
<p class="ti-sub">{nodes} pieces of trading knowledge and {strategies} strategies. Select any of them for the reasoning and its source.</p>
<div class="ti-legend"><span class="p"><i></i>Passed</span><span class="f"><i></i>Failed</span><span><i></i>Not checked yet</span><span class="g"><i></i>Guidance, not scored</span></div>
<div id="ti-canvas"></div></section>
<div class="ti-sheet" id="ti-sheet" role="dialog" aria-label="Details" hidden></div>
<footer class="foot"><div>Research, not advice. Past bars do not predict the next one, and a stop can fill below its price. Equity orders are possible only through the approval-gated AI Stock Manager panel (manager ON + your approval; Robinhood human approval must also be ON while Require my approval is ON).</div></footer>
</div>{busy}{busy_js}<script type="application/json" id="ti-data">{data}</script><script>{PAGE_JS}</script></body></html>"#,
        forms = if dashboard { FORMS } else { "" },
        busy = if dashboard {
            crate::playbook_html::busy_overlay_html()
        } else {
            ""
        },
        busy_js = if dashboard {
            format!("<script>{}</script>", crate::playbook_html::BUSY_JS)
        } else {
            String::new()
        },
        auto_banner = if dashboard {
            "<div class=\"banner green\"><b>Wired into every slate:</b> 7 Plays, Daily Mover, Ride &amp; Sell, Smalls and Mind Move are automatically checked with these rules, their own price history and — when keys are set — Perplexity news plus blind Muse/Grok second opinions before a play is shown (Mind Move keeps ADJUST/NO_GO picks visible for reading, but the AI Stock Manager only acts on GO). Use this page for manual checks and custom idea scans.</div>"
        } else {
            ""
        },
        nodes = map.nodes.len(),
        strategies = map.strategies.len(),
    )
}

/// Save the map as a standalone page next to the other strategy pages.
pub fn save_static(cfg: &Config) -> Result<PathBuf, String> {
    let path = strategy_dir(cfg, crate::orchestrator::STRATEGY_ID).join("latest.html");
    write_private_atomic(&path, render(&knowledge::load(cfg), false).as_bytes())?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intelligence_js_parses_when_node_is_available() {
        if std::process::Command::new("node")
            .arg("--version")
            .output()
            .map(|o| !o.status.success())
            .unwrap_or(true)
        {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("intelligence.js");
        std::fs::write(&path, PAGE_JS).unwrap();
        let out = std::process::Command::new("node")
            .arg("--check")
            .arg(&path)
            .output()
            .expect("run node --check");
        assert!(
            out.status.success(),
            "intelligence.js syntax error:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn page_embeds_the_map_safely() {
        let mut m = knowledge::builtin();
        m.nodes[0].claim = "</script><script>alert(1)</script>".into();
        m.warnings.push("<img src=x>".into());
        for dashboard in [true, false] {
            let h = render(&m, dashboard);
            assert!(!h.contains("<script>alert(1)"));
            assert!(!h.contains("<img src=x>"));
            assert_eq!(h.contains("id=\"ti-check\""), dashboard);
        }
    }
}
