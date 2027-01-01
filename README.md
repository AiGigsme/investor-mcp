# investor-mcp

**A local-first, research-first investing toolkit exposed as a Rust MCP server.**

`investor-mcp` turns any MCP-capable AI agent (Claude Code, Claude Desktop, Codex, Cursor, OpenCode, …) into a more disciplined investor's assistant, and it also works as a standalone local app:

- **Daily 7 Plays** — every trading day it builds **up to seven actionable stock/ETF swing-trade plans** (3 morning · 2 midday · 2 afternoon US/Eastern windows), each with an entry rule, stop, two targets, 1%-risk sizing, a day-by-day management plan and a **hard exit within 7 calendar days** — viewable in your browser, terminal, or through MCP. You do not need an MCP client to use it.
- **Optional AI research** — add keys for **Muse 1.1 (Meta)**, **xAI (Grok)**, **Perplexity** and/or **OpenCode Go (DeepSeek V4.1 Flash)** to have the models research the 7 plays (per-play verdicts, risks, catalysts, consensus, new strategy ideas) or ask them for a brand-new strategy. Keys are optional, stored owner-only, and never printed.
- **Research toolkit** — public market data, technical snapshots, options math, backtests, portfolio risk, prediction-market edge scanning, social sentiment, catalyst headline triage, and a **simulated paper-trading ledger**.

It never asks for brokerage credentials and its research/paper MCP tools never place orders. The local dashboard also includes an **approval-gated AI Stock Manager** for equity buys/sells through [Robinhood's official Trading MCP](https://robinhood.com/us/en/support/articles/onboarding-an-external-agent/) (`https://agent.robinhood.com/mcp/trading`): default OFF; with the separate **Require my approval** switch ON (default) every order needs your explicit approval here AND Robinhood human trade approval in the Robinhood app. Turning Require my approval OFF is a deliberate opt-in to autonomous operation.

> Not investment advice. Edge scores and conviction grades are heuristic screens, not probabilities. Plays are conditional and may never trigger. Backtests are simplified simulations. Trading involves risk of loss.

---

## Why this exists

Built from three starting points:

1. **A public catalog of free/open-source trading tools** ([chiefyai.xyz/premium-bots](https://chiefyai.xyz/premium-bots/)): engines, bots, backtesters, research utilities and data connectors — the useful categories were distilled here into MCP tools rather than a directory scrape.
2. **Poly Edge Scanner** ([polyedgescanner.com](https://polyedgescanner.com/)): its public scoring ideas for Polymarket/Kalshi mispricing detection, stock momentum/sentiment, catalysts, and paper portfolio inspired `polymarket_scan`, `kalshi_scan`, `polymarket_orderbook`, `stock_scanner`, `stocktwits_sentiment`, `catalyst_scan`, and the `paper_*` tools. The scores are transparent ports of those **heuristics** — not claims of alpha.
3. **Robinhood**: public, unauthenticated endpoints provide the ETF/stock data (quotes, instruments, movers, fundamentals, historicals, option expirations) with no login. For real orders, Robinhood's official Trading MCP handles OAuth and the separately funded Agentic/MCP account. `robinhood_trading_status` verifies that endpoint without authenticating.

---

## Quick start

```bash
cd ~/investor-mcp
cargo build --release

# The daily app (no MCP client needed):
./target/release/investor-mcp playbook --open       # 7 plays for today / next session → terminal + HTML cards
./target/release/investor-mcp daily-mover --open    # Daily Mover: same-session $1–4+ stock swings, exit 15:50 ET
./target/release/investor-mcp ride-sell --open      # Ride & Sell: pre-earnings 2–21 day run-up, sell before the release
./target/release/investor-mcp smalls --open        # Smalls: $1–$5 small-risk test plays, max $50 risk / $100, 24h cycle
./target/release/investor-mcp mind-move --open      # Mind Move: daily LLM/mind-map idea, reviewed for a 24h cycle
./target/release/investor-mcp core --open           # Core Strategies: multi-factor, risk parity/dual momentum, income + hedge overlay
./target/release/investor-mcp summary --open        # Strategy Summary: shadow performance of every generated play
./target/release/investor-mcp dashboard --open      # local app at http://127.0.0.1:8787/ (7 Plays, Daily Mover, Ride & Sell, Smalls, Mind Move, Core Strategies, Trade Intelligence, Dividend Bank, Summary, Robinhood)

# Optional AI models (Muse 1.1, xAI, Perplexity, OpenCode Go):
./target/release/investor-mcp models set-key perplexity   # paste key at hidden prompt (never printed)
./target/release/investor-mcp models test                 # verify connectivity
./target/release/investor-mcp research                    # models research the 7 plays + suggest a new strategy

# Data / Robinhood checks:
./target/release/investor-mcp doctor                # probe public data sources + official Robinhood MCP metadata
./target/release/investor-mcp call robinhood_quote '{"symbols":["AAPL","SPY"]}'
```

Optional install:

```bash
install -m 755 target/release/investor-mcp ~/.local/bin/investor-mcp
```

Requirements: Rust 1.80+ (edition 2021). Runtime network access to Robinhood/Polymarket/Kalshi/StockTwits/Google News public endpoints. No API keys.

---

## ★ Daily 7 Plays — seven moves to consider every trading day

**One new slate every trading day: 3 morning plays, 2 midday plays, 2 afternoon plays (US/Eastern), each designed to be managed and cashed out within 7 days.**

### How to open it

| Mode | Command | What you get |
|---|---|---|
| Terminal | `investor-mcp playbook` | The 7 plays grouped by Morning / Midday / Afternoon with entry, stop, T1/T2, exit date, live status & "Do now". |
| HTML cards | `investor-mcp playbook --open` | A polished standalone dashboard saved to `~/.investor-mcp/playbooks/{date}.html` (+ `latest.html`). |
| Local web app | `investor-mcp dashboard --open` | Live app on `http://127.0.0.1:8787/` with tabs for **7 Plays**, **Daily Mover**, **Ride & Sell**, **Smalls**, **Mind Move**, **Core Strategies** (multi-factor rotation, risk parity + dual momentum, income + hedge overlay), **Trade Intelligence** (Check a trade with ticker-only strategy scan, History, visual guidance), **Dividend Bank** (top 20 dividend accounts, payout calendar, DRIP snowball tracker, restrictions), **Strategy Summary** and **Robinhood** (AI Stock Manager switches + manual equity ticket + in-app OAuth/read-only tools), plus **↻ Live status**, **✦ Refresh plays**, **🔑 Models & keys** and **🦅 Connect Robinhood** header buttons. |
| MCP tool | `daily_playbook` / `play_review` | Same slate and live review inside Claude/Codex/any MCP client. |
| Fresh slate | `investor-mcp playbook --refresh` | Rebuild today's/next-session seven plays immediately. |

### The daily rhythm (US/Eastern)

| Window | Time (ET) | Plays | What the window is for |
|---|---|---|---|
| **Morning** | 09:30–11:00 | 3 | Opening-range confirmation, breakouts above the 20-day high, momentum continuation after a controlled dip |
| **Midday** | 11:00–14:00 | 2 | Lunch-session pullbacks into support, ETF trend entries at better prices |
| **Afternoon** | 14:00–15:45 | 2 | Stabilization / oversold bounces after the daily flush, late confirmation, occasional inverse-ETF hedge |

Every play is **conditional**: buy only inside its assigned window if the price is in the entry zone (or clears the breakout trigger). If the trigger does not happen by the end of that window, cancel the order and skip — never chase. You still get a fresh slate of 7 the next trading day.

### What each play card tells you

- **Symbol, asset type, style** — stock or ETF (index, sector, metals, bonds; inverse ETFs only for a single hedge slot when the regime is not risk-on). Styles: `BREAKOUT`, `TREND_CONTINUATION`, `PULLBACK`, `OVERSOLD_BOUNCE`, `ETF_TREND`, `ETF_OVERSOLD_BOUNCE`, `HEDGE`, plus fallback `TREND_WATCH` / `RANGE_REVERSION`.
- **Conviction 0–100** — the technical composite, used only for ordering. **Grade A/B/C** — from the review: B passes every key check with a setup that beat buying on any random day, A is also better than luck, C is everything else.
- **Entry rule** — a buy-limit zone (e.g., pullback into `$118.27–$119.37`) or a buy-stop trigger above the 20-day high, with confirmation and skip/invalidation instructions.
- **Stop-loss** — defined below the entry zone; distance shown in %.
- **Target 1 (1.5R) → sell 50%** and **Target 2 (2.5R) → runner**, with upside % and R multiples.
- **Position size** — whole shares for your account, inside both 1% risk and 25% of the account, plus the `paper_buy` command for the simulated ledger.
- **Day-by-day management plan** — Day 0 enter in window · Day 1 hold above stop / sell 50% at T1 and move stop to breakeven · Days 2–3 trail toward T2 · Days 4–5 tighten · **Days 6–7 hard time stop: exit any remainder by 15:30 ET on `exit_by` (exactly 7 calendar days after the session)**.
- **Live "Do now" action** — IF FLAT and IF IN branches for the current moment, based on live public Robinhood quotes and the ET clock. Statuses: `SCHEDULED`, `UPCOMING`, `WAIT_TRIGGER`, `WAIT_PULLBACK`, `BELOW_ZONE`, `IN_ZONE`, `ENTRY_TRIGGERED`, `TARGET_1_HIT`, `TARGET_2_HIT`, `STOP_HIT`, `WINDOW_CLOSED`.
- **Context** — StockTwits sentiment label/score/confidence and Google News catalyst tags/tone/headlines (best effort).

### How the slate is built

1. Universe = liquid core ETFs + the ~190-stock sector-spread swing universe (`SWING_UNIVERSE`, so it is not just famous big tech) + current Robinhood S&P 500 movers + StockTwits trending tickers (up to ~260 symbols, duplicate-free), all fetched from public Robinhood quotes and 1-year daily history. Stocks priced above `account × 25% ÷ 5 shares` are skipped, using the account size read from the signed-in agentic Robinhood MCP account, else a $10,000 example (override with `INVESTOR_ACCOUNT_SIZE`).
2. Each symbol gets the `stock_analysis` snapshot and is classified into its best qualifying setup; market regime (RISK_ON / CAUTIOUS / RISK_OFF) comes from SPY trends/RSI.
3. Selection prefers conviction, caps any one style at 3, caps ETFs (3 regular), allows at most one inverse-ETF hedge (and only outside RISK_ON); weaker fallback setups come last. Each candidate is then reviewed, and only those that pass fill the seven slots, so some may stay empty.
4. Slots are assigned 3/2/2 in conviction order (preferred window first, overflow into the next available window) so you always have moves across morning, midday and afternoon.
5. Each play gets ATR/support-based levels, sizing math, management plan and best-effort sentiment/catalyst enrichment. The slate is saved as owner-only JSON + HTML under `~/.investor-mcp/playbooks/`; the same session reuses the saved slate (live status updates each call) until you run `--refresh` or the next trading session arrives. Weekends/after 16:00 ET build the next trading day's slate; scheduled exchange holidays (for example New Year's Day) are skipped when choosing session dates.

### Make a move every day, cash out within 7 days

```text
Today (Day 0):   Act only in the play's window. If triggered/in-zone → enter. If not → skip; don't chase.
Day 1:           Hold above stop. At Target 1 sell 50%; raise stop on the remainder to breakeven.
Days 2–3:        Trail toward Target 2. Exit early on a close below SMA20 or fading momentum.
Days 4–5:        Tighten stop; quicker to take profits — no adding capital.
Days 6–7:        Hard exit: sell any remainder by 15:30 ET on exit_by, even if targets were missed.
```

### No MCP needed

`playbook` and `dashboard` work directly from the terminal. `dashboard` is a local-only (127.0.0.1) stdlib HTTP server with no Node/Python/cloud dependency; the saved HTML card view opens straight from disk. To have a fresh slate ready before the open you can schedule it with cron, e.g.:

```cron
0 8 * * 1-5 cd "$HOME/investor-mcp" && "$HOME/.local/bin/investor-mcp" playbook --refresh >/dev/null 2>&1
```

The rules and limitations are also available in MCP as resource `investor://seven-plays` and in `README`/`investor://methodology`.

---

## ★ More strategies: Daily Mover, Ride & Sell, Smalls, Mind Move and the Strategy Summary

Strategies share the same play schema (conditional entry, stop, target 1 = sell
50%, target 2 = runner, account-aware sizing example, management plan, hard exit,
Trade Intelligence `mind` verdict and account/volume `account_fit`) and the same
local app. Each has its own dashboard page and its own CLI/MCP entry point:

| Strategy | Page | CLI | MCP tool | What it does |
|---|---|---|---|---|
| **7 Plays** | `/` | `investor-mcp playbook` | `daily_playbook` / `play_review` | Seven multi-day stock/ETF swing plans, 3/2/2 ET windows, exit within 7 days. |
| **Daily Mover** | `/daily-mover` | `investor-mcp daily-mover` | `daily_mover_playbook` | Up to 7 **common stocks** with repeated $1–4+ daily swings, traded **same-session** (3 morning / 2 midday / 2 afternoon ET). **Hard exit by 15:50 ET — no overnight hold.** |
| **Ride & Sell** | `/ride-sell` | `investor-mcp ride-sell` | `ride_sell_playbook` | Up to 7 stocks **2–21 days before earnings** in a gradual, constructive pre-earnings climb. Ride into strength, sell 50% at T1, **exit the rest by 15:40 ET on `exit_by` — the last safe session before the release** (earnings day for after-close reports; previous weekday for before-open/unknown). Never hold through the announcement as part of the plan. |
| **Smalls** | `/smalls` | `investor-mcp smalls` | `smalls_playbook` | Up to 5 liquid **$1–$5 US common stocks** as small-risk test plays: dip-buy / breakout / range-bounce entries, **max $50 risk at the stop and max $100 position per play**, whole shares, **24-hour cycle** (exit remainder by 15:50 ET next session). |
| **Mind Move** | `/mind-move` | `investor-mcp mind-move` | `mind_move_playbook` | **1–3 daily ideas** for the 24-hour cycle: configured LLMs pick from the knowledge map + liquid universe (fallback: local rules + own-history mind map when no key answers), then Trade Intelligence reviews every pick. GO / ADJUST / NO_GO stay visible for reading; the AI Stock Manager only acts on GO. |
| **Trade Intelligence** | `/intelligence` | `investor-mcp check` / `investor-mcp ideas` | `trade_check` / `trade_ideas` / `trading_knowledge` | Rules + own-history replay + live news + blind AI review; wired automatically into the other strategies and available for manual checks/scans. **Enter a ticker alone (e.g. `R`) to see which strategies line up on it right now** — missing prices are built from live data and the trade mind takes a crack. |
| **Core Strategies** | `/core` | `investor-mcp core` | API `/api/core` | Three systematic ETF models: **Multi-Factor Rotation**, **Risk Parity + Dual Momentum**, and **Income & Hedge Overlay** — monthly rebalance, backtested vs SPY. |
| **Strategy Summary** | `/summary` | `investor-mcp summary` | `strategy_summary` | **Shadow performance of every generated play — even if you never took it.** |

### Daily Mover — same-day $1–4+ swings
- **Screening** (public Robinhood quotes + daily bars): common stocks only (no ETFs),
  price >= $5, 20-day average daily range >= $1.00, at least 7 of the last 20 sessions
  with a high-low range >= $1.00, 20-day average dollar volume >= $20M. Universe:
  `MOVER_UNIVERSE` plus top public Robinhood movers.
- **Styles**: `BREAKOUT_POP` (morning buy-stop above the prior high), `DIP_BUY`
  (midday buy-limit on a pullback into support), `RANGE_SCALP` (afternoon buy-limit in
  the lower part of the recent range). Stop ≈ 0.6–0.8 ATR below the zone; targets at
  1.5R (sell 50%) and 2.5R; sizing and price fit use the account size (auto from
  the connected agentic Robinhood MCP account, else the $10,000 example; $22 risk on a
  $2,200 account), and every play gets the Trade Intelligence rules/replay/AI review.
- Every play lists `mover_metrics` (average daily range, count of $1+ days, average
  dollar volume) and a day plan: enter only inside the window, 50% off at Target 1,
  remainder at Target 2 or the **15:50 ET hard exit** (`exit_by` = session date,
  `horizon_days` = 1).

### Ride & Sell — pre-earnings run-up, sell before the print
- **Earnings dates**: public Robinhood `/marketdata/earnings/?symbol=SYM` per symbol
  (future report dates, `am`/`pm` timing and `verified` flag; rows with an actual EPS
  are past reports). Window: 2–21 calendar days before the report.
- **Screening**: constructive trend (price above/near rising SMA20/SMA50), RSI 38–76,
  1-month momentum > −6%, 3-month > −12%, at least 4 of the last 10 closes up, edge or
  trend floor, price >= $5, 20-day dollar volume >= $20M. Stop ≈ 1.6 ATR below the
  entry zone; Target 1 at 1.5R (sell 50%), Target 2 at 2.5R, stop moves to breakeven
  after Target 1.
- **Exit before the event**: `exit_by` (`earnings.sell_by_session`) is the last safe
  session — **earnings-day 15:40 ET** for after-close (AMC) reports on a trading day,
  the **previous weekday** for before-open (BMO) or unknown timing. Every play carries
  an `earnings` block (date, timing, verified, days away, quarter/year, source, note)
  and the management plan includes the pre-event exit step. Earnings dates/times are
  estimates companies can move — verify with investor relations.

### Smalls — tiny-risk $1–$5 test plays (24-hour cycle)
- **Universe**: `SMALLS_UNIVERSE` (liquid sub-$5 names) plus Robinhood movers and
  StockTwits trending, filtered live to **$1.00–$5.00**, 20-day average dollar volume
  >= $1M, 20-day average daily range >= 2.5%, common stocks only (no ETFs/ETNs).
- **Screening/styles**: `DIP_BUY` (RSI 25–45 cool-off), `BREAKOUT_POP` (pressing the
  20-day high with volume/momentum), `RANGE_SCALP` (mid-range lower-band buy). Up to
  5 plays across the same morning/midday/afternoon ET windows.
- **Size caps**: whole shares are the smaller of **$50 max risk at the stop** and
  **$100 max position value** — the strategy deliberately ignores account size so the
  test stays tiny even on the $2,200 MCP account. `sizing_example` and `account_fit`
  both carry that share count (so the AI Stock Manager uses the same tiny size).
- **Exit**: **24-hour cycle** — buy-limit/buy-stop today, sell 50% at Target 1, exit
  any remainder by **15:50 ET on `exit_by`** (the next trading session, `horizon_days`
  = 2; one overnight). Every play gets the same Trade Intelligence mind review.

### Mind Move — a daily idea from the mind map & LLMs
- **AI first**: asks every configured provider (Muse 1.1, xAI, Perplexity, OpenCode
  Go) for 1–3 liquid US picks for a 24-hour cycle, grounded with the trading knowledge
  map, account size and max share price. Strict JSON parsing; provider errors and
  unusable symbols are recorded, never treated as instructions.
- **Never empty when it can help**: if no AI key answers or all AI picks are unusable,
  the local mind map (`orchestrator::find_ideas`: rules + replay on the stock's own
  history) fills in — and a final short liquid-ticker fallback keeps a daily idea to
  review. The slate records `mind.fallback_used`, provider results and the pick's
  source (`ai` / `mind_fallback`).
- **Plan + review**: entries/stops/targets are built from live public data (buy-limit
  zone, stop 1.5 ATR, targets 1.5R/2.5R, exit by 15:50 ET on `exit_by`, default next
  session for the 24-hour cycle). Every pick is judged by Trade Intelligence
  (`review_single_play`: rules + own-basis replay + live/blind AI when enabled).
  Unlike the other slates, picks stay visible with ADJUST/NO_GO verdicts so there is
  always an idea to read; the AI Stock Manager acts only on **GO**.
- Each play carries `pick` (`source`, `provider`, `model`, `why`,
  `hold_sessions_requested`). Saved under `strategies/mind_move/`.

### Core Strategies — systematic institutional-style ETF models

Dashboard `/core`, CLI `investor-mcp core [--json] [--open]`, API `GET /api/core`. Three transparent, long-only, monthly-rebalanced models built from public 5-year ETF daily bars, each backtested vs SPY with 5 bps modeled turnover cost:

- **Multi-Factor Rotation** — 11 broad/sector ETFs (SPY, QQQ, IWM, XLK, XLF, XLE, XLV, XLY, XLP, XLI, XLU). Composite score = 35% 6-month momentum + 25% 3-month momentum + 20% trend above 100-day SMA + 20% low-volatility rank. Requires positive 6m return and price above 100-day; holds top 3 inverse-vol weighted (single-asset cap 50%), else cash.
- **Risk Parity + Dual Momentum** — SPY, IWM, TLT, GLD, XLU. Keeps assets with positive absolute momentum and above 100-day trend, ranks by 6-month momentum, holds top 3 inverse-vol weighted (cap 50%), else cash.
- **Income & Hedge Overlay** — income candidates SCHD, JEPI, JEPQ, QYLD, XLP, XLV, XLU scored by low-vol rank, 6m momentum, shallow 1y drawdown and trend, with a penalty for Dividend Bank ROC-risk tendency. Top 2 inverse-vol in the income sleeve; risk-on: 65% income / 15% TLT / 10% GLD / 10% cash; risk-off: 40% / 35% / 20% / 5%. No options are traded.

Each model shows current allocation, factor/allocation tables, risk-on/off regime, CAGR/vol/Sharpe/max drawdown vs SPY, rebalances, turnover and method/limitations. Each card also has a **🚶 Walk Me Through It** button: a 5-step guided modal covering what it is, how it works, what it holds now, a “put it in play” calculator (enter an amount → target dollars, approximate whole shares, and **Prefill ticket →** links into the approval-gated Robinhood ticket at the last close; Preview/approve still required) and a monthly tracking/risks checklist. Results are cached for 5 minutes per user (`strategies/core_strategies/latest.json`, owner-only) so reloads are instant; if a live refresh fails, the last good snapshot is served with a stale-cache note. Each card has an **ⓘ info button** that opens a guide modal explaining **What it is**, **How it works**, **How to use it**, and **Risks & limitations**. Data gaps are reported rather than hidden. These are retail-accessible research models **in the spirit of** institutional factor, risk-parity and hedged-income approaches — not JPMorgan proprietary products, not forecasts, no taxes/dividends/fund fees, and no orders are placed.

### Dividend Bank — top 20 dividend accounts, payout calendar & DRIP snowball tracker
New dashboard tab **`/dividends`** (no orders; research/tracker only):
- **Top 20 dividend accounts** curated for US brokerage/IRA investors: broad dividend ETFs (SCHD, VYM, VIG, DGRO, NOBL, HDV, SDY, FDVV, SPHD), monthly options-income ETFs (JEPI, **JEPQ**, DIVO, QYLD with caution), monthly REITs/BDC (O, STAG, MAIN) and defensive dividend stocks (ABBV, JNJ, KO, PG). Live trailing 12-month distributions, trailing yield and **income per $1,000** come from public Yahoo Finance chart dividend events (`INVESTOR_YAHOO_BASE`, default `https://query1.finance.yahoo.com`); share price is only a reference for converting dollars to yield — the tracker works in **dollars invested**, not share-price targets.
- **Tracker**: enter holdings per account as **either exact shares owned (preferred) or dollars invested**, using the unit selector on each manual card (`POST /api/dividends/holdings` accepts `shares` or `amount`); owner-only state in `~/.investor-mcp/dividend_bank.json` (0600). **Each held card shows shares now and an automatic DRIP snowball projection** (monthly average share growth, shares after 12 months, monthly/annual dividends now, year-1 annual dividends, and 6/12/24-month values/cash if DRIP is off) alongside the bank-level 6/12/24-month projection. **Robinhood positions in the top 20 are prefilled automatically** (read-only Robinhood MCP `get_equity_positions`, market value) and override manual entries for those tickers (manual edits to synced tickers are refused; click **↻ Refresh dividends** to re-sync after trades). Accounts not held in Robinhood can still be entered manually. If a public feed skips calendar months, the estimate annualizes the most recent regular payments by cadence (`estimate_basis` says which was used). Shows total invested, projected annual dividends, average monthly income, each holding's yield/income/payout months, a 12-month **payout calendar normalized to the forward payout schedule** (monthly payers all 12 months; quarterly payers their latest quarter months — no year-end double-ex-date spike), and a **6 / 12 / 24-month DRIP snowball projection** (constant price/yield, monthly reinvestment, optional monthly contribution split pro-rata; if DRIP is off, distributions collect as cash).
- **Starter simulator**: choose a one-time amount (default $3,000), monthly contribution, DRIP on/off and check any of the top 20 accounts; it splits equally, fractional shares assumed, and returns starting income + 6/12/24-month projections **without changing saved holdings**.
- **ROC & lifecycle health per card**: each card shows an **ROC risk** tendency (Low / Moderate–High / High by fund type) plus a **lifecycle health** estimate — green **Healthy**, amber **Watch**, red **Caution** with a 0–100 score — computed from trailing yield vs estimated 1-year total return and 1/3/5-year price trend. It also shows estimated ROC/erosion % of the trailing distribution, 1y total-return estimate and 1y/3y/5y price change. Clearly labelled as an estimate, not official tax ROC (check 19a/1099-DIV).
- **Payout, selling & tax rules** (global + per-account): own before ex-dividend date; ex-date price drop ≈ distribution; T+1 settlement; payable-date lag; selling after ex-date keeps a declared dividend, before cancels it; qualified-dividend 60-day holding window; wash-sale 30-day rule; return of capital for options/REIT/BDC distributions; DRIP/fractional/broker limits; IRA tax-deferral/early-withdrawal rules; no lockups for these listed accounts; not FDIC/NCUA insured.
- **API**: `GET /api/dividends` (includes `robinhood` sync block), `POST /api/dividends/holdings` `{ticker, amount}`, `POST /api/dividends/settings` `{monthly_contribution, drip}`, `POST /api/dividends/simulate` `{amount, tickers, monthly_contribution, drip}`. No secrets/tokens; all local except public dividend/quote lookup and read-only Robinhood MCP positions when signed in.
- **Dashboard activity indicator**: navigating to slow pages (Strategy Summary, strategy slates, Dividend Bank, Robinhood, Trade Intelligence) or refreshing shows an animated loading overlay (spinner + pulsing bars + message + progress bar) so it is clear the app is working while data/slates generate. `↻ Live status` on Summary and `✦ Refresh plays` also show it.

### Shadow performance — every play is tracked, whether you take it or not
- Every generated slate appends each play to `~/.investor-mcp/strategies/<id>/ledger.jsonl`
  (owner-only 0600, deduplicated by `session_date|play_id`, so reloads/refreshes never
  double-count). This runs for 7 Plays, Daily Mover, Ride & Sell, Smalls and Mind Move.
- The evaluator uses public daily bars: entry only on/after the session date (limit zone
  or breakout trigger; gap through the zone fills at the open), **conservative
  stop-first** if stop and target both touch on the same day, 50% at Target 1 with the
  stop moved to breakeven on the remainder, remainder at Target 2 or the `exit_by`
  close. No fees, slippage, taxes or dividends.
- Statuses: `PENDING` (future session), `NO_ENTRY`, `OPEN`, `CLOSED_TARGET_1`,
  `CLOSED_TARGET_2`, `CLOSED_STOP`, `CLOSED_TIME_EXIT` (etc.). Pending and no-entry are
  excluded from win rate/R; open is excluded from closed metrics.
- Per-strategy and overall metrics in CLI `summary`, MCP `strategy_summary`, dashboard
  `/summary` + `/api/summary`, and a shadow-performance panel on each strategy page:
  plays tracked, trigger rate, entered/closed/open, win rate, avg/total R, avg win/loss
  R, profit factor, best/worst R, and a hypothetical account % / $ on $10k at **1% risk
  per play**. Static pages save under `~/.investor-mcp/strategies/<id>/YYYY-MM-DD.html`
  (+ `latest.html`) and `~/.investor-mcp/strategies/summary.html`.
- Files: `strategies/<id>/<date>.json`, `<date>.html`, `latest.html`, `ledger.jsonl`;
  `strategies/summary.html`; Dividend Bank state `dividend_bank.json`. Dashboard routes:
  `/daily-mover`, `/ride-sell`, `/smalls`, `/mind-move`, `/dividends`, `/summary`,
  `/api/daily-mover`, `/api/ride-sell`, `/api/smalls`, `/api/mind-move`, `/api/dividends`,
  `/api/summary`; `/` remains the 7 Plays page and all pages are linked from the top nav.
- **These are research plans and hypothetical shadow results, not investment advice
  and not your fills. Without the dashboard AI Stock Manager switched ON, no real orders are ever placed; with it ON, equity orders are approval-gated as described below (or autonomous only after a separate explicit opt-in).**

---

## Optional AI research: Muse 1.1, xAI, Perplexity, OpenCode Go

The 7 Plays, review, dashboard and paper trading need **no AI keys**. When you want model
research on the seven plays or want to ask a model for a new strategy, add any of these:

| Provider id | Model (default) | API base | Key env vars (first match) | Web research |
|---|---|---|---|---|
| `muse` | `muse-ember-1.1` (Muse 1.1 / Meta Model API) | `https://api.meta.ai/v1` | `MUSE_API_KEY`, `MODEL_API_KEY`, `META_API_KEY` | model knowledge only |
| `xai` | `grok-4.20-0309-reasoning` (xAI Grok) | `https://api.x.ai/v1` | `XAI_API_KEY`, `GROK_API_KEY` | model knowledge only — xAI's legacy `search_parameters` Live Search is deprecated (HTTP 410) and not sent |
| `perplexity` | `fast` (Agent API effort level) | `https://api.perplexity.ai` | `PERPLEXITY_API_KEY` | built-in live web search + citations |
| `opencode` | `deepseek-v4.1-flash` (DeepSeek V4.1 Flash via OpenCode Go) | `https://opencode.ai/inference/go/openai/v1` | `OPENCODE_API_KEY`, `OPENCODE_GO_API_KEY` | model knowledge only — OpenAI-compatible chat that sends the required `x-opencode-session` header and identifies as `investor-mcp`. Get a personal or service-account API key from the OpenCode Console. OpenCode Go is intended for coding-agent traffic — check its terms before using it for market research |

Aliases accepted: `meta` / `meta-ai` / `muse 1.1` → `muse`; `grok` → `xai`; `pplx` / `sonar` → `perplexity`; `opencode` / `opencode-go` → `opencode`.

### Add your key once — right inside the app (or CLI)

**Header status dots:** the dashboard buttons show a colored dot — **green** = all live/connected, **yellow** = partial / some issue, **red** = not connected/unavailable (hover for the reason). **Live status** reflects whether all slate plays have live prices; **Robinhood** switches from `Connect Robinhood` (red) to `Robinhood · Connected` (green) with yellow for sign-in pending / token refresh / endpoint issue; **Models & keys** shows `(4/4 ready)` green, some ready yellow, `(0/4 ready)` red, and after **Test all connections** shows live results `(N/4 live)`.

**In the dashboard:** run `investor-mcp dashboard --open`, click **🔑 Models & keys** (it opens automatically when no key is set yet). Each provider has its **own clearly labelled row** — **Muse 1.1 (Meta)** = `muse`, **xAI (Grok)** = `xai`, **Perplexity** = `perplexity`, **OpenCode Go** = `opencode` — with its own password field, key-format hint, **Save key**, **Test**, **Test all connections**, **Save model** and **Remove saved** buttons. The modal only reports "Configured · saved on this computer" / "Configured · env:NAME" / "Needs key"; saved keys are never shown again. Saving a key refreshes that row's status; testing shows `✓ Connected — model replied 'OK' in N ms` or the exact failure.

**CLI equivalent** (labelled hidden prompt; never printed):

```bash
investor-mcp models set-key perplexity      # prompt names the provider, model and key format
investor-mcp models set-key opencode        # OpenCode Go key; default model deepseek-v4.1-flash
investor-mcp models set-key xai
investor-mcp models set-key muse
investor-mcp models                         # [ready]/[needs key], effective model/base, key source
investor-mcp models test                    # tiny live call to every configured provider
investor-mcp models test xai perplexity     # or specific ones
```

- **No more mixed-up keys:** an obvious prefix mismatch is rejected before saving, with a message saying which row/command to use — `pplx-...` is a Perplexity key, `xai-...` is an xAI key (so a `pplx-` key in the xAI or Muse row, or an `xai-` key in the Perplexity or Muse row, is refused with guidance). If two saved keys ever look swapped, run `investor-mcp models test` to see which provider fails, then re-save each in its labelled row.
- Keys are stored owner-only (`0600`) in `~/.investor-mcp/secrets.json` (override home with `INVESTOR_MCP_HOME`) or read from environment variables (env wins). They are **never** printed, logged or returned through MCP. Scripts can pipe: `printf '%s' "$PERPLEXITY_API_KEY" | investor-mcp models set-key perplexity --stdin`.
- Override a model with `investor-mcp models set-model xai grok-4-latest` (or env `INVESTOR_XAI_MODEL`, `INVESTOR_PERPLEXITY_MODEL`, `INVESTOR_MUSE_MODEL`). Override an API base with `investor-mcp models set-base ...` (or `INVESTOR_XAI_BASE`, `INVESTOR_PERPLEXITY_BASE`, `INVESTOR_MUSE_BASE`). Defaults live in `~/.investor-mcp/models.json`; remove a stored key with `investor-mcp models remove-key xai`.
- Request timeout: `INVESTOR_LLM_TIMEOUT` seconds (default 120). Slow/failed providers are reported individually and do not block the others.

### Research the 7 plays with AI

```bash
investor-mcp research                                # all configured models; cached per slate
investor-mcp research --models xai,perplexity       # choose providers
investor-mcp research --refresh --no-web --json     # force fresh answers / disable web search
```

Or click **✦ AI research** in the dashboard (`POST /research`), or use MCP `research_playbook`.

Each model receives the compact facts for all seven plays (levels, factors, sentiment,
catalysts) and is asked to return JSON with a per-play **verdict** (`CONFIRM` / `CAUTION` /
`AVOID`), confidence 0–100, summary, risks, catalysts/news, an overall read, and **one new
strategy idea**. Results are merged and saved to:

- `~/.investor-mcp/playbooks/{date}.research.json` + `.md` (owner-only)
- rendered into the HTML cards: an **AI research panel** (per-model overall, new strategy idea, citations) and an **AI research block inside every play card** (per-model verdicts, risks, catalysts, plus **consensus**; ties break toward the more cautious verdict: `AVOID > CAUTION > CONFIRM`).
- Re-running without `--refresh` reuses the cached research for the same slate; rebuilding the slate (`playbook --refresh`) invalidates it automatically.

### Ask a question or ask for a new strategy

```bash
investor-mcp ask "What earnings or news risks hit today's 7 plays?"
investor-mcp ask "Compare GNRC and AMZN setups" --models xai,perplexity --no-web
investor-mcp strategy "A gap-and-go momentum strategy for the first 7 days"
investor-mcp strategy --models muse,xai         # fresh proposal that complements today's slate
```

- `ask` includes the saved slate + market regime as grounding context by default (`--no-context` turns it off; `--no-web` disables web search). Perplexity returns live web citations by default; xAI, Muse and OpenCode Go answer from model knowledge (xAI's legacy Live Search is deprecated), so treat their claims as leads to verify. Saved to `~/.investor-mcp/research/ask-<timestamp>.json/.md`.
- `strategy` asks for **ONE concrete, testable 1–7 day swing strategy** with edge hypothesis, universe/filters, entry trigger + US/Eastern timing window, stop/risk, targets and 7-day exit, sizing, invalidation and rules/pseudocode; it sees today's slate so proposals complement it rather than repeat it. Saved to `~/.investor-mcp/research/strategy-<timestamp>.json/.md`.
- MCP equivalents (read-only, unsaved): `ask_models {prompt, models?, web?, include_playbook_context?}` and `model_strategy {idea?, models?, web?}`; `list_models` reports configured providers without keys; `research_playbook {models?, refresh?, web?}` runs and saves research + re-renders HTML.

> **Honesty:** AI outputs can be wrong, stale, biased or hallucinate news, prices, earnings dates or citations. Treat them as research leads to verify — not facts and not investment advice. Requests send only the selected public slate facts and your prompt to the chosen provider; keys travel only in the Authorization header to that provider.

---

## Connect an MCP client

The default mode (no arguments) is a newline-delimited **JSON-RPC 2.0 MCP server over stdio**, implementing `initialize`, `ping`, `tools/list`, `tools/call`, `resources/list`, `resources/read` and notifications. Protocol versions supported: `2025-06-18` (default), `2025-03-26`, `2024-11-05`.

### Claude Code

```bash
claude mcp add investor -- /absolute/path/to/investor-mcp/target/release/investor-mcp serve
```

### Claude Desktop

Settings → Connectors / Developer → add a stdio MCP server:

```json
{
  "mcpServers": {
    "investor": {
      "command": "/absolute/path/to/investor-mcp/target/release/investor-mcp",
      "args": ["serve"]
    }
  }
}
```

### Codex / other clients

Add a stdio server whose command is `/absolute/path/to/investor-mcp` with args `["serve"]`. For Codex CLI, for example:

```bash
codex mcp add investor -- /absolute/path/to/investor-mcp/target/release/investor-mcp serve
```

### Pair with Robinhood's official Trading MCP (real orders)

```bash
claude mcp add robinhood-trading --transport http https://agent.robinhood.com/mcp/trading
```

Then complete Robinhood's OAuth sign-in in the client. Keep trade approvals enabled; the agent can only trade in the separately funded Agentic/MCP account. Run `robinhood_trading_status` from `investor-mcp` (or CLI `investor-mcp call robinhood_trading_status '{}'`) to confirm the endpoint/OAuth metadata are reachable before signing in.

**Robinhood investing screen (`/robinhood`):** the **Robinhood** tab in the dashboard
shows your connection/status chips and, once signed in, your **accounts & balances**
(portfolio value, cash, buying power, masked account numbers, agentic/MCP badges),
trade-approval state and pending approvals, **open equity positions** with live MCP
quotes and unrealized P&L, and two side-by-side coverage cards: **what the Robinhood
MCP manages** (every discovered tool grouped into categories with read-only vs
trading/write counts — read-only runnable in-app; equity review/place/cancel is approval-gated in the trading panel; other write tools listed but refused) and
**what is NOT managed by the MCP** (local 7 Plays / Daily Mover / Ride & Sell / Smalls / Mind Move,
shadow performance, paper book, AI research, autonomous/unattended trading decisions,
approval-setting changes, deposits/withdrawals/tax documents, public data feeds). A
searchable tool catalog lets you inspect and run any read-only tool right there with a
JSON arguments box; equity review/place/cancel tools say "approval-gated in panel" and
all other write tools say "refused here" with a refusal note. An **ⓘ What are these
tools?** info button on the coverage card explains that the listed names are MCP tool
names, not buttons; read-only tools run only from the catalog below. Powered by
`GET /api/robinhood/overview` (read-only calls only; tokens never included).

### AI Stock Manager — two switches, real orders only with approval
On `/robinhood` the **AI stock manager & orders** panel has two switches (saved owner-only in `~/.investor-mcp/trading_state.json`):
- **AI Stock Manager ON/OFF** (default **OFF**). While the dashboard is open (or when you click **Run manager check now**), the manager first manages exits for its existing plans, then checks saved slates for **grade A/B, LONG** plays whose Trade Intelligence verdict is **GO**, inside the play's morning/midday/afternoon ET entry window on a trading day. Entries use a limit in the entry zone; `STOP_BREAKOUT` plays wait for a live quote at/above the trigger inside the zone (never a resting limit below the trigger) and refuse to chase above the zone. Candidates are deduped by `session|symbol` across all strategies and skip symbols already held or pending, so refreshing/re-ranking slates cannot re-buy the same stock or skip a new one. Only regular-hours limit/market equity orders are enabled.
- **Risk limits (manager)**: reads your real Robinhood agentic account; if the balance or positions cannot be read it **refuses to trade** (no example $10k sizing). Caps each entry at **1% risk per trade**, **10% of account per position**, **20% of account in new buys per ET day across all strategies**, actual buying power, max **5 open manager positions**, and the play's own suggested whole-share count (minimum of all). Daily committed budget and the exact limits are shown in the panel; turning the manager OFF also best-effort cancels its open tracked orders.
- **Managed exits**: each submitted manager entry gets a plan shown in the panel: **stop-loss** market exit, **target 1** sells half at a limit and moves the stop to breakeven, **target 2** sells the remainder, and a **timed exit by 15:45 ET on `exit_by`**. Exits follow the same approval switch (queued as exit proposals when Require my approval is ON; auto-submitted when OFF), only sell shares actually held, and never run while the manager is OFF. Pending exit proposals expire after 15 minutes; declined exit rules are not re-proposed for the same signature that day.
- **Require my approval ON/OFF** (default **ON**). When ON, manager proposals (entries and exits) wait in the panel for your **Approve & submit** or **Decline** click, and `place_equity_order` also refuses unless Robinhood's `human_must_approve_trades` setting is ON for your agentic/MCP account — so the order waits for your approval in the Robinhood app too. Proposals expire at the end of their entry window / session; stale approvals are refused. When OFF (a separate opt-in requiring the manager switch OFF first and typed `ALLOW_UNATTENDED` confirmation), the manager may submit orders without asking you in the app; if Robinhood human approval is also OFF, those orders can execute immediately. The panel shows when that autonomous mode is active and warns in red.
- **Trade this play →**: every dashboard strategy card (7 Plays, Daily Mover, Ride & Sell, Smalls, Mind Move) links to `/robinhood?trade=1...` and pins a focused prefilled order-ticket panel at the top of the Robinhood page (with the manual ticket also reachable lower), pre-filled with the play's symbol, side, limit, suggested whole-share quantity, stop and targets and matching card-risk banner. The button is color-coded by card risk — green for grade A + GO, amber/yellow for caution (grade B, ADJUST/CAUTION or missing verdict), red for warning (grade C, NO_GO or AVOID) — with a plain-language note, but always remains clickable for manual prefill. Breakout plays prefill the zone cap and keep **Place order — I approve** locked after preview unless the quote is at/above the trigger inside the zone; nothing is placed from the card itself. Static saved HTML pages omit the button.
- **Per-play AI check (strategy cards):** inside **Risk notes, catalysts & sentiment**, each dashboard play card now shows **Nothing here yet** when no sentiment/catalyst scan exists (or labels an existing scan as pre-generated/possibly outdated) plus a **🤖 Ask AI models to check / Check latest with AI models** button. It calls `POST /api/play-ai-check` with symbol/strategy/session/play id; the server loads the saved plan and asks all configured AI providers for fresh catalysts, earnings/date confirmations, news, analyst actions, sentiment and risks with sources. Answers, sources, model errors and timestamp appear in that panel. Research only, no orders; AI output can be stale or wrong.
- **Manual equity order ticket**: symbol, Buy/Sell, Market/Limit, quantity, limit price, time in force (`gfd`/`gtc`). **Preview order** calls `review_equity_order` (simulation; no order placed), shows a readable preview card with order tiles, quote (last/bid/ask/prev close plus required market-data disclosure), limit-vs-market distance, humanized broker alerts (e.g. not-enough-buying-power with estimated deposit), Robinhood approval requirement, and collapsible raw JSON; it returns a stable `ref_id`. **Place order — I approve** requires the manager switch ON and confirmation; with Require my approval ON it also requires Robinhood human approval ON. The UI reuses the preview `ref_id`; if placement times out the app reports **UNKNOWN** (may have been accepted), never "not placed", and refuses a new `ref_id` for the same ticket for 24h to avoid a duplicate order. **Cancel open equity order** uses `cancel_equity_order` with confirmation and is allowed even while the AI Stock Manager is OFF.
- **Safety**: all state writes are mutex-serialized with a `control_epoch` so turning OFF/approval changes aborts an in-flight tick and OFF cannot be resurrected; overlapping manager ticks are skipped. Dashboard requests validate loopback `Host`, reject cross-origin `Origin`/`Sec-Fetch-Site` and non-JSON POSTs (CSRF/DNS-rebinding protection), and each request runs on its own thread so a long refresh never blocks the OFF switch. The manager never trades while its switch is OFF; options/crypto orders, watchlist/alert/scan edits and all other write MCP tools stay refused. Every placement/cancel and unknown outcome is appended owner-only to `~/.investor-mcp/trading_log.jsonl` (no OAuth tokens; account number masked in responses). Endpoints: `GET /api/trading/status`, `POST /api/trading/toggle`, `POST /api/trading/approval`, `POST /api/trading/preview`, `POST /api/trading/place`, `POST /api/trading/cancel`, `POST /api/trading/manager/tick`, `POST /api/trading/proposals/approve`, `POST /api/trading/proposals/decline`.

**Connect Robinhood inside the app (no Claude Code needed):** click **🦅 Connect Robinhood** on the 7 Plays, Daily Mover or Ride & Sell page and press **Sign in with Robinhood**. The app performs Robinhood's OAuth 2.1 + PKCE flow itself: it registers a local client, opens Robinhood's OAuth page in your browser, waits on a `127.0.0.1` loopback callback, exchanges the code for tokens, stores them owner-only (0600) in `~/.investor-mcp/site_tokens.json`, refreshes them automatically, and lists the official MCP tools (`POST /api/robinhood/connect`, `GET /api/robinhood`, `POST /api/robinhood/logout`). You can run the **read-only** tools (accounts, positions, orders, quotes) right in the panel via `POST /api/robinhood/call`. Trading/write tools are split: **equity review/place/cancel** (`review_equity_order`, `place_equity_order`, `cancel_equity_order`) are reachable **only** through the approval-gated trading panel described below; all other write tools remain refused before any network request. investor-mcp never sees your Robinhood password, and token values are never printed, logged or returned by any API or page. The panel also shows the endpoint probe (reachability, HTTP 401 OAuth challenge, metadata) and keeps optional copyable commands/JSON for using the same server in Claude Code/Desktop or another MCP client.

### MCP resources

- `investor://guide` — overview, 7 Plays workflows, AI research, data sources, honesty rules, local state.
- `investor://seven-plays` — the full daily 7 Plays spec: ET windows, entry/stop/targets, 7-day exit, live statuses, dashboard.
- `investor://strategies` — Daily Mover, Ride & Sell, Smalls and Mind Move rules/eligibility/exit timing, strategy summary, shadow-performance ledger and summary metrics.
- `investor://models` — optional AI providers (Muse 1.1, xAI, Perplexity, OpenCode Go): keys, research the 7, ask, new strategy, caching, privacy.
- `investor://methodology` — exact scoring and model formulas.
- `investor://robinhood` — public data vs official Trading MCP setup and safety, including the dashboard's **🦅 Connect Robinhood** panel/API.

---

## Trade Intelligence: wired into every slate (and still available to check a trade)

```bash
investor-mcp check "R"                                  # ticker only: which strategies line up now?
investor-mcp check "buy 50 AAPL at 190, sell at 192.50, stop 188.75" --account 10000
investor-mcp ideas --min 1 --max 3 --hold 2 --account 10000
investor-mcp knowledge --open
investor-mcp dashboard --open      # then choose Trade Intelligence
```

**A ticker alone works.** Type just a symbol (e.g. `R`, `F`, `NVDA`) in **Check a trade** — or run `investor-mcp check "R"` / MCP `trade_check` with a ticker and no prices — and it scans every knowledge-map strategy's conditions and own-history replay for that stock, lists any saved 7 Plays / Daily Mover / Ride & Sell / Smalls / Mind Move plays mentioning it, builds a candidate plan from live price/ATR (best active strategy, else a neutral 1.5-ATR stop / 1.5R target test plan), runs rules + replay, and lets the AI trade mind (Perplexity live research + blind second opinions) take a crack at it. If you do enter a buy price, sell price and stop, those are processed as your specific trade instead; partial missing details no longer block a ticker-only ask.

**History button:** every completed check (ticker scan or full trade) is saved locally owner-only in `~/.investor-mcp/trade_check_history.json` (0600, newest 50; no API keys/tokens stored). Click **History** on `/intelligence` to list past runs and reopen any of them for review — it re-renders the saved strategies, plan, checks, live research and blind second opinions from disk, with **no new AI calls and no network request**.

**Visual guidance:** each result opens with a colored verdict block — green ✓ **GO** (lines up), amber ! **ADJUST** (caution — not a green light), red ✗ **NO_GO** (not right for this strategy) — plus a rules-score bar. Next to it the **AI panel** lists each provider (Perplexity live news + Muse / xAI / OpenCode blind reviews) as its own colored tile with **✓ CONFIRM**, **! CAUTION**, **✗ AVOID** or **– not checked/off**. On a ticker scan, every strategy gets a colored block with its status (**✓ LINES UP**, **! CAUTION — conditions live, history not confirmed**, **✗ NO — not right for this strategy**, or a grey block with red **✗ NOT LIVE NOW — does not line up**) and a score bar; the knowledge-map strategy nodes are colored green/amber/red to match.

**It is not a separate checklist you have to remember to open.** Every generated **7 Plays**, **Daily Mover**, **Ride & Sell** and **Smalls** candidate is automatically run through the same Trade Intelligence pipeline before it is shown; **Mind Move** picks get the same review and stay visible even when ADJUST/NO_GO so there is always an idea to read (the AI Stock Manager only acts on GO):

- the knowledge map rules are scored (block/warn/required checks; missing required data is never a pass),
- the exact plan is replayed on the stock's own daily bars after costs, **only on past days when that strategy's rules would have picked the same setup**, with ambiguous days counted as losses. It exits fully at target 1, a simplification of the 50/50 plan. Ride & Sell tests the run-up pattern, not earnings timing,
- for candidates that pass those free checks, Perplexity checks events inside the holding window and Muse + Grok (+ OpenCode Go when its key is saved) review the numbers blind (ticker hidden) — AI can only lower a verdict, never raise it,
- candidates that lost money, have no matching history, are vetoed or could not be checked are replaced by the next one (up to 40 checked). **Slots stay empty when nothing earns them.** The page lists every rejection and why,
- sizing and the price-fit filter use the account size automatically read (read-only) from your signed-in agentic Robinhood MCP account, falling back to the $10,000 worked example. Override with `INVESTOR_ACCOUNT_SIZE=<dollars>` or `INVESTOR_MAX_PRICE=<dollars>`; turn the automatic filter off with `INVESTOR_TRADE_MIND=off`, or only its paid AI calls with `INVESTOR_TRADE_MIND_AI=0`.

How an answer is made:

1. **Rules.** Every scored node in `knowledge/trading_map.json` is tested. A failed `block` rule
   means NO_GO, a failed `warn` rule means ADJUST, and missing required data is never a pass.
2. **History.** The plan is replayed on up to five years of the stock's daily bars, scaled by
   volatility, after costs. If a stop and target fall on the same day, it counts as a stop.
   The bar for "supportive" rises with the number of ideas tested.
3. **Live research.** Perplexity looks for events inside the holding window. It can lower a
   rating, never raise one, and cannot change a price or size. Use `--no-ai` to skip it.

4. **Blind second opinions.** If Muse or Grok keys are saved, they review the numbers without
   the ticker, because language models favor famous technology names. They only change a rating
   when both say AVOID.

Ideas come from about 190 stocks across sectors. With `--account`, stocks too expensive to buy
five shares of within 25% of the account are skipped; `--max-price` overrides that.

Limits: daily bars cannot show the order of moves inside a day, today's stock list creates
survivorship bias, and a good replay does not predict the next trade.

Switches and sizing overrides for the automatic mind: `INVESTOR_TRADE_MIND=off` (skip
automatic review and show raw slates), `INVESTOR_TRADE_MIND_AI=0` (keep rules + replay,
skip paid Perplexity/Muse/Grok/OpenCode calls), `INVESTOR_ACCOUNT_SIZE=2000` (force the account
size instead of auto-reading the agentic Robinhood MCP account / $10,000 example) and
`INVESTOR_MAX_PRICE=100` (override the share-price fit cap).

### Add your own knowledge

Put a JSON file in `~/.investor-mcp/knowledge/`. Reusing a built-in `id` replaces that node.

```json
{
  "nodes": [{
    "id": "my-calm-stocks", "branch": "risk", "label": "Skip wild stocks",
    "basis": "practitioner", "claim": "Avoid stocks that move over 6% a day.",
    "rule": {"fact": "atr_pct", "op": "<=", "value": 6, "severity": "warn", "weight": 2,
             "pass": "Moves {atr_pct}% a day.", "fail": "Moves {atr_pct}% a day, too wild."}
  }],
  "disable": ["volume"]
}
```

Fact names are listed in `src/knowledge.rs`. Strategies use the same condition format.

---

## Tool catalog (37 tools)

| Tool | What it does |
|---|---|
| `trade_check` | Every successful run is saved to local check history (reopen from the dashboard **History** button without calling AI again). Judge a trade or scan a ticker: pass a ticker alone (`text: "R"` or `symbol` with no prices) to list which knowledge-map strategies line up on it right now, saved slate plays mentioning it, and a live-data candidate plan judged by rules, own-history replay and the AI trade mind; or pass entry/target/stop to check your specific plan and get GO/ADJUST/NO_GO plus a better-tested version. |
| `trade_ideas` | Finds live setups that fit a dollar move and made money when replayed. |
| `trading_knowledge` | The sourced knowledge map and strategies. |
| `robinhood_quote` | Public Robinhood quotes (last/bid/ask/previous close/change %) for 1–20 US-listed stock/ETF tickers. |
| `robinhood_instrument` | Instrument metadata lookup by ticker or name (exchange, tradeability, fractional support, list date, chain id). |
| `robinhood_movers` | Current S&P 500 top gainers/losers. |
| `robinhood_history` | Daily/weekly/monthly OHLCV bars (regular hours) with a most-recent-`limit` tail. |
| `robinhood_option_expirations` | Option expiration dates + chain metadata (no public option quotes without login). |
| `robinhood_trading_status` | Probes the official Robinhood Trading MCP: reachability, 401 challenge, OAuth protected-resource and authorization-server metadata, connect examples. |
| `stock_analysis` | One-ticker snapshot: quote, fundamentals, SMA 20/50/200, EMA, RSI 14, MACD, Bollinger, ATR, volatility, momentum, 52-week range, volume ratio, events, heuristic edge score + signal + setup. |
| `stock_scanner` | Scans up to 20 tickers or current movers / default liquid watchlist and ranks by the heuristic edge score. |
| `options_calculator` | European Black-Scholes-Merton price, intrinsic/time value, breakeven, delta, gamma, theta/day, vega per 1% vol, rho per 1% rate; optional implied-volatility solve from a market premium. |
| `backtest` | Long-only daily backtests on Robinhood historicals: `sma_cross`, `rsi_mean_reversion`, `momentum`, `buy_and_hold`; next-open execution, per-side fees, CAGR, Sharpe, max drawdown, win rate, profit factor, trades. |
| `risk_analysis` | Portfolio risk from aligned daily returns: annualized return/vol, Sharpe, Sortino, max drawdown, historical/parametric VaR & CVaR, beta/correlation vs benchmark, risk contributions, correlation matrix, HHI. Uses paper positions if `symbols` omitted. |
| `position_size` | Risk-based share sizing from account size, entry, stop or ATR stop, risk %, optional target (R:R), optional Kelly fractions. |
| `polymarket_scan` | Pages active Polymarket markets (Gamma, top 24h volume) and ranks via the polyedgescanner-style edge heuristic. |
| `polymarket_orderbook` | CLOB order book by token id or slug + outcome: best bid/ask, spread, midpoint, top-10 depth and imbalance. |
| `kalshi_scan` | Kalshi open events with nested markets ranked by the Kalshi edge heuristic (supports dollars/fp and legacy cents fields). |
| `stocktwits_sentiment` | StockTwits explicit Bullish/Bearish labels + lexicon-with-negation tone for unlabeled posts, weighted score, confidence, sample posts. |
| `market_pulse` | Quick discovery: Robinhood S&P 500 gainers, losers, and StockTwits trending symbols. |
| `catalyst_scan` | Google News RSS headlines per ticker (or paper positions / broad market), filtered for quote-template junk, tagged with catalyst categories and keyword tone. |
| `paper_buy` | Simulated buy in the local paper ledger at live Robinhood ask (fallback: last trade) using quantity or dollar notional. |
| `paper_sell` | Simulated sell at live bid (fallback: last trade); omit quantity to sell all; no shorting. |
| `paper_portfolio` | Mark paper positions to live quotes: cash, avg cost, unrealized/realized P&L, weights, total equity, return %. Cost-basis fallback with warnings. |
| `paper_history` | Paper trade ledger (newest first) + realized P&L stats. |
| `paper_reset` | Reset paper cash (default $100,000) and clear positions/trades. |
| `daily_playbook` | The daily 7 Plays slate: seven conditional stock/ETF plans (3 morning / 2 midday / 2 afternoon ET), each with thesis, entry zone/trigger, stop, T1 (sell 50%), T2, 1%-risk sizing, confirmation/invalidation, day-by-day management, hard 7-day exit, sentiment/catalysts, live status/action and a paper hint. Generates and saves JSON + HTML when missing; `refresh: true` builds a fresh slate. |
| `play_review` | Compare the saved 7 Plays slate against live Robinhood quotes + ET clock; returns per-play status, IF FLAT / IF IN action and distances to stop/targets. Read-only. |
| `list_models` | Show optional AI research providers (Muse 1.1, xAI, Perplexity, OpenCode Go): configured status, key source (env var name or `secrets.json`; key values never shown), effective model/base URL, web support. |
| `research_playbook` | Have the configured AI models research the 7 Plays: per-play verdict/confidence/risks/catalysts, overall take, new strategy idea, consensus, citations. Saves research JSON/MD and re-renders HTML; cached unless `refresh: true`; `models` and `web` optional. |
| `ask_models` | Ask the AI models a free-form question; includes the saved slate/regime as context by default. Returns answers + citations. Read-only. |
| `model_strategy` | Ask the AI models for a new concrete, testable 1–7 day strategy (or refine your `idea`), grounded in today's slate. Read-only. |
| `daily_mover_playbook` | Daily Mover slate: up to 7 common stocks with repeated $1–4+ daily swings ($1+ 20-day avg range, 7/20 days $1+, $20M+ dollar volume) as same-session morning/midday/afternoon plays (BREAKOUT_POP / DIP_BUY / RANGE_SCALP), entry/stop/T1/T2, 1%-risk sizing, management plan, **hard exit 15:50 ET on the session date**, live review, mover metrics, sentiment/catalysts, paper hint and shadow-performance entry. Saves JSON + HTML under `strategies/daily_mover`; `refresh: true` rebuilds. |
| `ride_sell_playbook` | Ride & Sell slate: up to 7 stocks reporting earnings **2–21 days out** in a gradual pre-earnings climb, controlled pullback entry zone, stop/T1/T2, 50% at T1 + breakeven stop, earnings metadata (date, BMO/AMC timing, verified, days away), management plan and **hard exit 15:40 ET on `exit_by`** — last safe session before the release. Saves JSON + HTML under `strategies/ride_sell`; `refresh: true` rebuilds. |
| `smalls_playbook` | Smalls slate: up to 5 liquid $1–$5 common stocks as small-risk test plays (DIP_BUY / BREAKOUT_POP / RANGE_SCALP), whole-share sizing capped at **$50 risk and $100 position per play**, 50% at T1, hard exit 15:50 ET next session (24-hour cycle), Trade Intelligence review, live review, paper hint and shadow-performance entry. Saves JSON + HTML under `strategies/smalls`; `refresh: true` rebuilds. |
| `mind_move_playbook` | Mind Move slate: 1–3 daily ideas for a 24-hour cycle. Configured LLMs pick candidates grounded in the trading knowledge map (local mind-map fallback when no AI key answers or picks are unusable); each pick gets live-data entry/stop/targets and Trade Intelligence review; ADJUST/NO_GO picks stay visible but the AI Stock Manager only acts on GO. Saves JSON + HTML under `strategies/mind_move`; `refresh: true` rebuilds. |
| `strategy_summary` | Shadow-tracked performance for all strategies — 7 Plays, Daily Mover, Ride & Sell, Smalls and Mind Move — including plays you never took: per-strategy + overall metrics (tracked, pending, no_entry, entered, open, closed, trigger rate, win rate, avg/total R, profit factor, best/worst R, hypothetical account %/$ at 1% risk per play), recent plays, current slate status, saved summary HTML path. Also writes the shadow ledger. |

Every tool returns MCP `structuredContent` plus a pretty-printed JSON text block. Tool failures set `isError: true`; unknown tools return JSON-RPC `-32602`.

Read-only tools advertise `readOnlyHint: true`; `paper_buy`/`paper_sell`/`daily_playbook`/`daily_mover_playbook`/`ride_sell_playbook`/`smalls_playbook`/`mind_move_playbook`/`strategy_summary`/`research_playbook` are non-destructive local mutations; `paper_reset` advertises `destructiveHint: true` (paper account only). AI keys can be written from the dashboard's **Models & keys** panel or the CLI (`models set-key`), never through MCP tools.

---

## Test with Robinhood

**No Robinhood login is needed for the public-data tests.** Run:

```bash
B=./target/release/investor-mcp
$B doctor
$B call robinhood_quote '{"symbols":["AAPL","SPY","BRK.B"]}'
$B call robinhood_instrument '{"query":"apple"}'
$B call robinhood_movers '{"direction":"up","limit":5}'
$B call robinhood_history '{"symbol":"AAPL","span":"year","limit":10}'
$B call robinhood_option_expirations '{"symbol":"AAPL"}'
$B call robinhood_trading_status
$B call stock_analysis '{"symbol":"NVDA"}'
$B call stock_scanner '{"symbols":["AAPL","MSFT","NVDA","SPY"]}'
$B call backtest '{"symbol":"SPY","strategy":"sma_cross","years":2}'
$B call risk_analysis '{"symbols":["AAPL","MSFT","SPY"],"benchmark":"SPY"}'
```

Paper-trade against live Robinhood quotes (stored in `~/.investor-mcp/paper.json`, override with `INVESTOR_MCP_HOME`):

```bash
$B call paper_buy '{"symbol":"AAPL","notional":1000,"note":"test trade"}'
$B call paper_portfolio
$B call paper_history
$B call paper_sell '{"symbol":"AAPL","quantity":1}'
$B call paper_reset '{"initial_cash":100000}'
```

Then, in Claude Code / Claude Desktop / Codex, enable both `investor` (stdio) and `robinhood-trading` (HTTP, OAuth). Ask the agent to research a ticker with `investor-mcp` tools, paper-trade it, and — if you decide to act — request the order through the official Robinhood Trading MCP with your explicit approval.

**What was live-verified by the author (2026-12-26/28):**
- **7 Plays**: generated a live slate for Monday 2026-12-28 (7 plays, 3 morning / 2 midday / 2 afternoon, all with defined levels, exit-by 2027-01-04, StockTwits sentiment and catalyst headlines); verified `playbook --json`, `review --json`, saved owner-only JSON/HTML (`latest.html`), the localhost dashboard (`GET /`, `GET /api/playbook`, `POST /refresh`), and reviewed the rendered card page in headless Chrome.
- Robinhood public quotes (including batch with a missing symbol), instruments, movers, 1y/5y history, fundamentals, option expirations.
- Official Robinhood Trading MCP metadata: POST initialize → 401, `WWW-Authenticate` resource metadata, authorization server metadata (`https://robinhood.com/oauth`, issuer `https://agent.robinhood.com/mcp/trading`).
- Polymarket Gamma pagination, CLOB order book by slug, Kalshi events scanning, StockTwits stream/trending, Google News RSS.
- Paper buy/portfolio/sell/history/reset and `doctor`.

**Not live-verified:** real order placement — no live equity orders were placed by the author. Equity review/place/cancel is reachable only through the approval-gated AI Stock Manager panel and was verified against the fake MCP test server, including the v0.12.0 safety suite (CSRF rejection, exit proposals, cross-strategy dedupe, timeout-UNKNOWN/ref guard, OFF cancellation, risk limits). The live read-only `/api/trading/status` check for v0.12.x confirmed the signed-in MCP account, **AI Stock Manager OFF**, **Require my approval ON**, `can_trade: false`, no pending proposals or managed positions, and cross-origin requests returning HTTP 403; no live orders were placed. The in-app Robinhood OAuth sign-in and read-only account overview were live-verified from v0.6.0/v0.7.0 and are documented above.

---

## Example workflows

**The daily 7 Plays (no MCP needed)**
1. `investor-mcp playbook --open` (or `investor-mcp dashboard --open` for the live local app).
2. At the Morning / Midday / Afternoon ET window, open the play assigned to that window and follow its "Do now" (`IF FLAT` / `IF IN`) instruction and entry rule.
3. Use the copyable `paper_hint` if you want to simulate the trade in the paper ledger.
4. Re-run `investor-mcp review` (or click **↻ Live status** / **✦ Refresh plays** in the dashboard) to update statuses; honor the stop, sell 50% at Target 1, and exit any remainder by the hard 7-day `exit_by`.

**Research → size → simulate**
1. `stock_analysis` on a ticker.
2. `stocktwits_sentiment` and `catalyst_scan` for context.
3. `options_calculator` to understand a call/put's Greeks or implied volatility.
4. `position_size` with account size, stop and risk %.
5. `paper_buy` and `paper_portfolio`.

**Idea discovery**
- `market_pulse` → `stock_scanner`.
- `polymarket_scan` / `kalshi_scan` → `polymarket_orderbook` on the top candidate → read the venue's resolution rules yourself.

**Paper book review**
- `paper_portfolio` → `risk_analysis` (no `symbols` → uses paper positions, adds cash weight) → `catalyst_scan` (no `symbols` → uses paper positions) → `paper_history`.

All tools can be called from the CLI for testing:

```bash
investor-mcp call <tool> '<json-args>'
investor-mcp call <tool> --args-file args.json
investor-mcp tools [--json]
investor-mcp resources
investor-mcp resource investor://methodology
investor-mcp doctor
```

---

## Methodology & honesty

Full formulas are in the MCP resource `investor://methodology`. Summary:

- **Stock edge score (0–100):** `0.30*trend + 0.28*momentum + 0.14*RSI + 0.08*volume + 0.10*52w_range + 0.10*MACD`, with documented component transforms; signals at 72/58/43/30. It is a momentum/trend/volume screen, not a forecast or probability.
- **7 Plays:** same technical composite, with style qualification rules and small conviction adjustments (BREAKOUT near 52-week highs, TREND_CONTINUATION, PULLBACK in a primary uptrend, OVERSOLD_BOUNCE, ETF_TREND, inverse-ETF HEDGE only outside RISK_ON). Entries: buy-limit zone or buy-stop above the 20-day high; stop below the zone (ATR/support); T1 = +1.5R (sell 50%), T2 = +2.5R; hard exit within 7 calendar days. Conviction order drives a 3/2/2 morning/midday/afternoon assignment; max 3 per style, max 3 regular ETFs, max 1 hedge. Review statuses are computed from the latest public quote vs plan levels and the ET clock.
- **Prediction-market edge scores:** transparent ports of polyedgescanner.com's public front-end heuristics: uncertainty × payout multiple + volume momentum/volume tier + liquidity/OI tier + bonuses/penalties × time-to-resolution factor. Kalshi reads both new `*_dollars`/`*_fp` fields and legacy cent fields. High score ≠ mispricing.
- **Options:** Black-Scholes-Merton European model with continuous dividend yield; bisection IV solver (0.01%–500%) after no-arbitrage bound checks. US single-name options are American-style and may be worth more.
- **Backtest:** signals use close t, execution at open t+1, all-in long-only fractional shares, fees on both sides, forced liquidation at last close for reporting, 252 trading days/year. No slippage/taxes/dividends.
- **Risk:** aligned daily simple returns, sample std, historical VaR/CVaR (positive = loss) and parametric normal VaR/CVaR, beta/correlation vs benchmark, covariance risk contributions, HHI.
- **Sentiment:** explicit StockTwits labels weight 1.0; unlabeled posts use a small finance lexicon with clause-local 3-token negation at weight 0.7; score in [−1, 1]; label thresholds ±0.25.
- **Catalysts:** keyword category tags + positive/negative word-count tone. Quote/template pages are filtered. Triage only.

---

## Configuration

| Env var | Default | Purpose |
|---|---|---|
| `INVESTOR_MCP_HOME` | `~/.investor-mcp` | Local state directory: paper ledger (`paper.json`), saved slates (`playbooks/`, `strategies/`), check history (`trade_check_history.json`), trading state/log (`trading_state.json`, `trading_log.jsonl`), AI keys (`secrets.json`) — owner-only files on Unix. |
| `INVESTOR_HTTP_TIMEOUT` | `25` | Per-request timeout seconds (clamped 5–120). |
| `INVESTOR_CACHE_TTL` | `10` | In-memory GET JSON cache seconds; `0` disables. |
| `INVESTOR_ROBINHOOD_BASE` | `https://api.robinhood.com` | Robinhood public API base. |
| `INVESTOR_ROBINHOOD_MCP_URL` | `https://agent.robinhood.com/mcp/trading` | Official Trading MCP endpoint probed by `robinhood_trading_status`. |
| `INVESTOR_GAMMA_BASE` | `https://gamma-api.polymarket.com` | Polymarket Gamma API. |
| `INVESTOR_CLOB_BASE` | `https://clob.polymarket.com` | Polymarket CLOB API. |
| `INVESTOR_KALSHI_BASE` | `https://api.elections.kalshi.com` | Kalshi public API. |
| `INVESTOR_STOCKTWITS_BASE` | `https://api.stocktwits.com` | StockTwits public API. |
| `INVESTOR_GOOGLE_NEWS_BASE` | `https://news.google.com` | Google News RSS base. |
| `INVESTOR_YAHOO_BASE` | `https://query1.finance.yahoo.com` | Public Yahoo Finance chart endpoint used by Dividend Bank for trailing dividend events + reference price. |

`ROBINHOOD_MCP_TOKEN` is never read or used by investor-mcp (only its presence is reported as a boolean in `robinhood_trading_status`). No credentials are stored.

---

## Testing & development

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --locked
cargo build --release --locked
```

- 145 unit tests: indicators, stock scoring, options pricing/Greeks/IV, backtest accounting, risk, prediction scoring (Polymarket/Kalshi), sentiment lexicon, RSS parsing/classification, paper ledger, US/Eastern time/DST math, 7 Plays slot assignment, trade-plan invariants, style classification, live status logic, Daily Mover / Ride & Sell earnings parsing + exit-date rules + candidate filters, Smalls $50 risk / $100 position sizing caps, Mind Move pick parsing/clamping, ticker-only request parser (`R`, `check R please`, rejects partial trades), check history save/list/get + owner-only permissions + newest-first labels, own-setup history replay + honest A/B/C grading rules, shadow ledger dedupe + permission bits, shadow evaluator (stop-first same-day ordering, breakout trigger fills, gap fills, 50% T1 + breakeven, time exits, metrics aggregation), Trade Intelligence knowledge rules + blind/Perplexity review + account sizing, header status-dot tones, private file writes, provider aliases/config resolution, key-prefix mix-up rejection, secret-store roundtrip/permissions/redaction, JSON extraction from model answers, verdict normalization, consensus and context building, Dividend Bank top-20 completeness, bank projection/calendar/DRIP math, per-card DRIP projection (shares/month/year compounding + DRIP-off cash), dividend state ownership perms, `intelligence.js`/`dividend.js` syntax checks via `node --check` when Node is installed.
- 48 integration tests spin up a local fake HTTP server (market APIs + public earnings metadata + fake OpenAI-compatible model endpoints for Muse/xAI/Perplexity/OpenCode Go, including OpenCode Go's required `x-opencode-session` check) and drive the **real binary** over stdio JSON-RPC, the CLI, and the dashboard HTTP server: every tool, error semantics, resource reads, protocol negotiation, paper-state persistence, 7 Plays generation/persistence/ownership/permission bits, MCP `daily_playbook`/`play_review`/`daily_mover_playbook`/`ride_sell_playbook`/`smalls_playbook`/`mind_move_playbook`/`strategy_summary`/`list_models`/`research_playbook`/`ask_models`/`model_strategy`, static HTML output, dashboard `/`, `/daily-mover`, `/ride-sell`, `/smalls`, `/mind-move`, `/core`, `/summary`, `/api/playbook`, `/api/play-ai-check`, `/api/daily-mover`, `/api/ride-sell`, `/api/smalls`, `/api/mind-move`, `/api/summary`, `/api/core`, `/research`, `/refresh`, `/api/robinhood` connection panel + probe + full in-app OAuth flow + `/robinhood` investing screen + `/api/robinhood/overview` accounts/positions/coverage (fake register/token/MCP endpoints, loopback callback, read-only call, write-tool refusal, token refresh, sign-out, 0600 token file, no token echo), `/health` and 404, Daily Mover same-session schema + saved slate reuse + refresh + ledger dedupe, Ride & Sell earnings window/exit-before-release rules, Smalls $1–$5 risk/position caps + 24-hour exit schema + ledger, Mind Move AI-pick path and mind-map fallback + seed/no-secret checks, seeded historical plays evaluated as closed/no-entry in the shadow summary without double-counting, `models` key add/remove/status/test with no secret ever printed, research caching/refresh/subset invalidation, AI panel + per-card verdict rendering, ask/strategy CLI output, the dashboard **Models & keys** panel/API (per-provider save, prefix mix-up rejection, model override, test all/single, remove, no key echo), Trade Intelligence `trade_check`/`trade_ideas`/`trading_knowledge` + dashboard page + ticker-only strategy-lineup scan (no prices required: strategies conditions/replay, saved slate mentions, candidate plan, AI trade mind taking a crack, AI-off path, full-plan path preserved), check history persistence + replay via dashboard APIs with zero new AI/model requests + owner-only file/no secret checks, visual guidance / History / strategy-scan markup hooks on `/intelligence`, Dividend Bank page/API (`/dividends`, `/api/dividends`, holdings/settings/simulate validation, projections/calendar, owner-only state, no state mutation from simulator, Robinhood MCP prefilled positions/synced-edit refusal/manual coexistence, manual holdings entered as exact shares vs dollars with conversion/validation/removal), dashboard loading overlay markup,  automatic Trade Intelligence review on 7 Plays / Daily Mover / Ride & Sell / Smalls (own-setup replay, rejected plays stay out with reasons, honest A/B/C grades, one whole-share size, `mind` block, live AI + blind reviewers, on/off switches), Mind Move's review-keeps-idea behavior, wide 7 Plays universe with account price cap on all strategies, OpenCode Go provider (`deepseek-v4.1-flash`, session header, alias/model override, research with only OpenCode configured), header status dots, `/robinhood` overview, approval-gated AI Stock Manager switches (manager ON/OFF + Require my approval ON/OFF, typed ALLOW_UNATTENDED opt-in, proposal approve/decline, expires stale proposals, auto-submit when approval OFF, exit plans / stop-target-timed exits, grade A/B filter, rank-change cross-strategy dedupe, ET entry windows + holiday skipping, breakout trigger gating, real-account 1%/10%/20% risk limits, unknown-outcome ref_id handling, cancel while OFF, OFF cancels managed orders, CSRF/Origin/Host/content-type rejection, thread-per-connection non-blocking dashboard, manual order preview/place/cancel, owner-only trading log/state, no token/account leaks), and `INVESTOR_NO_BROWSER` safety so tests never open the real browser.
- CI workflow (`.github/workflows/ci.yml`) runs fmt, clippy `-D warnings`, tests and release build on Ubuntu and macOS.

Project layout: `src/core.rs` + `src/core_html.rs` (Core Strategies systematic ETF models), `src/tools.rs` (schemas + dispatcher), `src/mcp.rs` (JSON-RPC/stdio), modules per domain (`robinhood.rs`, `analysis.rs`, `options.rs`, `backtest.rs`, `risk.rs`, `prediction.rs`, `sentiment.rs`, `news.rs`, `paper.rs`), `src/playbook.rs` + `src/playbook_html.rs` + `src/dashboard.rs` (7 Plays engine, card renderer, local app), `src/daily_mover.rs` + `src/ride_sell.rs` + `src/smalls.rs` + `src/mind_move.rs` + `src/strategies.rs` + `src/performance.rs` (the other strategies incl. Smalls and Mind Move, registry/rendering, shadow ledger/evaluator/summary), `src/knowledge.rs` + `src/replay.rs` + `src/orchestrator.rs` + `src/intelligence_html.rs` + `src/intelligence.css` + `src/intelligence.js` + `src/history.rs` + `knowledge/trading_map.json` (Trade Intelligence knowledge map, own-history replay, ticker-only strategy scan, automatic mind review, idea finder, page, check history and visual guidance), `src/trading.rs` (AI Stock Manager state/switches, approval-gated equity order tickets, proposals, owner-only trading log), `src/dividends.rs` + `src/dividend_html.rs` + `src/dividend.js` + `src/dividend.css` (Dividend Bank top 20, payout calendar, DRIP snowball tracker, restrictions), `src/sites.rs` (in-app OAuth 2.1 + PKCE hosted-MCP connector for Robinhood with loopback callback, token refresh, tool catalog, read-only tool calls and the allowlisted equity review/place/cancel calls), `src/models.rs` (Muse/xAI/Perplexity/OpenCode Go providers, Perplexity Agent API, OpenCode Go `x-opencode-session` header, secret store, chat client), `src/research.rs` (AI research prompts/merge, ask, strategy), `src/guide.rs` (MCP resources), `src/cli.rs`.

---

## Limitations & safety

- Public, undocumented-ish Robinhood endpoints can change, rate-limit, or return stale/last-session data outside market hours. Quote/cache timestamps are included.
- Options prices/Greeks from `options_calculator` are theoretical and European-style; live option quotes need Robinhood login/official MCP.
- Polymarket/Kalshi scans cover only what the APIs return (Kalshi default: first 200 events; up to 3 pages configurable). Sports/parlay/long-dated markets can dominate rankings.
- Google News RSS headlines are third-party and sometimes noisy; catalyst tags/tone are keyword heuristics.
- Paper fills use live quote bid/ask with no commission or slippage model; they are simulations and do not prove real fills.
- **7 Plays:** all seven plans are conditional and some may never trigger; if a window closes without a valid entry, skip it. ATR/support stops can be gapped through, and the plan does not model slippage, taxes or dividends. Earnings dates are not fetched — check them before holding. Session dates skip weekends and scheduled exchange holidays (for example New Year's Day); an unscheduled exchange closure is not modeled, so regenerate on the next open if one is announced. Sentiment/catalyst enrichment is best-effort and may be marked unavailable for a symbol. Be sure you understand the risk: total loss of a position is possible; position sizing is an example, not a recommendation.
- **In-app Robinhood connection & trading:** OAuth sign-in runs locally (PKCE + loopback callback); tokens are stored owner-only (0600) in `~/.investor-mcp/site_tokens.json` on this computer and are never shown. Read-only tools run directly; **equity buys/sells** are possible only through the approval-gated AI Stock Manager panel (manager switch ON, explicit approval, and Robinhood human approval ON unless you deliberately turn Require my approval OFF). Other write tools remain refused. **Real money risk:** orders can lose money, limits can fill or not fill, and turning Require my approval OFF together with Robinhood approval OFF lets the manager trade autonomously without asking you. Trading state/log live owner-only in `~/.investor-mcp/trading_state.json` and `trading_log.jsonl`. Robinhood's OAuth/MCP infrastructure can change, rate-limit or revoke access; public data remains available without sign-in.
- **New strategies & shadow performance:** Daily Mover is a heuristic screen on daily ranges/liquidity, not a prediction of intraday movement; Ride & Sell relies on public earnings dates/times that can be estimated or moved by companies. **Smalls** deliberately tests $1–$5 stocks with tiny capped size (max $50 risk / $100 position per play); sub-$5 names are volatile, spreads can widen, and a 24-hour hold can gap through stops. **Mind Move** uses optional LLM picks (which can be wrong, stale or hallucinate) plus a deterministic local mind-map fallback; ADJUST/NO_GO picks remain visible for reading and never trigger the AI Stock Manager. Shadow performance is a daily-bar approximation of plan rules (entry timing inside a window, gap fills, intraday path) with no fees/slippage, assumes 1% risk per play, and is not your actual fills; past hypothetical results do not predict future outcomes.
- **Core Strategies:** backtests use daily closes, long-only ETF proxies, monthly 21-day rebalancing and 5 bps modeled turnover cost; they exclude fund expense ratios, taxes, slippage beyond the cost assumption, and dividends reinvested in the price series. ETF proxy performance can diverge from the represented factor/style; risk-parity and covered-call/income models can hold concentrated sleeves and draw down with markets. Income overlay ROC tags come from Dividend Bank metadata; no options are traded. Hypothetical backtests are not forecasts or advice.
- **Dividend Bank:** estimates use trailing 12-month distributions from public Yahoo Finance chart data at a constant reference price; distributions can be cut or vary, return of capital/ROC and tax treatment differ by account type, and projections are not forecasts or guarantees. The **ROC & lifecycle health** score is a heuristic from trailing yield vs estimated 1y total return and 1–5y price trend — not official tax ROC (check 19a/1099-DIV). It tracks holdings in shares or dollars (not a brokerage account) and never places orders; verify ex-dates and tax docs with your broker/fund before acting. Not investment or tax advice.
- **AI research (Muse 1.1 / xAI / Perplexity / OpenCode Go):** optional; without keys those commands return a clear add-key message while the 7 Plays and everything else still work. Model answers, verdicts, strategy ideas and citations can be wrong, stale or hallucinated; the app records failures per provider and marks unparseable responses but cannot verify model claims. Model IDs and provider APIs can change — use `models` / `models test` and `models set-model` if a default stops working. Perplexity uses the **Agent API** (`/v1/agent`, effort level default `fast`; saved `sonar*` model values are mapped automatically) because Perplexity ended Sonar Chat Completions support on 2026-09-27. xAI (`grok-4.20-0309-reasoning`) answers from model knowledge (legacy Live Search is deprecated). OpenCode Go (`deepseek-v4.1-flash` default; `deepseek-v4-pro`/others via `models set-model opencode <id>`) uses `https://opencode.ai/inference/go/openai/v1` with the required `x-opencode-session` header; it is intended for coding-agent traffic, so check its terms before using it for market research. Add keys in the dashboard **Models & keys** panel and click **Test all connections**; model names/APIs can change, so use `models set-model` if a default stops working. All four providers were live-verified with `models test` on 2026-12-28 (OpenCode Go `deepseek-v4.1-flash` replied OK).
- No tool can place, cancel/modify, or transfer real orders or move money. Keep Robinhood trade approvals enabled if you connect the official Trading MCP.
- Data is provided for personal research; respect each venue's terms.

## Credits & prior art

- [chiefyai.xyz/premium-bots](https://chiefyai.xyz/premium-bots/) — public directory of free/open-source trading systems, bots, backtesters, research utilities and data connectors; inspiration for feature categories.
- [polyedgescanner.com](https://polyedgescanner.com/) — public Polymarket/Kalshi/stock scanning heuristics that inspired the scoring ports and catalyst/paper-trading surfaces (not affiliated).
- [Robinhood Trading MCP docs](https://robinhood.com/us/en/support/articles/onboarding-an-external-agent/) and [trading with your agent](https://robinhood.com/us/en/support/articles/trading-with-your-agent/) for the official OAuth/agentic-account model.

## License

MIT © 2026 AiGigsme. See [LICENSE](LICENSE).
