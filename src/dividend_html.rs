//! Dividend Bank tracker page: server-rendered shell; `dividend.js` fills it
//! from `/api/dividends`. All dynamic text uses textContent.

use crate::playbook_html::{dashboard_links, nav_html, CSS};

const PAGE_CSS: &str = include_str!("dividend.css");
const PAGE_JS: &str = include_str!("dividend.js");

pub fn render(dashboard: bool) -> String {
    let nav = if dashboard {
        nav_html("dividends", &dashboard_links())
    } else {
        String::new()
    };
    let body = if dashboard {
        r#"
<div class="db-error" id="db-error" hidden></div>
<section class="db-wrap">
  <div class="db-card">
    <h2>At a glance</h2>
    <p class="db-sub">Your dividend bank tracks <b>dollars invested</b> per account, not share-price swings. It estimates income from trailing distributions, shows the payout-month calendar, projects DRIP snowballing with optional contributions, and lists payout/selling/tax restrictions. <b>Dividend Bank never places orders.</b></p>
    <div class="db-summary" id="db-summary"></div>
  </div>

  <div class="db-card">
    <h2>Bank settings</h2>
    <p class="db-sub">Choose whether distributions are reinvested (DRIP) and an optional monthly contribution for the snowball projection.</p>
    <form class="db-form" id="db-settings-form">
      <label>Monthly contribution ($)<input id="db-monthly" type="number" min="0" step="25" placeholder="0"></label>
      <label class="db-check"><input id="db-drip" type="checkbox" checked> Reinvest distributions (DRIP)</label>
      <button class="primary" type="submit">Save settings</button>
      <span class="db-msg" id="db-settings-msg" role="status"></span>
      <button type="button" id="db-refresh">↻ Refresh dividends</button>
    </form>
  </div>

  <div class="db-card">
    <h2>Starter snowball simulator</h2>
    <p class="db-sub">Test a starting amount split <b>equally</b> across the accounts you check below (shown as “Sim” on each card). Fractional shares and constant price/trailing yield are assumed; this does <b>not</b> save or change your holdings.</p>
    <form class="db-form" id="db-sim-form">
      <label>One-time amount ($)<input id="db-sim-amount" type="number" min="1" step="100" value="3000"></label>
      <label>Monthly contribution ($)<input id="db-sim-monthly" type="number" min="0" step="25" value="0"></label>
      <label class="db-check"><input id="db-sim-drip" type="checkbox" checked> DRIP</label>
      <button class="primary" type="submit" id="db-sim-btn">Simulate selected</button>
      <span class="db-msg" id="db-sim-msg" role="status"></span>
    </form>
    <div id="db-sim-results"></div>
  </div>

  <div class="db-card">
    <h2>Your dividend bank</h2>
    <p class="db-sub">Positions in the top 20 that you hold in your connected Robinhood account are <b>prefilled automatically</b> from read-only Robinhood MCP positions (exact shares and market value) — click <b>↻ Refresh dividends</b> to re-sync after trades. For accounts not held in Robinhood, enter <b>shares owned</b> (preferred, exact starting point) or <b>dollars invested</b> using the unit selector on each card, then click Save. Estimates use trailing 12-month distributions and the latest reference price; they are not forecasts.</p>
    <div id="db-bank"></div>
    <h3>Monthly payout calendar (expected, smoothed by payout schedule)</h3>
    <div id="db-calendar"></div>
    <h3>Snowball projection (DRIP)</h3>
    <div id="db-projection"></div>
  </div>

  <div class="db-card">
    <h2>Top 20 dividend accounts available to investors</h2>
    <p class="db-sub">Curated mix of broad dividend ETFs, monthly options-income ETFs (including JEPQ), REITs/BDCs and defensive dividend stocks commonly available in US brokerage and IRA accounts. Curated for diversification and clarity — not ranked by yield, not a recommendation. <b>Trailing yield</b> = last 12 months' distributions ÷ latest reference price. <b>Annual income / $1,000</b> is per year (divide by 12 for the monthly average). Each card shows an <b>ROC &amp; lifecycle health</b> indicator: ROC risk is the fund-type tendency; lifecycle health estimates whether trailing distributions are covered by 1-year total return and 1–5-year price trend (green Healthy / amber Watch / red Caution). It is an estimate, not official tax ROC — check the fund's 19a/1099-DIV. Distributions vary and can be cut.</p>
    <div id="db-accounts"></div>
  </div>

  <div class="db-card">
    <h2>Payout, selling &amp; tax rules</h2>
    <p class="db-sub">The restrictions that matter when you hold for dividends: ex-date ownership, price adjustment, payable lag, settlement, qualified holding periods, wash sales, return of capital, DRIP and IRA rules.</p>
    <div id="db-restrictions"></div>
  </div>

  <div class="db-card">
    <h2>How this estimates income</h2>
    <p class="db-note">Income per account = dollars invested × trailing yield (12-month distributions ÷ latest price). The monthly calendar spreads each account's trailing annual distribution evenly across its normalized forward payout months (monthly payers: all 12 months; quarterly payers: their quarter-end months), so year-end double ex-dates or holiday shifts do not create a fake double month. The snowball projection reinvests dividends monthly at the same trailing yield (fractional DRIP assumed) and splits any monthly contribution pro-rata across current holdings; it assumes flat prices and constant distributions. If DRIP is off, dividends collect as cash and do not compound. All data comes from public Yahoo Finance chart dividends; some accounts may be unavailable or delayed. This is research/education, not investment, tax or legal advice. Keep emergency cash in an insured credit-union account.</p>
  </div>
</section>
"#
    } else {
        r#"<div class="db-wrap"><div class="db-card"><h2>Dividend Bank</h2><p class="db-sub">This is a saved shell. Run <code>investor-mcp dashboard --open</code> and choose Dividend Bank.</p></div></div>"#
    };
    format!(
        r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><meta name="color-scheme" content="dark">
<title>Dividend Bank — investor-mcp</title><style>{CSS}{PAGE_CSS}</style></head><body>{busy}<div class="wrap">{nav}
<header class="hero"><h1>Dividend <span>Bank</span></h1>
<p class="lede">Top 20 dividend accounts, payout calendars, restrictions and a DRIP snowball tracker — focused on the distributions, not share-price chatter. You enter dollars invested; the tracker estimates income and compounds it. Nothing here places orders.</p></header>
{body}
</div>{busy_js}<script>{PAGE_JS}</script></body></html>"#,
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
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dividend_js_parses_when_node_is_available() {
        if std::process::Command::new("node")
            .arg("--version")
            .output()
            .map(|o| !o.status.success())
            .unwrap_or(true)
        {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dividend.js");
        std::fs::write(&path, PAGE_JS).unwrap();
        let out = std::process::Command::new("node")
            .arg("--check")
            .arg(&path)
            .output()
            .expect("run node --check");
        assert!(
            out.status.success(),
            "dividend.js syntax error:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn dashboard_page_embeds_controls_and_nav() {
        let h = render(true);
        assert!(h.contains("id=\"db-accounts\""));
        assert!(h.contains("id=\"db-sim-form\""));
        assert!(h.contains("Dividend Bank"));
        assert!(h.contains("href=\"/dividends\""));
        assert!(h.contains("Top 20 dividend accounts"));
        let shell = render(false);
        assert!(!shell.contains("id=\"db-accounts\""));
    }
}
