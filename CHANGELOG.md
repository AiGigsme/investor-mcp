# Changelog

## 0.15.1 — 2027-01-01

- **“🚶 Walk Me Through It” button on every Core Strategy card** (`/core`): opens a
  5-step interactive walkthrough modal:
  1. **What it is** — plain explanation, current regime, quick backtest numbers vs SPY.
  2. **How it works** — model rules, assumptions and rebalance/cost notes.
  3. **What it holds now** — current target allocation with weights and reference prices.
  4. **Put it in play** — enter an amount (default $10,000), see target dollars and
     approximate whole shares per ETF (rounded down, remainder cash) and click
     **Prefill ticket →** for each ETF to open the approval-gated Robinhood ticket
     prefilled with symbol/quantity/limit at the last close; Preview + explicit approval
     still required, and core models remain research-only/not auto-traded.
  5. **Keep it on track** — monthly use checklist, risks and limitations.
- Allocation JSON now includes `price` and `price_date` for each non-cash holding so
  the walkthrough can compute share estimates and prefill links.
- Cache snapshots now carry `schema_version: 2`; older snapshots without prices are ignored
  and rebuilt immediately instead of showing `n/a` prices for up to 5 minutes after upgrade.
- Tests updated (146 unit + 48 integration = 194 total pass).

## 0.15.0 — 2026-12-30

- **Fresh AI check inside each strategy card's “Risk notes, catalysts & sentiment” panel:**
  - When a play has no sentiment/catalyst scan, the panel now says **“Nothing here yet”**
    instead of stacking stale/unavailable lines.
  - When a pre-generated scan exists it is labelled as possibly outdated, and every
    dashboard card has a **🤖 Ask AI models to check / Check latest with AI models**
    button inside that panel.
  - Clicking calls new `POST /api/play-ai-check` with strategy/session/play id; the
    server loads the saved play plan (entry/stop/targets/timing/exit/verdict), asks
    all configured AI providers (`research::play_ai_check`) for fresh catalysts,
    earnings/date confirmations, news, analyst actions, sentiment and invalidating
    risks with dates/sources, and displays per-model answers, sources, errors and
    timestamp directly in the panel. If nothing material exists the prompt asks the
    model to say “Nothing material found.”
  - Works from 7 Plays, Daily Mover, Ride & Sell, Smalls and Mind Move cards;
    research-only (no orders), AI output labelled as potentially wrong/stale.
- **Tests:** 145 unit + 48 integration = 193 pass (new fake-model endpoint test
  `play_ai_check_endpoint_uses_saved_play_and_returns_model_answers` plus panel/button
  assertions and JS syntax check). README/guide updated.

## 0.14.2 — 2026-12-30

- **Fix Core Strategies loading / loading-overlay script:** corrected the broken
  escaped quote in `BUSY_JS` (`today\\'s` → `today\'s`) that caused an inline
  JavaScript syntax error on dashboard pages and prevented the loading overlay from
  working. The **Core Strategies** tab should no longer look frozen while data loads.
- **Core Strategies cache + fallback:** `/core`, `/api/core` and `investor-mcp core`
  now use a 5-minute per-user JSON cache (`strategies/core_strategies/latest.json`,
  owner-only), so reloads are instant; if a live refresh fails or returns no
  strategies, the last good snapshot is served with a `stale_cache` note instead of
  hanging/blanking the page. Cache responses carry `cached: true`.
- Tests: 145 unit + 47 integration = 192 pass; `node --check` clean for the Core
  inline script; live `/core` verified with no console JS errors.

## 0.14.1 — 2026-12-30

- **Core Strategies info icons:** every model card on `/core` now has an **ⓘ**
  button that opens a readable guide modal with four sections: **What it is**,
  **How it works**, **How to use it**, and **Risks & limitations** (plus benchmark,
  rebalance, current regime and “no orders placed”). Content is supplied per model
  from the API (`info` object) and works on static saved HTML too; close with
  ✕ Close, Escape, or backdrop click. Research/education text only.

## 0.14.0 — 2026-12-30

- **Core Strategies page** (`/core`, API `/api/core`, CLI `investor-mcp core [--json]
  [--open]`, nav tab **Core Strategies**): three systematic institutional-style ETF
  research models computed from 5-year public daily bars, each with current target
  allocation, factor/allocation detail, SPY benchmark metrics (CAGR, total return,
  volatility, Sharpe, max drawdown), rebalances/turnover, methodology and explicit
  data-gap reporting:
  - **Multi-Factor Rotation**: 11 broad/sector ETFs; momentum (6m 35%, 3m 25%),
    trend-above-100d (20%) and low-volatility (20%) ranks; top 3 inverse-vol weighted
    (cap 50%), monthly 21-day rebalance, cash fallback when nothing passes.
  - **Risk Parity + Dual Momentum**: SPY/IWM/TLT/GLD/XLU; absolute momentum + 100d
    trend filter, top 3 relative-momentum assets inverse-vol weighted (cap 50%), cash
    fallback.
  - **Income & Hedge Overlay**: SCHD/JEPI/JEPQ/QYLD/XLP/XLV/XLU ranked by low-vol,
    momentum, shallow drawdown and trend minus Dividend Bank ROC-risk penalty; top 2
    income sleeve plus TLT/GLD/cash hedge sleeve with risk-on/risk-off regime shifts.
  - Each model backtests with 21-day rebalance, 5 bps turnover cost, no look-ahead;
    clear disclaimer that these are transparent retail-accessible models in the style
    of institutional factor/risk-parity/income approaches, not JPMorgan products or
    forecasts, and no orders are placed.
- Added `dividends::roc_risk_for` helper for the income model; added JEPI/JEPQ/QYLD/
  SCHD to the fake history fixture for deterministic tests; added nav link, loading
  overlay message, CLI text/JSON/static-HTML output, and docs.
- Tests: 145 unit + 47 integration = 192 pass (new core math/ranking/HTML unit tests
  and `/core` page + `/api/core` + CLI integration coverage).

## 0.13.3 — 2026-12-30

- **Fix Trade this play landing confusion:** clicking a strategy card's
  **Trade this play →** link on `/robinhood?trade=1...` now pins a prominent
  **prefilled order ticket panel at the top of the Robinhood page** (under the
  connection bar, before accounts/positions/coverage), instead of leaving the user
  at the top of the long control room with the prefilled ticket buried lower. The
  top panel includes the connected prefilled fields, card risk banner (green/amber/
  red matching the button), source play, plan levels and the existing Preview →
  Place approval flow. The lower manual-order box becomes a “prefilled ticket is
  pinned at the top” jump link so there is only one ticket/form on the page.
- Prefill URL now carries the card risk tone and the prefill note repeats the
  card warning/caution; scrolling is instant to the pinned panel. Query is still
  cleared after a successful placement.
- **GUI-friendly Robinhood preview:** order preview responses are now rendered as a
  readable card instead of raw JSON — order summary tiles (symbol, side, type,
  quantity, limit, time in force, ref/account), quote line (last/bid/ask/prev close),
  exact `market_data_disclosure` text, distance from bid/ask with marketable/resting
  explanation, broker alerts humanized (e.g. **EQUITY_NOT_ENOUGH_BP — not enough
  buying power; estimated deposit $762.96**) with alert details collapsible,
  Robinhood approval requirement explained (account setting → approve/decline in the
  Robinhood app), and the raw broker preview moved into a collapsed **Raw Robinhood
  preview response** section. Broker alerts are repeated in the final Place
  confirmation dialog so a flagged order cannot be submitted without seeing it.
  Preview parser now supports `quote_data` as well as `quote` for breakout quote locks.
- Tests updated (187 total pass) including prefill panel/manual ticket helper,
  risk query, preview card/alert parsing and raw-response collapse assertions.

## 0.13.2 — 2026-12-30

- **Trade this play button color coding:** the prefill button now reflects the card's
  risk at a glance: **green** for grade A with a GO Trade Intelligence verdict,
  **yellow/amber** for caution (grade B, ADJUST/CAUTION verdict, or missing verdict),
  and **red** for warning (grade C, NO_GO, or AVOID). Each state adds a plain-language
  note and tooltip (“Caution…” / “Warning: not a recommended setup; you can still
  prefill and review manually…”) but the button still works for manual prefill and
  still requires Preview order → Place order — I approve (plus breakout quote lock).

## 0.13.1 — 2026-12-30

- **Robinhood MCP tool list clarity:** the “What the Robinhood MCP manages” card on
  `/robinhood` now has an **ⓘ What are these tools?** info button that opens an
  explanation card: these are MCP tool **names, not buttons**; read-only tools run
  only from the **Robinhood MCP tool catalog** below; equity order tools are
  approval-gated in the trading panel; other write tools are refused. Category badges
  now say **read-only · run in catalog below** / **write · listed only — refused**,
  chips have tooltips and `cursor: default`, and the catalog filter label matches.

## 0.13.0 — 2026-12-30

- **“Trade this play →” button on every dashboard strategy card**: the 7 Plays,
  Daily Mover, Ride & Sell, Smalls and Mind Move cards now link to
  `/robinhood?trade=1&...` with the play's symbol, side, limit price, suggested
  whole-share quantity, stop and targets prefilled into the manual equity ticket.
  Nothing is sent from the card: the ticket still requires **Preview order** and
  **Place order — I approve** (and Robinhood human approval when enabled).
- **Safe breakout prefill**: for `STOP_BREAKOUT` plays the ticket pre-fills the
  entry-zone cap, shows the trigger and zone warning, and keeps the Place button
  locked after preview if the live quote is below the trigger or above the zone
  (no chasing). Non-breakout prefills also display the plan's stop/T1/T2/exit-by
  and note that manual ticket orders are not auto-managed.
- The Robinhood page reads the prefill parameters only after the signed-in view
  renders, scrolls to the ticket once, and clears the query string after a
  successful placement so a reload cannot re-prefill the same order. Static saved
  HTML pages stay offline and do not show the trade button.
- Test: new unit `trade_button_prefills_robinhood_ticket_for_dashboard_only`
  (141 unit + 46 integration = 187 passing).

## 0.12.1 — 2026-12-30

- **UI clarity:** the **Require my approval** switch is now green when ON (safe default)
  and red only when OFF (autonomous warning), matching the AI Stock Manager switch.
  Previously the approval switch was styled red even while ON, which looked unsafe.
  No trading logic changed.

## 0.12.0 — 2026-12-29

Safety hardening for the real-order AI Stock Manager after a security/behavior
review against a fake Robinhood. No live orders were placed during the fixes.

- **CSRF / cross-site request blocks on the dashboard**: all requests now require a
  loopback `Host` (`127.0.0.1`, `localhost`, `[::1]`), reject cross-origin `Origin`
  and cross-site `Sec-Fetch-Site`, require `Content-Type: application/json` on every
  `POST`, send `X-Frame-Options: DENY`, `Content-Security-Policy: frame-ancestors
  'none'`, `nosniff` and `Referrer-Policy`, and never send CORS headers. Another
  website can no longer flip switches or place orders through the local server.
- **OFF cannot turn itself back ON / dashboard stays responsive**: trading state
  writes are mutex-serialized with a `control_epoch`; turning the manager OFF or
  changing approval increments the epoch and an in-flight manager pass aborts.
  State writes merge into the latest switches instead of overwriting them. The
  dashboard now handles each connection on its own thread, so long refreshes no
  longer block the OFF switch or other requests. Manager ticks are also serialized
  (`try_lock`) so overlapping ticks cannot submit duplicate orders.
- **No repeated buys / rank-change skips**: manager entries dedupe by
  `session|symbol` across all five strategies (rank/play-id changes no longer
  re-buy the same stock or make a new stock reuse a handled id), skip symbols
  already held or pending, and only act on grade A/B LONG GO plays.
- **Sells are now managed**: submitted manager entries create an exit plan and each
  manager pass first manages exits for held shares: stop-loss market exit, target 1
  sells half (limit) and moves the stop to breakeven, target 2 sells the remainder,
  and a 15:45 ET timed exit on `exit_by`. Exits follow the same approval switch
  (proposal when Require my approval is ON; auto-submit when OFF), only sell shares
  actually held, and are shown in the panel.
- **Breakouts wait for the trigger and windows are enforced**: manager entries only
  happen inside the play's morning/midday/afternoon ET window on a trading day;
  `STOP_BREAKOUT` plays wait for a live quote at/above the trigger inside the zone
  and then use a marketable limit at the zone high (never a resting limit below
  the trigger that could fill immediately). Buy-limits skip if price is below the
  stop.
- **Unknown order outcomes and idempotency**: preview returns a stable `ref_id`;
  the UI reuses it on place/retry. A timeout/error from `place_equity_order` is
  reported as **UNKNOWN** (may have been accepted), never "not placed", logged as
  `unknown_outcome`, and a fresh ref_id for the same ticket is refused for 24h;
  manager proposals store their ref_id and are atomically claimed (`submitting`)
  so double clicks/retries cannot send a second order.
- **Spending/risk limits**: the manager reads your real Robinhood account and
  refuses to size entries if the balance/positions cannot be read (no $10k
  fallback). Entries are capped at 1% risk per trade, 10% per position, 20% of
  account in new buys per ET day across all strategies, max 5 open manager
  positions, and actual buying power.
- **Smaller fixes**: cancel is allowed while the manager is OFF; turning the
  manager OFF best-effort cancels its tracked open orders; pending proposals
  expire at the end of their entry window / session and stale approvals are
  refused; `next_session_date` skips exchange holidays (e.g., New Year's Day) so
  strategy slates are not dated on market holidays; the `/robinhood` screen copy
  consistently explains approval-gated equity orders vs refused write tools and
  shows risk limits, managed positions, exit plans, open refs and daily budget.
- **Tests**: 140 unit + 46 integration = 186 pass, including new unit tests for
  grade-filter/dedupe, windows/holidays, breakout trigger, sizing caps, exit
  rules, expiry/ref ids and integration tests for CSRF/home-host rejection,
  exit proposal submission, rank-change dedupe, timeout UNKNOWN/ref guard, cancel
  while OFF and OFF-cancels-managed-orders. README/guide updated.

## 0.11.6 — 2026-12-29

- **Fixed distorted December payout-calendar month**: the calendar used raw
  trailing ex-date months, so a monthly payer with two December ex-dates in the
  trailing window (e.g., JEPQ Dec 31, 2025 + Dec 1, 2026) and none in January showed a
  huge fake December (two payouts) and a tiny January (only QYLD). Monthly payers are
  now normalized to all 12 forward months (annual trailing distribution ÷ 12) and
  quarterly payers to their latest 4 quarter-end months, so the calendar is smooth and
  sums to the annual estimate. Displayed payout-month chips / next expected month also
  use the normalized schedule (JEPQ now shows all 12 months and next expected **Jan**).
  Tests: 135 unit + 42 integration (177 total); new
  `monthly_calendar_smooths_missing_or_double_months`. Live QYLD+JEPQ calendar now
  ~$4,097/mo each month instead of $32 Jan / $8,460 Dec. README/guide/limitations notes
  on normalized calendar and ROC health estimate updated.

## 0.11.5 — 2026-12-29

- **ROC & lifecycle health indicator per Dividend Bank card**: every top-20 account now
  carries an **ROC risk tendency** (`Low`, `Low–Moderate`, `Moderate–High`, `High`,
  with REIT/BDC notes) and a computed **lifecycle health** estimate from public price
  history + trailing distributions:
  - Parses 5-year monthly closes from the Yahoo chart response (same request as
    dividends) and computes 1y/3y/5y price change, estimated 1y total return, estimated
    **ROC/erosion % of trailing distribution** (the part of yield not covered by 1y
    total return), and a 0–100 lifecycle score.
  - Card box shows green **Healthy** (score ≥70), amber **Watch** (40–69) or red
    **Caution** (<40), ROC-risk tag, estimated ROC %, 1y total return and price changes,
    with an explicit note that it is an estimate from price trend/yield — **not official
    tax ROC** (check 19a/1099-DIV).
  - Verified live: QYLD shows ROC risk High and lifecycle health from its actual price
    trend; JEPQ shows Moderate–High ROC risk with its current price trend; SCHD/VIG/etc.
    show Low ROC risk. Fake Yahoo fixture now supplies 60 monthly closes (QYLD declining)
    so tests exercise Healthy/Watch/Caution.
- Tests: 134 unit + 42 integration (176 total) with ROC/lifecycle field and QYLD
  Caution assertions. README/guide updated.

## 0.11.4 — 2026-12-29

- **Enter holdings as shares or dollars**: manual Dividend Bank cards now have a unit
  selector (**Shares** default / **Dollars ($)**). `POST /api/dividends/holdings` accepts
  `{ticker, shares}` or `{ticker, amount}` (not both; 0 removes). Exact shares are stored
  separately in `dividend_bank.json` (`shares` map) and used for the DRIP projection
  starting point, so a broker share count like **6,931.51641 JEPQ shares** is no longer
  misread as $6,931. Switching units in the card converts the current entry using the
  latest reference price; the bank holdings table now includes a **Shares** column.
  Robinhood-synced positions continue to use exact Robinhood shares automatically.
- Tests: 134 unit + 42 integration (176 total); new
  `dividend_bank_manual_holdings_accept_exact_shares_or_dollars` (shares persistence,
  projection shares, dollars switch, both-provided/negative/missing validation, zero
  removal). README/guide updated.

## 0.11.3 — 2026-12-29

- **Per-card DRIP snowball projection**: each held Dividend Bank card (including
  Robinhood-prefilled accounts like QYLD) now automatically shows:
  - **Shares now** (exact Robinhood shares when synced, or dollars ÷ reference price
    for manual amounts)
  - **Avg shares / month (year 1)** from reinvested dividends
  - **Shares after 12 months**
  - **Monthly dividends now**, **Annual dividends now**, **Year-1 annual dividends**
  - compact **6 / 12 / 24-month** rows (shares, annual income, total value, cash if
    DRIP is off). With DRIP OFF, shares stay flat and distributions show as cash.
  Backed by `single_ticker_projection()` in `dividends.rs` (constant price/trailing
  yield, monthly compounding, fractional DRIP assumed; not a forecast).
- **Clearer return-of-capital explanation** in the payout/tax rules: ROC is your own
  money coming back, reduces cost basis instead of being taxed now, is tax-deferred
  not free, and persistent ROC can erode NAV.
- Tests: 134 unit + 41 integration (175 total); new
  `single_ticker_projection_compounds_drip_and_respects_drip_off` and sync test
  assertions for QYLD per-card projection fields. README/guide updated.

## 0.11.2 — 2026-12-29

- **Clarified Dividend Bank labels**: “Income per $1,000” was an **annual** estimate
  (e.g. QYLD $124.24 per $1,000 per year ≈ $10.35/month average, from its ~12.42%
  trailing yield), not monthly. Cards now show **Trailing yield (annual)**,
  **Annual income / $1,000** and **Monthly avg / $1,000**, and the page copy explains
  the annual vs monthly difference. No data/calculation change.

## 0.11.1 — 2026-12-29

- **Dividend Bank prefill from Robinhood**: `GET /api/dividends` now calls the
  read-only Robinhood MCP overview and includes a `robinhood` block (`signed_in`,
  `holdings`, `total_market_value`). Top-20 positions held in Robinhood (e.g. **QYLD**,
  shares/avg buy/last/market value/account label) are merged into the tracker at
  **market value**, marked `source: "robinhood"` on holdings/cards, and take precedence
  over manual amounts. Manual edits/removals for synced tickers are refused with a clear
  error while the position is held there; other accounts can still be tracked manually.
  Clicking **↻ Refresh dividends** re-syncs after trades. Verified live: QYLD
  `184.021071` shares prefilled from MCP account ••••3123 at ~$3,144 market value.
- **Dashboard activity graphic**: shared animated loading overlay (`spinner` + pulsing
  bars + progress bar + message) included on dashboard pages. It appears immediately
  when clicking slow nav links (e.g. Strategy Summary shows “Building strategy summary —
  reading shadow ledgers and daily bars…”), on `↻ Live status` reload, and during
  `✦ Refresh plays`; new pages hide it on load (`pageshow`). Tests assert overlay markup
  on `/dividends`, and existing strategy/summary/Robinhood/intelligence pages keep working.
- API `set_holding` now checks synced Robinhood positions; UI hides the manual input
  for synced cards and shows “Robinhood synced” with shares/avg/market value. Fake
  Robinhood MCP fixture adds a QYLD position/quote; existing overview test updated for
  the second position.
- Tests: 133 unit + 41 integration (174 total); new
  `dividend_bank_prefills_robinhood_positions_and_protects_synced_holdings`. Docs
  README/guide updated.

## 0.11.0 — 2026-12-29

**New Dividend Bank tracker tab (`/dividends`)** with a curated **top 20 dividend accounts**
for US brokerage/IRA investors and live trailing dividend data:
- **Top 20** mix of dividend ETFs (SCHD, VYM, VIG, DGRO, NOBL, HDV, SDY, FDVV, SPHD),
  monthly options-income ETFs (JEPI, **JEPQ**, DIVO, QYLD with caution), monthly
  REITs/BDC (O, STAG, MAIN) and defensive dividend stocks (ABBV, JNJ, KO, PG). Live
  trailing 12-month distributions, trailing yield, **income per $1,000**, payout months,
  last ex-date, next expected month and per-account risk/tax/restriction notes come
  from public Yahoo Finance chart dividend events (`INVESTOR_YAHOO_BASE`, default
  `https://query1.finance.yahoo.com`). If the feed skips calendar months, recent regular
  payments are annualized by cadence (`estimate_basis`); the tracker works in **dollars
  invested**, not share-price timing.
- **Dividend bank tracker**: owner-only local state `~/.investor-mcp/dividend_bank.json`
  (0600) storing dollar amounts per ticker, monthly contribution and DRIP on/off;
  summary (invested, projected annual income, average monthly, DRIP), holdings table,
  12-month **payout calendar** built from trailing payment months and a **6 / 12 / 24-month
  DRIP snowball projection** (constant price/yield; monthly contribution split pro-rata;
  DRIP off accumulates dividends as cash).
- **Starter simulator**: equal-split one-time amount (default $3,000) + optional monthly
  contribution across checked top-20 tickers, returning starting annual/monthly income,
  calendar and 6/12/24-month projections without changing saved holdings.
- **Restrictions**: global + per-account payout/selling/tax rules (own before ex-date;
  ex-date price adjustment; payable lag; T+1 settlement; selling after ex-date keeps a
  declared dividend; qualified 60-day holding window; wash-sale 30 days; ROC for
  options/REIT/BDC distributions; DRIP/fractional broker limits; IRA rules; no lockups;
  not FDIC/NCUA insured). Visual bars for calendar, badge/notes on cards.
- **API/UI**: `GET /dividends`, `GET /api/dividends`, `POST /api/dividends/holdings`,
  `POST /api/dividends/settings`, `POST /api/dividends/simulate`; new **Dividend Bank**
  nav tab; `dividend.js` loaded via `dividend_html.rs` with `node --check` test and
  dashboard integration test. Fake server added Yahoo chart dividend fixtures.
- Tests: 133 unit + 40 integration (173 total). README/guide/CLI env docs updated.

## 0.10.4 — 2026-12-28

**Documentation, help text and metadata sync** for all features shipped through 0.10.3
(no trading behavior change):
- README: accurate `/intelligence` visual-guidance statuses (including red ✗ NOT LIVE
  NOW), dashboard tab list, Robinhood coverage wording, `investor://strategies` resource
  description, local-state files (`trade_check_history.json`, trading state/log, saved
  slates), live-verified trading note (no live orders; fake-MCP verified + read-only
  live status), project layout (`src/history.rs`, `src/trading.rs`), and expanded unit/
  integration test coverage text.
- MCP resources (`src/guide.rs`): strategy/models/Robinhood resource titles and
  descriptions now cover Smalls, Mind Move, OpenCode Go, ticker-only `trade_check`,
  History, visual guidance and the approval-gated AI Stock Manager; guide dashboard pages
  and OpenCode setup updated.
- CLI help: OpenCode Go provider/env vars, History note for `investor-mcp check "R"`;
  missing-key message lists `OPENCODE_GO_API_KEY`; MCP server instructions mention
  ticker-only `trade_check`, history and visual guidance.
- GitHub repo description updated; tests unchanged: 128 unit + 39 integration (167 total).

## 0.10.3 — 2026-12-28

- **Visual guidance in Check a trade results**: the `/intelligence` result card now
  opens with a colored verdict panel (green ✓ **GO**, amber ! **ADJUST** with
  "caution — not a green light", red ✗ **NO_GO** with "not right for this strategy"),
  a rules-score bar, and a per-provider **AI panel** listing each model as its own
  colored tile: Perplexity live news plus Muse 1.1 / xAI (Grok) / OpenCode Go blind
  reviews, each with ✓ CONFIRM, ! CAUTION, ✗ AVOID or – not checked/off. Missing
  providers from a saved/partial run appear as grey "not used" tiles.
- **Strategy lineup blocks**: each scanned knowledge-map strategy gets a colored block
  (green ✓ LINES UP, amber ! CAUTION — conditions live but history not confirmed,
  red ✗ NO — not right for this strategy, grey block with red ✗ NOT LIVE NOW — does
  not line up) with a score bar and
  compact verdict/summary/plan detail instead of a plain text list.
- **Map colors**: the knowledge-map strategy nodes now color green/amber/red for
  lines up / caution / not live (previously only active strategies turned green),
  with amber leaf + connection styles; strategy notes explain why when clicked.
- CSS for `ti-guide`, `ti-ai-*`, `ti-strat-*` and map `warn`; JS `guidance()`,
  `aiTile()`, `aiState()`, updated `strategyScan()`/`light()`. Added
  `intelligence_js_parses_when_node_is_available` (`node --check` on `intelligence.js`);
  page test checks the guidance/scan markup hooks. README/guide updated.
- Tests: 128 unit + 39 integration (167 total).

## 0.10.2 — 2026-12-28

- **Check history button**: every completed `trade_check` run (ticker-only strategy scan
  or a full-trade check, in the dashboard, CLI or MCP) is now saved locally owner-only
  to `~/.investor-mcp/trade_check_history.json` (0600, newest 50, no API keys/tokens).
  Each entry stores the input label, symbol, verdict, score, headline, the full result
  (strategies, saved slate mentions, candidate plan, checks, live research, blind second
  opinions) plus `history_id` / `history_saved_at`.
- **Review without re-running AI**: `/intelligence` **Check a trade** now has a **History**
  button that lists saved checks (newest first) and reopens any entry in the normal
  result card/map. Loading history is a local file read through `GET
  /api/trade-check/history` + `POST /api/trade-check/history/get` — **no model/network
  calls**; the view is labelled "review only — no AI calls made" with a Back to History
  button.
- New `src/history.rs` (atomic private writes, corrupt-file tolerant, unknown-id/missing-id
  errors), dashboard routes, `intelligence.js` history UI + CSS, README/guide updates.
- Tests: 127 unit + 39 integration (166 total). New `history::tests::
  saves_lists_and_replays_owner_only_without_network` and
  `trade_check_history_replays_saved_runs_without_calling_ai_again` (first AI run saved,
  list/get return the same result while model-request count stays unchanged, bad ids
  rejected, second run newest-first, owner-only file, no fake keys leaked; existing page
  test checks the History button/JS).

## 0.10.1 — 2026-12-28

- **Check a trade now accepts a ticker alone** (`R`, `NVDA`, …) and answers "which
  strategies line up?" without requiring buy/sell/stop. `trade_check` / `investor-mcp check`
  / the `/intelligence` form detect a ticker-only request (`orchestrator::parse_symbol_only`)
  and run a new `orchestrator::check_symbol_trade` scan:
  - evaluates every knowledge-map strategy's live conditions, own-history replay,
    verdict/score and ATR-based plan for that symbol;
  - lists saved current-session slate plays (7 Plays, Daily Mover, Ride & Sell, Smalls,
    Mind Move) that mention the ticker;
  - builds a candidate plan from live data (best active strategy, else a neutral
    1.5-ATR stop / 1.5R target test plan) and judges it with rules, replay, Perplexity
    live research and blind second opinions when AI is on (AI research now runs for a
    ticker scan even if the free checks are imperfect, so the mind can take a crack);
  - keeps the full-plan path unchanged: entering buy/sell/stop still checks your exact
    trade and returns GO/ADJUST/NO_GO with a better-tested version when one exists;
  - partial trade descriptions keep their specific missing-field errors (e.g.
    `buy AAPL at 190` still says the sell price is missing).
- **`/intelligence` UI**: form copy/placeholder lead with ticker-only; boxes mode works
  with just a ticker; result card shows a **Which strategies line up** list (line up /
  conditions live but history not confirmed / not live now), saved slate mentions,
  candidate plan and the AI trade-mind verdict/research/blind second opinions.
- CLI `investor-mcp check "R"` prints the lineup, saved slates, candidate plan and
  research; MCP `trade_check` description/schema updated; README/guide updated.
- Tests: 126 unit + 38 integration (164 total); new `parses_ticker_only_requests` and
  `ticker_only_check_lists_strategies_and_lets_the_mind_take_a_crack` (strategies rows,
  conditions, candidate plan, live AI research + blind panel, saved slate mention,
  `ai:false`, full-plan path preserved). Fake server unchanged beyond existing fixtures.

## 0.10.0 — 2026-12-28

**Two new strategy tabs — Smalls (small-risk $1–$5 testing) and Mind Move (daily
LLM/mind-map idea for the 24-hour cycle)** — plus both slates wired into the AI Stock
Manager, shadow performance, CLI, MCP and docs.

- **Smalls** (`/smalls`, CLI `investor-mcp smalls`, MCP `smalls_playbook`, source
  `src/smalls.rs`): scans liquid **$1.00–$5.00 US common stocks** (curated list +
  Robinhood movers + StockTwits trending; 20-day average dollar volume >= $1M, average
  daily range >= 2.5%) with `DIP_BUY` / `BREAKOUT_POP` / `RANGE_SCALP` entries and the
  other strategies' play schema. Whole-share size is capped at **max $50 risk at the
  stop and max $100 position value per play**; up to 5 plays; **24-hour cycle** (enter
  on the session date, exit any remainder by 15:50 ET on `exit_by` = next trading
  session). Own-setup replay + Trade Intelligence review, ledger + shadow performance.
- **Mind Move** (`/mind-move`, CLI `investor-mcp mind-move`, MCP `mind_move_playbook`,
  source `src/mind_move.rs`): asks all configured AI providers (Muse 1.1, xAI,
  Perplexity, OpenCode Go) for 1–3 liquid US picks grounded in the trading knowledge
  map, account size and price cap. If no AI key answers or the picks are unusable, the
  local mind map (`find_ideas`: rules + own-history replay) fills in, with a short
  liquid-ticker fallback so the daily cycle still has an idea to review. Picks are
  built from live public data (buy-limit entry, stop 1.5 ATR, targets 1.5R/2.5R,
  15:50 ET hard exit, default next-session 24-hour cycle) and reviewed with the new
  `orchestrator::review_single_play`; unlike other slates, ADJUST/NO_GO picks stay
  visible for reading, while the AI Stock Manager only acts on **GO**.
- **Manager + dashboard integration**: `trading::manager_candidates` now scans
  `smalls` and `mind_move` saved slates alongside `daily_mover` and `ride_sell`, using
  each play's `account_fit.suggested_shares` (so Smalls stays tiny) and `mind.verdict
  == GO`. New dashboard routes `/smalls`, `/mind-move`, `/api/smalls`,
  `/api/mind-move`; `/refresh` regenerates all five slates; top nav gains **Smalls**
  and **Mind Move** tabs; Strategy Summary covers 6 strategies.
- **Tests**: 125 unit + 37 integration (162 total). New `smalls_cli_slate_risk_caps_schema_and_ledger`
  and `mind_move_falls_back_to_mind_map_and_uses_ai_picks_when_available`, plus
  `manager_candidates_reads_smalls_and_mind_move_go_plays`, Smalls own-setup mind
  review and small-account price-cap coverage, `smalls_size_caps_risk_and_position`,
  `parse_picks_accepts_json_and_clamps_hold`, dashboard tab/API/refresh checks and
  MCP tool coverage (37 tools). Fake server adds $1–$5 fixture symbols and a
  `task=mind_move` model response.
- **Live note**: no real orders were placed; dashboard AI Stock Manager switches were
  left as the user set them (approval still required; Robinhood human trade approval
  still OFF at last read-only check).

## 0.9.2 — 2026-12-28

- **Fixed "Manager check: undefined …" message** after clicking **Run manager check
  now**: the tick response carried its note only under `summary.note`, but the page
  read a top-level `note`. `/api/trading/manager/tick` now also returns a top-level
  `note`, and the page shows the summary plus counts (`candidates`, `new`, `submitted`,
  `pending`) without `undefined`.

## 0.9.1 — 2026-12-28

- **Fixed `/robinhood` stuck on "Loading…"**: a JavaScript syntax error in the new
  AI Stock Manager switch markup (`Require my approval` row) stopped the page script
  before it fetched accounts/trading status, so the switches and trading panel never
  rendered. Rewrote the row with a precomputed `approvalNote` string; both switches,
  readiness warnings, proposals and the manual order ticket now render correctly.
  The other strategy tabs were unaffected and their green dots (live prices, Robinhood
  connected, 4/4 model keys) were accurate.
- Added `embedded_dashboard_scripts_parse_when_node_is_available` — runs `node --check`
  on the generated `/robinhood` and strategy-page inline scripts in tests when Node is
  available (Node is present on CI runners). Tests: 122 unit + 35 integration (157).
- Live-verified with headless Chrome: `/robinhood` renders **AI Stock Manager: OFF**,
  **Require my approval: ON**, the readiness notice (Robinhood human approval OFF),
  no-proposal state and the manual ticket. Switches remained on safe defaults; no real
  orders were placed.

## 0.9.0 — 2026-12-28

**Approval-gated AI Stock Manager + equity order ticket** on `/robinhood`, with two
switches (default safe: manager OFF, approval required ON).

- **AI Stock Manager ON/OFF**: persisted owner-only in `~/.investor-mcp/trading_state.json`
  (default OFF). While the dashboard is open, a background loop checks saved slates every
  20s for plays with Trade Intelligence verdict **GO** (LONG) and builds regular-hours
  limit-buy tickets sized from each play's `account_fit` whole-share count, deduplicated
  per `session|strategy|play` (`management.manager_tick`).
- **Require my approval ON/OFF**: default ON. When ON, manager proposals appear in the
  panel for **Approve & submit** / **Decline**, and `place` refuses unless Robinhood's own
  `human_must_approve_trades` setting is ON for the agentic/MCP account (the order waits
  for approval in the Robinhood app). Turning it OFF is a separate explicit opt-in
  (manager must be OFF first; typed `ALLOW_UNATTENDED` confirmation); when OFF the
  manager may submit new GO orders without asking in the app, and if Robinhood approval is
  also OFF they can execute immediately. The UI shows when autonomous mode is active.
- **Manual equity order ticket**: symbol, Buy/Sell, Market/Limit, quantity, limit price,
  `gfd`/`gtc`. **Preview order** calls `review_equity_order` (simulation, open price/alerts);
  **Place order — I approve** requires manager ON + confirm `APPROVE` + (when approval
  required) Robinhood human approval ON; **Cancel open equity order** uses
  `cancel_equity_order` with manager ON + confirm. Only these three equity order tools are
  reachable; options/crypto/watchlist/alert/scan writes remain refused.
- **Audit + safety**: every placement/cancellation/switch/proposal is appended owner-only
  to `~/.investor-mcp/trading_log.jsonl` (0600); state/proposals owner-only (0600);
  account numbers masked in responses; no OAuth tokens logged. Endpoints: `GET
  /api/trading/status`, `POST /api/trading/toggle`, `/approval`, `/preview`, `/place`,
  `/cancel`, `/manager/tick`, `/proposals/approve`, `/proposals/decline`.
- **Fixed stray fake Robinhood OAuth tabs**: our integration tests started the fake
  OAuth endpoint without suppressing the browser, so tests could launch the desktop
  browser at the fake OAuth URL (blank/dead page after the test server stopped). All
  tests now set `INVESTOR_NO_BROWSER=1`, and the dashboard reuses an in-flight sign-in
  instead of spawning a new tab when Connect is clicked again.
- Tests: 121 unit + 35 integration (156 total); new `trading_ai_manager_switches_approval_and_browser_safety`
  covers sign-in dedupe, switch defaults, preview/place/cancel guards, proposal queue,
  approve/decline, autonomous opt-in with typed confirmation, auto-submit, owner-only
  state/log, and no token/account leaks.
- Live note: Robinhood human trade approval is still **OFF** on the MCP account (read-only
  check). Turn it ON in the Robinhood app before using **Require my approval ON**; the
  app refuses placement while it is OFF. Both switches remained OFF/ON (safe defaults)
  after install; no real orders were placed.

## 0.8.3 — 2026-12-28

**Slates now show only plays that earned their place, so expect fewer than seven.**

- History is replayed on past days when the stock showed the *same setup*, found by running the
  strategy's own rules day by day. Before, it replayed buying on any day, which mostly rewarded
  stocks that had been rising. Ride & Sell tests the run-up pattern, not earnings timing.
- Plays that lost money, have no matching history, or could not be checked are rejected. They no
  longer return to fill empty slots. All three strategies now replace rejections, from up to 40
  candidates, and list the reason for each one.
- Grades come from the review: B needs a clean pass and a setup that beat buying on any random
  day, A also needs history better than luck (the bar rises with the number of candidates), C is
  the rest. The bonus for cheap shares is gone.
- Each card shows one whole-share size, inside both the 1% risk and 25% position limits, and
  states the target as a percentage. A $1 move means nothing without the share price.
- The account price limit now also applies to Daily Mover and Ride & Sell.
- AI research runs only on candidates that pass the free checks.
- The shadow ledger records new picks after a same-day refresh instead of dropping them.
- Tests: 118 unit + 34 integration (152 total) covering own-setup replay, honest grading,
  rejected-play listing/replacement, one-size cards and the OpenCode Go provider.
- Live check (2026-12-28): all four providers replied OK to `models test` (Muse 1.1,
  xAI Grok, Perplexity Agent API, OpenCode Go `deepseek-v4.1-flash`). First live
  `playbook --refresh` at account $2,200 scanned 237 symbols, skipped 34 above $110,
  rejected CHWY/HPQ/OKE with reasons and produced 7 grade-C conditional plays
  (U, KMI, GM, KMX, DBX, VTRS, CCL; all ADJUST). No real orders.

## 0.8.2 — 2026-12-28

**OpenCode Go provider + DeepSeek V4.1 Flash** (`opencode`, default model
`deepseek-v4.1-flash`) so you can use an OpenCode API key in the app.

- New provider row **OpenCode Go** (`opencode`; aliases `opencode-go`, `oc-go`) using the
  OpenAI-compatible Go API `https://opencode.ai/inference/go/openai/v1`. Key envs:
  `OPENCODE_API_KEY` / `OPENCODE_GO_API_KEY` (or save in **🔑 Models & keys**).
  Base/model overrides: `INVESTOR_OPENCODE_BASE`, `INVESTOR_OPENCODE_MODEL`,
  `investor-mcp models set-model opencode deepseek-v4-pro` (other Go models work too).
- Requests identify as `investor-mcp` and send the required stable
  `x-opencode-session` header; `chat_recent` now supports per-provider extra headers
  (`HttpClient::post_json_bearer_headers`).
- OpenCode Go joins the blind second-opinion panel when its key is saved (majority rule:
  at least 2 AVOID and a majority of answered reviewers); AI research, ask, strategy,
  trade check/ideas and the automatic Trade Mind all include it when configured.
- Models status now shows 4 providers; dashboard header dot shows `(3/4 ready)` yellow
  until the OpenCode key is added, `(4/4 ready)` green when all four are saved.
- Docs/help/resources updated. Tests: 114 unit + 33 integration (147 total); new
  `opencode_go_provider_uses_session_header_and_deepseek_model` verifies key/base/model
  status, the fake Go API rejects a missing `x-opencode-session`, alias + model override
  and research with only OpenCode configured.
- Note: OpenCode Go is intended for coding-agent traffic (check its terms for market
  research). A Console personal/service-account API key is required (the OpenCode CLI
  login credential was rejected as a direct API key, HTTP 401). Live-verified with a
  Console key on 2026-12-28: `models test opencode` → `deepseek-v4.1-flash` replied OK.

## 0.8.1 — 2026-12-28

**Status dots in the dashboard header** — green = all live/connected, yellow = partial or
some issue, red = not connected/unavailable, with tooltips explaining each state.

- **Live status** button dot: green when every play in the slate has a live price and no
  UNKNOWN status; yellow when only some plays have live prices (or the slate is empty);
  red when no live prices are available.
- **Robinhood** button now shows connection state like the model counter: green dot +
  `Robinhood · Connected` when signed in with tools cached and the endpoint reachable;
  yellow for sign-in pending, token refresh, endpoint issue or tools still loading; red
  + `Connect Robinhood` when not connected. Live JS (`/api/robinhood`) updates the dot,
  label and tooltip after load and after sign-in/sign-out.
- **Models & keys** button dot: green `(3/3 ready)` when all providers have keys, yellow
  `(2/3 ready)` when some are configured, red `(0/3 ready)` when none; after **Test all
  connections** it switches to live results `(N/3 live)` — green only when every provider
  answered OK, yellow when some failed/missing, red when none connected.
- Server-rendered initial state (from local token/key state + live review) so dots are
  correct before JS finishes; `HeaderStatus` unit tests cover all tones. Tests: 114 unit +
  32 integration (146 total); new `header_status_dots_reflect_live_robinhood_and_models`
  drives unsigned → red, 2 keys → yellow, 3 keys → green, Robinhood sign-in → green,
  sign-out → red.

## 0.8.0 — 2026-12-28

**Trade Intelligence** (`/intelligence`): a sourced trading knowledge map that checks your
trades and finds new ones.

- `investor-mcp check "buy 50 AAPL at 190, sell at 192.50, stop 188.75"` (MCP `trade_check`)
  answers GO, ADJUST or NO_GO with reasons, and suggests a better-tested version if one exists.
- `investor-mcp ideas --min 1 --max 3` (MCP `trade_ideas`) scans for live setups that fit a
  dollar move. It returns nothing when nothing qualifies. Ideas enter the shadow ledger.
- `investor-mcp knowledge` (MCP `trading_knowledge`) shows the map. Add or override nodes and
  strategies with JSON files in `~/.investor-mcp/knowledge/`.
- Plans are replayed on the stock's own daily bars, with ambiguous days counted as losses.
- Ideas scan about 190 stocks across sectors and skip share prices that do not fit the account.
- Muse and Grok review the numbers blind (no ticker) when their keys are saved.
- Exit dates skip exchange holidays (Trade Intelligence only).

**Perplexity moved to the Agent API** (`/v1/agent`). Perplexity ended Sonar Chat Completions
support on 2026-09-27. The model setting is now an effort level (default `fast`); saved
`sonar*` values are mapped automatically.

**Wired into the slates (not just a review page):** every 7 Plays, Daily Mover and
Ride & Sell candidate is now automatically run through Trade Intelligence — knowledge
map rules, own-history replay, and (when keys are set) Perplexity live news plus blind
Muse/Grok second opinions — before it is shown. `NO_GO` candidates are dropped and
replaced from the next-best affordable candidates; every surviving play carries a
`mind` block (verdict, score, evidence, failed checks, live research, blind views)
rendered on its card. Switches: `INVESTOR_TRADE_MIND=off`,
`INVESTOR_TRADE_MIND_AI=0`.

**7 Plays widened + volume concept:** 7 Plays now scans the ~190-stock sector-spread
`SWING_UNIVERSE` plus liquid ETFs and live movers/trending (up to ~260 names), not just
famous mega-caps. Account size is auto-read (read-only) from the signed-in agentic
Robinhood MCP account (else the $10,000 example; `INVESTOR_ACCOUNT_SIZE` override).
Stocks priced above `account × 25% ÷ 5 shares` are skipped when enough affordable plays
exist, affordable names get a ranking bonus, and every play carries `account_fit` with
suggested whole shares, target gain, stop loss and gain per $1 move — because 100
shares × a $1–3 move matters far more than 1 share of an $800 stock × the same move.
Daily Mover and Ride & Sell also get account-aware sizing, the volume bonus, the
automatic mind review and the `mind`/`account_fit` blocks. `ideas`/`trade_ideas` default
to the connected MCP account size when no account is supplied.

**Fixes**: Daily Mover cut its list at 52 names, so live movers and trending stocks were never
scanned (now 100); the dashboard no longer dies if its launcher stops reading output after the URL; the
Robinhood sign-in callback reads the full request before replying, which avoids a browser
"connection reset" page after a successful sign-in.

- Tests: 112 unit + 31 integration (143 total). New `tests/intelligence_e2e.rs`
  covers Trade Intelligence (check, ideas, vetoes, blind panel, dashboard) plus the
  automatic mind on every slate, NO_GO replacement, wide 7 Plays universe, small-account
  price cap, volume/share-count `account_fit`, AI review wiring and the off switches.

## 0.7.0 — 2026-12-28

**Robinhood investing screen** (`/robinhood`) + `GET /api/robinhood/overview`: connected
accounts, portfolios, equity positions and a clear "what MCP manages vs what it does
not" map.

- New dashboard page `/robinhood` with a **Robinhood** top-nav tab: hero connection
  status/chips (MCP tools, read-only, trading/write, token auto-refresh), sign-in card
  with in-app OAuth polling when signed out, and when signed in:
  - **Accounts & balances** cards from read-only `get_accounts` + `get_portfolio`
    (`total_value`, cash, buying power, equity value, badges for Default / Agentic-MCP
    / account type; account numbers masked to last 4). Trade-approval state
    (`human_must_approve_trades`) and pending approvals for agentic accounts, with a
    clear warning when human approval is OFF (change happens in the Robinhood app).
  - **Open equity positions** table from `get_equity_positions` enriched with
    `get_equity_quotes` (qty, avg cost, last, market value, unrealized P&L / %).
  - **What the Robinhood MCP manages**: all 88 discovered tools grouped into coverage
    categories with counts and runnable-in-app badges (read-only vs write/trading).
  - **What is NOT managed by the Robinhood MCP**: daily strategies (7 Plays, Daily
    Mover, Ride & Sell), shadow ledger, paper trading, AI research, real order
    placement/cancellation, trade-approval setting changes, deposits/withdrawals/
    transfers/statements/tax docs, and public market data used by strategies.
  - **Tool catalog**: search + filter (all / read-only runnable / trading-write),
    expandable descriptions, required-argument hints, JSON arguments box + Run for
    read-only tools; write tools listed but refused.
- New `GET /api/robinhood/overview` (read-only tools only; tokens never included).
  Non-agentic accounts skip the approval calls (Robinhood rejects them with 400), so
  the live overview has no spurious warnings. All dashboard navs now include the
  Robinhood tab.
- Live-verified against the signed-in account: 88 tools = 58 read-only + 30
  write/trading across 14 categories (7 read-only categories, 4 write categories in
  the real catalog), 2 accounts read (default individual + agentic "MCP" account),
  portfolio/positions/quotes/approval status shown, no tokens in responses.
- Tests: 87 unit + 21 integration (108 total). New
  `robinhood_investing_screen_overview_accounts_coverage_and_not_managed` covers page
  shell/nav, unsigned overview, full fake OAuth sign-in → overview accounts/portfolio/
  positions/market value/P&L/approval/pending approvals, coverage counts and
  runnable/refused categories, write-tool refusal, sign-out reset.

## 0.6.0 — 2026-12-28

**In-app Robinhood connect — no Claude Code or external MCP client needed.** The
dashboard now performs the full Robinhood official Trading MCP OAuth 2.1 + PKCE
sign-in itself, like Ultimate Harness's Sites flow.

- New `src/sites.rs`: hosted MCP "site" for Robinhood's official Trading MCP —
  protected-resource discovery, dynamic client registration
  (`https://agent.robinhood.com/oauth/trading/register`), PKCE S256 in a loopback
  callback on `127.0.0.1`, token exchange + automatic refresh, and a Streamable-HTTP
  MCP session (`initialize`, `Mcp-Session-Id`, `notifications/initialized`,
  `tools/list` with cursor pagination, `tools/call`, JSON or SSE replies).
- Tokens are stored owner-only (0600) in `~/.investor-mcp/site_tokens.json`,
  separate from AI provider keys, and are never printed, logged or returned by any
  API/page; sign-out removes them. Site config lives in `~/.investor-mcp/sites.json`.
- Dashboard **🦅 Connect Robinhood** modal is now an actual connector:
  - **Sign in with Robinhood** (`POST /api/robinhood/connect`) opens Robinhood's OAuth
    page in the default browser, shows a waiting state with a fallback link/copy
    button, and polls `GET /api/robinhood` every 2 s until the callback completes.
  - Signed-in view shows token status/auto-refresh, **↻ Refresh tools**
    (`POST /api/robinhood/refresh-tools`), **Sign out** (`POST /api/robinhood/logout`),
    the discovered tool catalog, and lets you **run read-only Robinhood tools right
    in the app** (`POST /api/robinhood/call`, e.g. `get_accounts`,
    `get_equity_positions`) with a JSON arguments box and output viewer.
  - **Trading / account-changing tools are listed but never runnable from
    investor-mcp** — they are refused before any network call; real orders still go
    only through Robinhood's official MCP with explicit human approval. The
    external-client setup commands/JSON remain as an optional collapsed section.
- `investor://robinhood`, README and `--help` updated; still no real orders placed by
  this app.
- Tests: 87 unit + 20 integration (107 total). New fake OAuth 2.1 + authenticated MCP
  endpoints in the test server; `dashboard_robinhood_in_app_oauth_read_only_calls_refresh_and_logout`
  drives the whole flow end-to-end: connect → browser callback → token exchange →
  tools/list → read-only call → write-tool refusal (no MCP request sent) → expired
  token refresh → sign-out cleanup, with 0600 token-file checks and assertions that
  token values never appear in API responses.

## 0.5.1 — 2026-12-28

Visible **🦅 Connect Robinhood** panel in the local dashboard so it is clear how
Robinhood's official Trading MCP connects and why the app itself never asks for a
Robinhood login.

- New hero button **🦅 Connect Robinhood** on the 7 Plays, Daily Mover and Ride & Sell
  dashboard pages (not on static HTML) opening a "Robinhood MCP connection" modal.
- New `GET /api/robinhood` (and `POST /api/robinhood/check`) local 127.0.0.1 endpoint:
  reports public market data as active (no login needed), live-probes Robinhood's
  official Trading MCP endpoint (`https://agent.robinhood.com/mcp/trading` by default)
  for reachability / HTTP 401 OAuth challenge / protected-resource and authorization-server
  metadata, and returns copyable setup commands: `claude mcp add investor -- <this
  binary>`, `claude mcp add robinhood-trading --transport http <url>`, Claude Desktop
  steps, and a generic `mcpServers` JSON example with copy buttons.
- The panel explains the flow in-app: public data is already on; real account access and
  orders happen only through `robinhood-trading` in the user's own MCP client after
  Robinhood OAuth + explicit human approval; investor-mcp never asks for or stores
  Robinhood credentials or OAuth tokens, and its `paper_*` tools stay simulated.
- Tests: 83 unit + 19 integration (102 total); new `dashboard_robinhood_connect_panel_and_api`
  checks the button/modal on all strategy pages, the API probe, setup commands/JSON, and
  that no secrets are written.

## 0.5.0 — 2026-12-28

Two new daily strategies — **Daily Mover** and **Ride & Sell** — each with its own page
and CLI/MCP entry point, plus a **Strategy Summary** with shadow performance of every
generated play across all three strategies.

- **Daily Mover** (`daily-mover` CLI, MCP `daily_mover_playbook`, dashboard `/daily-mover`):
  up to 7 common stocks (ETFs excluded) with repeated $1–4+ daily swings — 20-day average
  range >= $1, at least 7 of 20 sessions with a $1+ range, >= $20M daily dollar volume,
  price >= $5 — as same-session plays across 3 morning / 2 midday / 2 afternoon ET
  windows. Styles BREAKOUT_POP (buy-stop above prior high), DIP_BUY (buy-limit pullback),
  RANGE_SCALP (afternoon lower-band limit); stop from ATR, targets 1.5R/2.5R, 1%-risk
  sizing example, mover metrics, management plan and a **hard exit 15:50 ET on the
  session date** (no overnight hold).
- **Ride & Sell** (`ride-sell` CLI, MCP `ride_sell_playbook`, dashboard `/ride-sell`):
  up to 7 stocks reporting earnings 2–21 days out (public Robinhood
  `/marketdata/earnings/?symbol=SYM` metadata) that are in a constructive gradual climb
  (SMA trend, RSI 38–76, momentum and up-day consistency filters). Controlled pullback
  entry zone, stop ≈ 1.6 ATR, targets 1.5R/2.5R, sell 50% at Target 1 and move the stop
  to breakeven, and **exit the remainder by 15:40 ET on `exit_by`** — earnings day for
  after-close reports, previous weekday for before-open/unknown times (never hold
  through the release as part of the plan). Each play has an `earnings` metadata block.
- **Shadow performance ledger & Strategy Summary** (`summary` CLI, MCP
  `strategy_summary`, dashboard `/summary`, static `strategies/summary.html`): every
  generated play is appended to `strategies/<id>/ledger.jsonl` (owner-only 0600,
  deduplicated by session_date + play id, even if the user never takes it). Evaluated
  against public daily bars: entry only on/after the session date, stop-first when stop
  and target touch the same day, 50% at Target 1 + breakeven stop, remainder at Target 2
  or the `exit_by` close, no fees/slippage. Per-strategy and overall metrics (plays
  tracked, pending, no_entry, entered, open, closed, trigger rate, win rate, avg/total R,
  avg win/loss R, profit factor, best/worst R, hypothetical account %/$ on $10k at 1%
  risk per play), recent tracked plays and current-slate status.
- **Dashboard**: `/` stays 7 Plays; new pages `/daily-mover`, `/ride-sell`, `/summary`
  with top navigation and a shadow-performance panel on each strategy page; new JSON
  endpoints `/api/daily-mover`, `/api/ride-sell`, `/api/summary`; `POST /refresh`
  rebuilds all three strategies. Static pages saved under `strategies/<id>/` (+
  `latest.html`, `summary.html`).
- **MCP**: 29 → 32 tools; new resource `investor://strategies`; updated
  `investor://guide` and server instructions. Existing 7 Plays tools unchanged but now
  also feed the shadow ledger. Keys still never exposed via MCP.
- Tests: 83 unit + 18 integration (101 total); new `tests/strategies_e2e.rs` covers
  Daily Mover/Ride & Sell CLI schema, saved-slate reuse/refresh and ledger dedupe, seeded
  historical plays evaluated closed/no-entry in the summary, MCP strategy tools and
  dashboard pages/APIs.
- Research/paper only — no real orders.

## 0.4.0 — 2026-12-27

In-app AI key management + clearer provider labelling + mix-up protection + xAI Live Search deprecation fix.

- Dashboard **🔑 Models & keys** panel (opens automatically when no provider has a key):
  one clearly labelled row per provider — **Muse 1.1 (Meta) / `muse`**, **xAI (Grok) /
  `xai`**, **Perplexity (Sonar) / `perplexity`** — with its own password field,
  key-format hint, current status (Configured · saved on this computer / Configured ·
  env:NAME / Needs key), **Save key**, **Test**, **Test all connections**, **Save model**
  override, and **Remove saved**. Saved keys are never displayed again or returned.
- New local dashboard endpoints (bound to 127.0.0.1 only): `GET /api/models`,
  `POST /api/keys` ({provider, key?, model?}; saves to owner-only secrets.json/models.json,
  returns only status), `POST /api/keys/remove`, `POST /api/models/test` (parallel tiny
  live calls per provider with reply/model/latency/error; unconfigured providers reported
  as such). `POST /research` error now opens the keys panel in the UI.
- Key mix-up guard in `models::set_key` (CLI + dashboard): `pplx-...` keys are rejected in
  the xAI/Muse rows with a "save under Perplexity" hint, and `xai-...` keys are rejected
  in the Perplexity/Muse rows with a "save under xAI" hint. Other/unknown formats are
  still accepted (no false positives for standard keys or test keys).
- CLI `models set-key` prompt now names the provider, model, key-format hint and env
  fallback before asking for the hidden key; success line suggests `models test <id>`.
- Provider status JSON adds `key_hint`.
- Tests: 69 unit + 13 integration (82 total); new dashboard key-management test covers
  wrong-row rejection, saving all three keys, 0600 storage under the right provider ids,
  model override, test all/single, removal and no secret echo.
- **Live-provider finding fixed:** xAI's chat-completions `search_parameters` Live Search returns
  HTTP 410 (deprecated — "switch to the Agent Tools API"), so the client no longer sends it;
  xAI/Muse answer from model knowledge, while Perplexity provides live web search + citations.
  Provider descriptions, resource `investor://models`, prompts and UI text updated accordingly.
- Live-verified real xAI + Perplexity keys via `models test` (both OK) and a live
  `research --refresh` on the 7 plays (Perplexity parsed 7 per-play verdicts + citations;
  xAI succeeds without search parameters); Muse key not yet added.

## 0.3.0 — 2026-12-27

Optional AI research layer for the 7 Plays: **Muse 1.1 (Meta)**, **xAI (Grok)** and
**Perplexity (Sonar)**. Keys are optional; everything else keeps working without them.

- New `models` module (`src/models.rs`): provider registry (muse → `muse-ember-1.1` at
  `https://api.meta.ai/v1`; xai → `grok-4.20-0309-reasoning` at `https://api.x.ai/v1`;
  perplexity → `sonar-pro` at `https://api.perplexity.ai`; aliases meta/grok/pplx),
  OpenAI-compatible `/chat/completions` client, xAI Live Search via `search_parameters`
  with plain-chat retry, Perplexity citation/search_results parsing, per-request timeout
  (`INVESTOR_LLM_TIMEOUT`, default 120s), key redaction.
- Owner-only secret store `~/.investor-mcp/secrets.json` (0600) + model/base overrides in
  `~/.investor-mcp/models.json` (0600); env keys (`MUSE_API_KEY`/`MODEL_API_KEY`/`META_API_KEY`,
  `XAI_API_KEY`/`GROK_API_KEY`, `PERPLEXITY_API_KEY`) and env model/base overrides take
  precedence. Keys never printed/logged/returned; MCP has no key-write tool.
- CLI `models` (`list|status`, `set-key <provider> [--stdin]` with hidden prompt,
  `remove-key`, `set-model`, `set-base`, `test [providers]`), `--json` variants.
- AI research on the 7 (`src/research.rs`): `investor-mcp research [--models ...]
  [--refresh] [--no-web] [--json]` (also dashboard **✦ AI research** → `POST /research`,
  and MCP `research_playbook`). Models return per-play verdict CONFIRM/CAUTION/AVOID,
  confidence, summary, risks, catalysts/news, overall read, one new strategy idea;
  merged into per-play entries + consensus (ties break toward the more cautious verdict),
  citations retained, failures isolated per provider, unparseable output preserved as raw
  excerpt. Saved to `playbooks/{date}.research.json` + `.md` and rendered into HTML as an
  AI research panel + per-card AI verdict blocks; cached for the same slate unless
  refreshed/invalidated.
- Ask/strategy: `investor-mcp ask "<question>"` (slate+regime context by default,
  `--no-context`, `--no-web`; answers + citations saved under `research/ask-*.json/.md`);
  `investor-mcp strategy ["idea"]` for a new concrete, rules-based 1–7 day strategy
  (saved under `research/strategy-*.json/.md`). MCP read-only tools `list_models`,
  `ask_models`, `model_strategy`; MCP `research_playbook`.
- MCP tool count 25 → 29; new resource `investor://models` (resources 4 → 5); updated
  server instructions, guide and dashboard (AI research button, `/research` route,
  `/api/playbook` includes `research`).
- Tests: 68 unit + 12 integration (80 total) with fake OpenAI-compatible endpoints for
  research, caching, ask/strategy, key storage/no-leak, dashboard AI route and HTML
  panel/blocks.
- Version 0.3.0. Not live-verified against real provider APIs (no keys present);
  verify with `investor-mcp models test` after adding a key.

## 0.2.0 — 2026-12-26

Daily **7 Plays** app: seven actionable stock/ETF swing-trade plans for every trading day,
usable without an MCP client.

- New `playbook` engine (`src/playbook.rs`): 40-symbol universe (liquid ETFs + mega-caps +
  Robinhood movers + StockTwits trending), parallel history fetch, market regime (SPY),
  style classification (BREAKOUT, TREND_CONTINUATION, PULLBACK, OVERSOLD_BOUNCE,
  ETF_TREND, ETF_OVERSOLD_BOUNCE, HEDGE, fallbacks), diversification caps, 3/2/2
  Morning/Midday/Afternoon (US/Eastern) slot assignment, defined entry rules, stops,
  target 1 at 1.5R (sell 50%), target 2 at 2.5R, sizing example, confirmation/invalidation,
  day-by-day management, hard exit within 7 calendar days, StockTwits sentiment + Google
  News catalyst enrichment and copyable paper-trade hints.
- Live review against public Robinhood quotes + US/Eastern clock (DST-aware via new ET
  helpers in `util.rs`): SCHEDULED, UPCOMING, WAIT_TRIGGER, WAIT_PULLBACK, BELOW_ZONE,
  IN_ZONE, ENTRY_TRIGGERED, TARGET_1_HIT, TARGET_2_HIT, STOP_HIT, WINDOW_CLOSED, with
  IF FLAT / IF IN actions and distances to stop/targets.
- Persistence: owner-only `~/.investor-mcp/playbooks/{session_date}.json`, `.html` and
  `latest.html`; same-session reuse, `--refresh` rebuilds; weekends/after-close roll to
  the next weekday.
- Standalone HTML card view (`src/playbook_html.rs`, no CDN, print CSS, localStorage
  checklist, copy buttons) and local-only dashboard app (`src/dashboard.rs`,
  127.0.0.1:8787, `/`, `/api/playbook`, `/refresh`, `/health`).
- CLI: `playbook [--refresh] [--json] [--open]`, `review [--json]`,
  `dashboard [--port N] [--open] [--refresh]`.
- MCP: new tools `daily_playbook` (non-read-only local slate generator) and `play_review`
  (read-only); new resource `investor://seven-plays`; tool count 23 → 25; resources 3 → 4;
  updated server instructions and guide.
- `stock_analysis` adds `range_20d` (high/low) used by the trade plans.
- Tests: 61 unit + 8 integration (69 total) covering slot assignment, plan invariants,
  style classification, live status logic, ET/DST math, 7 Plays CLI/file/HTML output,
  MCP tools, dashboard HTTP routes and permissions.
- Version 0.2.0.

## 0.1.0 — 2026-12-26

Initial release.

- MCP stdio server (JSON-RPC 2.0; protocol 2025-06-18 / 2025-03-26 / 2024-11-05) with
  `tools/list`, `tools/call`, `resources/list`, `resources/read`, annotations and
  structured tool results.
- 23 tools:
  - Robinhood public data: quotes, instrument search, S&P 500 movers, OHLCV history,
    option expirations, official Trading MCP OAuth status probe.
  - Research: stock technical/fundamental snapshot and scanner (transparent 0–100
    heuristic edge score), StockTwits sentiment, Google News catalyst triage,
    market pulse, Black-Scholes-Merton options calculator with IV solve.
  - Portfolio: strategy backtester (next-open execution, fees), portfolio risk
    analysis (Sharpe/Sortino/VaR/CVaR/beta/risk contributions), position sizing/Kelly.
  - Prediction markets: Polymarket Gamma scan + CLOB order book; Kalshi event scan.
  - Local simulated paper trading: buy, sell, portfolio, history, reset.
- MCP resources: `investor://guide`, `investor://methodology`, `investor://robinhood`.
- CLI: `serve`, `tools`, `call`, `resources`, `resource`, `doctor`, `help`, `version`.
- Tests: 51 unit tests + 4 integration tests driving the real binary against a fake
  HTTP server covering every upstream endpoint; 2 upstream CI jobs (Ubuntu, macOS).
