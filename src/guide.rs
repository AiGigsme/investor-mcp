//! MCP resources: guide, methodology and Robinhood connection notes.

use serde_json::{json, Value};

pub const GUIDE: &str = r#"# investor-mcp guide

A local-first, research-first investing toolkit exposed as an MCP server. It combines
public market data (Robinhood, Polymarket, Kalshi, StockTwits, Google News) with
deterministic analytics and a local paper-trading ledger.

## What it is NOT
- Not a broker. The research/paper MCP tools never place orders; the local dashboard has an approval-gated AI Stock Manager for equity orders through Robinhood's official Trading MCP (default OFF; see the Robinhood notes). The `paper_*` tools only edit a local simulated ledger under `~/.investor-mcp/paper.json` (override `INVESTOR_MCP_HOME`).
- Not a signal service. "Edge scores" are heuristic momentum/liquidity screens in
  0-100, not probabilities and not proof that a market is mispriced.
- Not financial advice. Markets can lose money; verify data, rules and risks yourself.

## The daily 7 Plays slate (start here)
Every trading day, `daily_playbook` (or `investor-mcp playbook`) builds seven conditional
stock/ETF swing-trade plans for the current or next US session:
- 3 plays in the **Morning** window (09:30–11:00 ET), 2 in **Midday** (11:00–14:00 ET)
  and 2 in the **Afternoon** (14:00–15:45 ET) so there is an actionable window all day.
- Every play has: a transparent thesis, a conditional entry rule (buy-limit zone or
  stop-breakout trigger), a defined stop, target 1 (sell 50%) and target 2 (runner),
  an example 1%-risk position size, confirmation/invalidation rules, StockTwits
  sentiment, catalyst headlines, and a day-by-day management plan with a **hard exit
  within 7 calendar days** (`exit_by`).
- If the entry does not trigger inside its assigned ET window, cancel and skip it —
  never chase. Each trading day produces a fresh slate; plays are conditional research
  plans, not guaranteed trades or advice.
- Use `play_review` (or `investor-mcp review`) to check the saved slate against live
  quotes: statuses (SCHEDULED, UPCOMING, WAIT_TRIGGER, WAIT_PULLBACK, BELOW_ZONE,
  IN_ZONE, ENTRY_TRIGGERED, TARGET_1_HIT, TARGET_2_HIT, STOP_HIT, WINDOW_CLOSED) plus
  concrete IF FLAT / IF IN actions for right now.
- Standalone app without MCP: `investor-mcp playbook --open` (saved HTML card view) or
  `investor-mcp dashboard --open` (local 127.0.0.1:8787 app with live review and a
  Refresh plays button). See resource `investor://seven-plays`.

## Trade Intelligence is wired into every slate
Every 7 Plays, Daily Mover and Ride & Sell candidate is automatically checked with the
Trade Intelligence pipeline before it is shown: knowledge-map rules (from
`knowledge/trading_map.json` plus `~/.investor-mcp/knowledge/`), own-history replay on
the stock's daily bars after costs (ambiguous days count as a loss), and — when keys
are saved — Perplexity live-event research plus blind Muse/Grok second opinions (ticker
hidden; AI can only lower a verdict). The replay uses only past days when the stock showed the same
setup. Candidates that lost money, have no matching history, are vetoed or cannot be checked
are replaced by the next one, up to 40 checked. **A slate can have fewer than seven plays, or
none; tell the user why instead of filling the gap.** Grades: A = clean pass, beats buying on
any day, and better than luck; B = the first two; C = the rest. Each play carries `mind` and
`account_fit`; `mind.rejected` on the slate lists every rejection with its reason.
- Account size is read (read-only) from the signed-in agentic Robinhood MCP account,
  falling back to the $10,000 example; override with `INVESTOR_ACCOUNT_SIZE`.
- Position size: whole shares inside both 1% risk and 25% of the account (except Smalls, which uses its own tiny $50 risk / $100 position caps). All slates skip
  shares priced above `account x 25% / 5`. Judge moves in percent: a $1 move is 18% of a
  $5.50 stock and 0.1% of an $800 one, so a low share price is not an advantage by itself.
- Switches: `INVESTOR_TRADE_MIND=off` disables automatic review; `INVESTOR_TRADE_MIND_AI=0`
  keeps rules+replay but skips paid AI calls; `INVESTOR_MAX_PRICE` overrides the cap.
- Manual tools remain: `investor-mcp check "R"` (ticker only: which strategies line up, candidate plan + trade mind) or `investor-mcp check "buy 50 AAPL at 190, sell at 192.50, stop 188.75"`,
  `investor-mcp ideas [--min 1 --max 3 --account 2000]`, `investor-mcp knowledge`, the
  Trade Intelligence dashboard page `/intelligence`, and MCP `trade_check` / `trade_ideas`
  / `trading_knowledge`.

## More daily strategies: Daily Mover, Ride & Sell, Smalls, Mind Move, and the Strategy Summary
All strategies share one play schema (conditional entry, stop, target 1/2, sizing
example, management plan, hard exit) and one shadow-performance ledger:
- **Daily Mover** (`investor-mcp daily-mover`, MCP `daily_mover_playbook`, dashboard `/daily-mover`):
  up to 7 **common stocks** with repeated $1–4+ daily dollar swings (20-day average
  range >= $1, at least 7 of 20 days ranging $1+, >= $20M daily dollar volume, price
  >= $5). Styles: BREAKOUT_POP (morning buy-stop above yesterday's high), DIP_BUY
  (midday buy-limit on a pullback), RANGE_SCALP (afternoon lower-band limit). Same-day
  trades only: sell 50% at target 1, rest at target 2 or **hard exit 15:50 ET** —
  never hold overnight. Up to 3 morning / 2 midday / 2 afternoon plays.
- **Ride & Sell** (`investor-mcp ride-sell`, MCP `ride_sell_playbook`, dashboard `/ride-sell`):
  up to 7 common stocks reporting earnings **2–21 days out** (Robinhood public earnings
  metadata) that are climbing gradually (above/near rising SMAs, RSI 38–76, steady up
  days, momentum not overextended). Enter a controlled pullback zone in the session's
  ET window, ride the pre-earnings drift, sell 50% at target 1, move the remainder's
  stop to breakeven, target 2.5R, and **sell any remainder by 15:40 ET on `exit_by`** —
  earnings day for after-close (AMC) reports on a trading day, the previous weekday for
  before-open (BMO) or unknown times. Never hold through the announcement as part of the
  plan. Earnings dates/times are estimates that companies can move; verify with IR.
- **Smalls** (`investor-mcp smalls`, MCP `smalls_playbook`, dashboard `/smalls`):
  small-risk testing sandbox on liquid **$1.00–$5.00 US common stocks** (20-day average
  dollar volume >= $1M, average daily range >= 2.5%), up to 5 plays using DIP_BUY
  (RSI 25–45), BREAKOUT_POP (pressing the 20-day high with volume) or RANGE_SCALP
  (lower-band buy). Whole shares are capped at **$50 max risk at the stop and $100 max
  position per play**; **24-hour cycle**: enter in the ET window, sell 50% at target 1,
  exit any remainder by **15:50 ET on `exit_by`** (next trading session).
- **Mind Move** (`investor-mcp mind-move`, MCP `mind_move_playbook`, dashboard `/mind-move`):
  one to three daily ideas for the 24-hour cycle. Configured AI providers are asked to
  pick candidates grounded in the trading knowledge map, account size and price cap;
  if no key answers or picks are unusable, the local mind map (`find_ideas`, rules +
  own-history replay) or a short liquid-ticker fallback keeps the daily cycle alive.
  Picks are built from live public data (buy-limit entry, stop 1.5 ATR, targets
  1.5R/2.5R, 15:50 ET exit) and judged by Trade Intelligence. ADJUST/NO_GO picks stay
  visible for reading; the AI Stock Manager only acts on **GO**.
- **Strategy Summary / shadow performance** (`investor-mcp summary`, MCP `strategy_summary`,
  dashboard `/summary`): every generated play for every strategy is appended to a local
  ledger (`strategies/<id>/ledger.jsonl`, deduplicated by session_date + play id) whether
  or not you took it. Against public daily bars it simulates entry only on the session
  date, stop-first when stop and target touch the same day, 50% at target 1, stop to
  breakeven, rest at target 2 or the `exit_by` close — no fees/slippage. Shows pending,
  no-entry, entered, open and closed counts, trigger rate, win rate, avg/total R, profit
  factor, best/worst R and hypothetical account P&L at 1% risk per play. This is
  hypothetical simulation of the plans, not your fills and not investment advice.
- **Dividend Bank** (dashboard `/dividends`, API `/api/dividends`): top 20 curated
  dividend accounts (dividend ETFs, JEPI/JEPQ options-income ETFs, REITs/BDC, defensive
  stocks) with live trailing distributions/yields from Yahoo Finance, payout-month
  calendar (normalized to forward payout schedule: monthly payers all 12 months, quarterly payers latest quarter months), ROC risk + lifecycle health estimate per account (Healthy/Watch/Caution from trailing yield vs 1y total return and 1–5y price trend, labelled estimate not tax ROC), holdings entered as exact shares or dollars (owner-only `dividend_bank.json`), per-card
  shares + DRIP snowball projection (average monthly share growth, shares after 12
  months, annual income after 12 months, 6/12/24-month values/cash) and bank-level
  6/12/24-month DRIP projection, starter simulator and payout/selling/tax restrictions.
  Top-20 positions held in your connected Robinhood account are prefilled automatically
  from read-only MCP `get_equity_positions` (market value) and take precedence over
  manual amounts while held; refresh dividends to re-sync. Research/tracker only; not a
  brokerage account and never places orders.
- **Core Strategies** (dashboard `/core`, CLI `investor-mcp core`, API `/api/core`):
  three long-only, monthly-rebalanced systematic ETF research models from public
  5-year daily bars — Multi-Factor Rotation, Risk Parity + Dual Momentum, and Income
  & Hedge Overlay — with current allocations, factor tables, SPY-relative backtests
  (CAGR/vol/Sharpe/max drawdown), methodology and no-order research disclaimer. Each
  card has an **ⓘ** guide and **Walk Me Through It** 5-step modal (what it is, how it
  works, current holdings, amount-to-dollar/whole-share planner with approval-gated
  Robinhood ticket prefill links, and monthly rebalance/risk checklist).
- **Per-play AI check on strategy cards** (`POST /api/play-ai-check`): inside each
  play's Risk notes, catalysts & sentiment panel, empty scans show "Nothing here yet"
  with a button to ask configured AI models; existing scans are marked pre-generated.
  The server loads the saved plan and asks all configured providers for fresh
  catalysts/news/sentiment/risks with sources; answers appear in the panel. Research
  only, no orders; AI output can be stale or wrong.
- **Dashboard activity indicator**: slow page navigations/refreshes (Strategy Summary,
  strategy slates, Core Strategies, Dividend Bank, Robinhood, Trade Intelligence) show an animated
  overlay with spinner/bars/message until the new page arrives.
- Dashboard pages: `/` (7 Plays), `/daily-mover`, `/ride-sell`, `/smalls`, `/mind-move`,
  `/intelligence` (Check a trade + History + visual guidance + knowledge map),
  `/core` (Core Strategies), `/dividends` (Dividend Bank), `/summary` and `/robinhood` (approval-gated AI Stock
  Manager + in-app OAuth), with nav links and a shadow-performance panel on each
  strategy page.

## Dashboard status dots
Strategy-page header buttons show colored dots: green = all live/connected, yellow =
partial or some issue, red = not connected/unavailable (hover for the reason).
**Live status** = all plays have live prices; **Robinhood** = `Connect Robinhood` (red)
→ `Robinhood · Connected` (green; yellow while sign-in is pending, token refreshes,
tools load, or the endpoint is unreachable); **Models & keys** = `(4/4 ready)` green,
some ready yellow, none red — after **Test all connections** it shows `(N/4 live)`.

## Optional AI research: Muse 1.1, xAI, Perplexity, OpenCode Go (see resource `investor://models`)
The 7 Plays work without any AI keys. To add model research:
1. Add a key once (hidden prompt, stored owner-only; never printed): `investor-mcp models set-key perplexity`
   (or `xai`, `muse`, `opencode`), then `investor-mcp models test`.
2. Research the seven plays: `investor-mcp research` (or the dashboard's **✦ AI research**
   button, or MCP `research_playbook`). Each model returns per-play CONFIRM / CAUTION /
   AVOID verdicts, confidence, risks, catalysts/news, an overall take and one new strategy
   idea; results merge into per-play consensus + citations and render into the HTML cards.
3. Ask a question: `investor-mcp ask "What earnings/news risks hit today's plays?"`
   (MCP `ask_models`). Ask for a new strategy: `investor-mcp strategy "your idea or blank"`
   (MCP `model_strategy`). `list_models` shows configured status/key source without keys.
AI answers can be wrong, stale or hallucinate; verify facts and citations before acting.

## Typical workflows
1. **Daily 7 Plays**: `daily_playbook` -> read the three timing blocks -> act only in each
   play's window -> `play_review` for live IF FLAT / IF IN guidance -> optionally
   `research_playbook` / `ask_models` / `model_strategy` for AI research and new strategy
   ideas -> `paper_buy` using the play's `paper_hint` (simulated) -> exit per plan within
   7 days.
2. **Research a ticker**: `robinhood_quote` -> `stock_analysis` -> `stocktwits_sentiment`
   -> `catalyst_scan` -> `options_calculator` (optional) -> `position_size`
   -> `paper_buy` (simulated) -> `backtest` / `risk_analysis`.
2. **Find ideas**: `market_pulse` -> `stock_scanner` -> `stock_analysis`.
3. **Prediction markets**: `polymarket_scan` / `kalshi_scan` -> `polymarket_orderbook`
   for the top candidate -> read the resolution rules on the venue yourself.
4. **Review the paper book**: `paper_portfolio` -> `risk_analysis` (uses paper
   positions when `symbols` is omitted) -> `catalyst_scan` (uses paper symbols when
   `symbols` is omitted) -> `paper_history`.
5. **Real execution**: connect Robinhood's official Trading MCP
   (`https://agent.robinhood.com/mcp/trading`) in the same MCP client, run
   `robinhood_trading_status` here to confirm it is reachable, and place any real
   order only through Robinhood with human approval. See resource `investor://robinhood`.

## Data sources (all public, no API keys)
- Robinhood public endpoints: quotes, instruments, S&P 500 movers, fundamentals,
  daily/weekly/monthly OHLCV historicals, option expiration metadata.
- Polymarket: Gamma API (markets) and CLOB (order books).
- Kalshi: public trade API v2 events with nested markets.
- StockTwits: public symbol streams and trending symbols.
- Google News RSS: recent headlines for catalyst triage.

## Honesty rules
- Prefer citing the data and numbers returned by tools. If a fetch fails, say so; do
  not invent prices, fills or headlines.
- Always label edge scores and sentiment as heuristics, and backtests as simplified
  simulations with assumptions (next-open execution, fees, no taxes/slippage).
- State that paper trades are simulated and that real trading carries risk of loss.

## Local state & privacy
- Paper state: `$INVESTOR_MCP_HOME/paper.json` (default `~/.investor-mcp/paper.json`),
  created owner-only (0600 file / 0700 dir on Unix).
- No credentials are collected or stored. The server sends no account data anywhere.
"#;

pub const SEVEN_PLAYS: &str = r#"# The daily 7 Plays slate

`investor-mcp` can give you **up to seven actionable stock/ETF trade plans for every trading
day**, even without an MCP client:
- CLI: `investor-mcp playbook` (add `--open` for the card view, `--refresh` for a fresh slate)
- Local app: `investor-mcp dashboard --open` -> http://127.0.0.1:8787/
- MCP tools: `daily_playbook` and `play_review`

## Timing (US/Eastern) — 3 / 2 / 2 every day
| Window | Time (ET) | Plays | What it is for |
|---|---|---|---|
| Morning | 09:30–11:00 | 3 | Opening-range confirmation, breakouts, momentum continuation |
| Midday | 11:00–14:00 | 2 | Lunch-session pullbacks into support, ETF trend entries |
| Afternoon | 14:00–15:45 | 2 | Stabilization / oversold bounces, late confirmation, hedges |

You get a move to consider in every part of the trading day. Entries are valid only
inside the play's window; if the trigger/zone is not met by the window end (11:00,
14:00 or 15:45 ET), cancel and skip — never chase. A new seven-play slate is produced
each trading day. On weekends/after 16:00 ET it pre-builds the next trading weekday's
slate; scheduled US exchange holidays (for example New Year's Day) are skipped when
choosing the session date (regenerate on the next open if an unscheduled closure is
announced).

## What every play includes
- **Symbol + asset type**: liquid US-listed stocks plus ETFs (index, sector, metals,
  bonds; inverse ETFs only as a single hedge slot when the market regime is not RISK_ON).
- **Style**: BREAKOUT, TREND_CONTINUATION, PULLBACK, OVERSOLD_BOUNCE, ETF_TREND,
  ETF_OVERSOLD_BOUNCE, HEDGE, or fallback TREND_WATCH / RANGE_REVERSION.
- **Conviction 0–100 and grade A/B/C**: from the same transparent technical composite
  used by `stock_analysis` (trend, momentum, RSI, volume, 52-week range, MACD), with
  small style adjustments (ETF diversification, hedge regime bonus).
- **Entry rule**: either a buy-limit zone (often with a slight pullback toward support)
  or a buy-stop breakout trigger above the 20-day high. Includes confirmation and
  invalidation/skip instructions.
- **Defined risk**: stop-loss below the entry zone (ATR and support based), with the
  stop distance shown as a percent.
- **Two targets**: target 1 at 1.5R (sell 50%), target 2 at 2.5R (runner); upside %
  from entry and R multiples are included.
- **Example size**: for a $10,000 account risking 1% ($100), shares and position value.
- **Hard 7-day horizon**: `exit_by` = session date + 7 calendar days; exit any remainder
  by 15:30 ET that day even if targets were missed. A Day 0–Day 7 management plan
  explains each day: enter in window, sell 50% at T1 and move stop to breakeven, trail
  toward T2, tighten on days 4–5, hard exit on days 6–7.
- **Enrichment**: StockTwits sentiment (label, score, confidence) and Google News
  catalyst triage (dominant catalyst tags, tone, top headlines) — best effort.
- **Copyable paper-trade command** (`paper_hint`) for the local simulated ledger.

## Live review / statuses
`play_review` (or the dashboard / `investor-mcp review`) compares the saved slate with
the latest public Robinhood quotes and the US/Eastern clock:
SCHEDULED (future session), UPCOMING (window not open), WAIT_TRIGGER (breakout not hit),
WAIT_PULLBACK (price above buy zone), BELOW_ZONE (below zone but above stop),
IN_ZONE (price inside buy-limit zone), ENTRY_TRIGGERED (breakout trigger cleared),
TARGET_1_HIT, TARGET_2_HIT, STOP_HIT, WINDOW_CLOSED, UNKNOWN, PAST_SESSION.
Each row gives an `action_now` with explicit IF FLAT and IF IN branches, plus the
percent move to stop, target 1 and target 2. It does not know whether you actually
entered, so read the branch that applies to you.

## Files and state
- `~/.investor-mcp/playbooks/{session_date}.json` — full structured slate
- `~/.investor-mcp/playbooks/{session_date}.html` and `latest.html` — standalone card view
- Override the home directory with `INVESTOR_MCP_HOME`.
- The dashboard (`investor-mcp dashboard [--port 8787] [--open] [--refresh]`) binds only
  127.0.0.1, serves the live page, `GET /api/playbook`, `GET /health`, and `POST /refresh`.

## Honesty & limitations
- These are rule-based technical screens and trade-management templates, **not**
  predictions or investment advice. A play can hit its stop; a setup can fail to trigger.
- Stops are not guaranteed: overnight/news gaps and low liquidity can fill worse.
- Public data can be delayed or stale outside market hours; quotes include timestamps.
- Check earnings dates and news yourself before holding; results are sensitive to
  real-world slippage, taxes, fees and dividends not modeled in the plan.
- Inverse/leveraged-style ETFs are only for short-horizon hedging and decay in choppy
  markets; the strategy slates never place orders themselves.
"#;

pub const MODELS: &str = r#"# AI research models (optional): Muse 1.1, xAI, Perplexity, OpenCode Go

Add models to research the 7 Plays slate or propose new swing-trading strategies.
The 7 Plays, review, dashboard and paper trading work **without any AI keys**; AI is an
optional research layer. Keys are never printed, logged or returned through MCP.

## Providers
| Provider id | Model (default) | API base | Key env vars (first match) | Web research |
|---|---|---|---|---|
| `muse` | `muse-ember-1.1` (Muse 1.1 / Meta) | https://api.meta.ai/v1 | `MUSE_API_KEY`, `MODEL_API_KEY`, `META_API_KEY` | model knowledge only |
| `xai` | `grok-4.20-0309-reasoning` (xAI Grok) | https://api.x.ai/v1 | `XAI_API_KEY`, `GROK_API_KEY` | model knowledge only — legacy `search_parameters` Live Search is deprecated by xAI (HTTP 410) and is not sent |
| `perplexity` | `fast` (Agent API effort level) | https://api.perplexity.ai | `PERPLEXITY_API_KEY` | built-in live web search + citations |
| `opencode` | `deepseek-v4.1-flash` (OpenCode Go) | https://opencode.ai/inference/go/openai/v1 | `OPENCODE_API_KEY`, `OPENCODE_GO_API_KEY` | model knowledge only (OpenAI-compatible chat; sends the required `x-opencode-session` header). OpenCode Go is intended for coding-agent traffic — check its terms before using it for market research |

Aliases accepted: `meta`/`meta-ai`/`muse-1.1` → `muse`; `grok`/`x-ai` → `xai`; `pplx`/`sonar` → `perplexity`; `opencode`/`opencode-go` → `opencode`.
Override models with `investor-mcp models set-model <provider> <model>` or
`INVESTOR_<MUSE|XAI|PERPLEXITY|OPENCODE>_MODEL`; override bases with
`investor-mcp models set-base <provider> <url>` or `INVESTOR_<...>_BASE`.
Model/base env vars beat the files in `~/.investor-mcp/` (`models.json`). Key env vars
beat the stored key (`secrets.json`, owner-only 0600).

## Add and test keys (in the app or CLI)
**In-app (easiest):** run `investor-mcp dashboard --open`, click **🔑 Models & keys** (it
opens automatically when no provider has a key). Each provider has its own clearly
labelled row — **Muse 1.1 (Meta)** / `muse`, **xAI (Grok)** / `xai`, **Perplexity**
/ `perplexity`, **OpenCode Go** / `opencode` — with its own password field, a key-format hint, **Save key**, **Test**,
**Test all connections**, **Save model** and **Remove saved**. Saved keys are written to
`secrets.json` (0600) and never shown again; the panel only shows "Configured · saved on
this computer" or "Configured · env:NAME".
**CLI:**
```bash
investor-mcp models set-key perplexity     # labelled hidden prompt; paste key + Enter (not echoed)
investor-mcp models set-key xai
investor-mcp models set-key muse
investor-mcp models                      # status table: ready / needs key, model, key source
investor-mcp models test                 # tiny live call to every configured provider
investor-mcp models test xai perplexity  # or specific ones
investor-mcp models remove-key xai       # or env: export XAI_API_KEY=...
```
Keys can also be piped for scripts: `printf '%s' "$KEY" | investor-mcp models set-key xai --stdin`.
**Mix-up guard:** obvious prefix mismatches are rejected with guidance instead of being
saved to the wrong slot — `pplx-...` keys are Perplexity keys, `xai-...` keys are xAI keys
(so a `pplx-` key in the xAI/Muse row or an `xai-` key in the Perplexity/Muse row returns
an error telling you which row/command to use). If keys already look swapped, run
`investor-mcp models test` to see which provider fails, then remove and re-add each under
its labelled row in the dashboard.
MCP tools never accept or return keys; `list_models` only reports configured status and
the env var name or `secrets.json` as the source.

## AI research on the 7 Plays
```bash
investor-mcp research                         # ask all configured models (cached for same slate)
investor-mcp research --models xai,perplexity # subset
investor-mcp research --refresh --no-web --json
```
Or in the local dashboard click **✦ AI research** (POST `/research`), or via MCP call
`research_playbook` (`models`, `refresh`, `web`).
Each model receives the slate's compact facts (symbol, style, grade, entry zone/trigger,
stop, targets, exit date, factors, sentiment, catalyst tags) and must return JSON with:
- `overall` — its read on the slate/regime,
- `strategy_idea` — one fresh, concrete 3-7 day swing strategy/idea,
- `plays[]` — for every play: `id`, `verdict` CONFIRM / CAUTION / AVOID, `confidence`
  0-100, `summary`, `risks[]`, `catalysts_or_news[]`.

Results are merged into `per_play` + `consensus` (per-play vote counts; ties break
toward the more cautious verdict: AVOID > CAUTION > CONFIRM), saved to
`~/.investor-mcp/playbooks/{date}.research.json` and `.md`, and rendered into the HTML
cards (AI research panel + per-play verdict blocks). The same slate reuses cached
research until `refresh=true`/`--refresh` or until the slate itself is rebuilt.
Models with unparseable output are kept with raw excerpt and `parse_ok=false`; failed
providers are recorded in `errors` while the others still count.

## Ask questions or request a new strategy
```bash
investor-mcp ask "What earnings or news risks hit today's 7 plays?"
investor-mcp ask "Compare GNRC and AMZN setups" --models xai,perplexity --no-web
investor-mcp strategy "A gap-and-go momentum strategy for the first 7 days"
investor-mcp strategy --models muse,xai       # fresh proposal that complements the slate
```
- `ask` includes the saved slate + regime as grounding context by default (`--no-context`
  disables; `--no-web` disables web search). Returns each model's answer with citations
  where provided. Saves to `~/.investor-mcp/research/ask-<timestamp>.json/.md`.
- `strategy` asks for ONE concrete, testable 1-7 day strategy with required sections:
  edge hypothesis, universe/filters, entry trigger + ET timing window, stop/risk,
  targets & 7-day exit, sizing, invalidation, rules/pseudocode. Saves to
  `~/.investor-mcp/research/strategy-<timestamp>.json/.md`.
- MCP equivalents: `ask_models {prompt, models?, web?, include_playbook_context?}` and
  `model_strategy {idea?, models?, web?}` (read-only; they do not save files).

## Honesty, privacy and limits
- AI outputs can be wrong, stale, biased or hallucinate news, prices, earnings dates or
  citations. Treat them as research leads to verify — not facts and not investment advice.
- Requests send only the selected public slate facts and your prompt to the chosen
  provider; API keys travel only in the Authorization header to that provider.
- Perplexity searches the live web by design when web is on (default) and returns citations;
  xAI (legacy chat Live Search is deprecated, HTTP 410) and Muse use model knowledge only.
- Timeouts: `INVESTOR_LLM_TIMEOUT` (default 120 s, 10-600). A slow/failed provider is
  reported without blocking successful providers.
- Nothing here places real trades; `investor-mcp` remains research + simulated paper
  trading only.
"#;

pub const METHODOLOGY: &str = r#"# Methodology notes

Everything here is deterministic, documented and intentionally simple. Scores are
heuristic screens inspired by the public scoring logic of polyedgescanner.com; they
are not statistical mispricing models.

## Stock snapshot / scanner (`stock_analysis`, `stock_scanner`)
- Indicators from 1 year of daily closes: SMA(20/50/200), EMA(12/26), MACD(12,26,9),
  RSI(14, Wilder), Bollinger(20, 2 sigma, population sd), ATR(14, Wilder), annualized
  log-return volatility, 52-week range position, volume vs 20-day average.
- Edge score = 0.30*trend + 0.28*momentum + 0.14*RSI + 0.08*volume + 0.10*range + 0.10*MACD.
  - trend (0-100): share of available conditions true among price>SMA20, SMA20>SMA50,
    SMA50>SMA200, price>SMA200.
  - momentum: weighted 0-100 transforms around 50: 1d (10%, bound +/-5%),
    5d (20%, +/-10%), 1mo (35%, +/-20%), 3mo (35%, +/-35%).
  - RSI piecewise preference: peaks in the 50-65 healthy-momentum zone; deep oversold
    and overbought extremes score lower.
  - volume: ratio >=1.5 -> 90, >=1.1 -> 75, >=0.8 -> 55, >=0.5 -> 40, else 25.
  - range: 52-week range position * 100.
  - MACD: 85 when histogram>0 and MACD>signal; 65 when histogram>0; 30 when both
    bearish; 45 otherwise.
- Signals: >=72 STRONG_BULLISH, >=58 BULLISH, >=43 NEUTRAL, >=30 BEARISH, else STRONG_BEARISH.
- Events: 50/200 golden/death cross within ~5 bars, MACD histogram crosses, RSI >=70
  or <=30, volume spike >=2x, near 52-week high/low (>=95% / <=5% range position).

## Prediction-market scores (`polymarket_scan`, `kalshi_scan`)
Ports of the public front-end scoring heuristics from polyedgescanner.com, adapted to
current API field names (Kalshi dollars/fp fields plus legacy cents fields).
- Uncertainty `w`: 0 outside [0.05, 0.95]; linearly 0->0.5 in [0.05, 0.15] and
  0.5->0 in [0.85, 0.95]; otherwise `1 - |h - 0.5| * 1.4`, where `h = min(price, 1-price)`.
- Payout multiple `b = (1 - h) / h`, capped at 4 for scoring.
- Polymarket:
  `raw = 35w + 8*clamp(b,0,4) + clamp(100*vol24/total_volume,0,15) + 12*liqScore + 10*volScore
        + 10 if (w>0.5 and volMomentum>0.05) + 10 if (liquidity>100k and vol24>20k)`;
  `edge = clamp(round(raw * timeFactor), 0, 100)`.
  liqScore: >50k 1, >10k 0.7, >1k 0.4, else 0.1. volScore: >50k 1, >10k 0.7, >1k 0.4, else 0.1.
  timeFactor: <24h and w<0.5 -> 0.2; <24h -> 0.7; <72h -> 0.85; else 1.
  Signals: >=70 STRONG, >=50 MODERATE, >=30 WEAK, else NOISE. Risk: LOW if
  liquidity>50k and vol24>5k; MED if >10k and >1k; else HIGH.
- Kalshi: dead markets (vol24=0 and open interest=0) skipped; mid from YES bid/ask when
  quoted, else last price; skipped unless mid in [0.03, 0.97].
  `raw = 30w + 8*clamp(b,0,4) + 15*volScore + 12*liqScore + (5 if quoted)
        + 10*clamp(|last-prev|/prev/0.1,0,1) - 8*clamp(spread/0.1,0,1)`;
  `edge = clamp(round(raw * timeFactor), 0, 100)`.
  volScore: vol24 >5k 1, >1k 0.7, >200 0.45, >0 0.2, else 0. liqScore (open interest):
  >5k 1, >1k 0.7, >200 0.45, else 0.15.
  timeFactor: <24h and w<0.5 -> 0.1; <24h -> 0.7; <72h and w>0.5 -> 0.9; <72h -> 0.5; else 1.
  Signals: >=65 STRONG, >=45 MODERATE, >=25 WEAK, else NOISE.
- Ranking key: `edge * (1 + liqScore * 0.3)`.
- A high score means liquid + active + uncertain + wide payout, NOT a probability edge.

## Options (`options_calculator`)
European Black-Scholes-Merton with continuous dividend yield `q`:
- d1 = [ln(S/K) + (r - q + sigma^2/2)T] / (sigma sqrt(T)), d2 = d1 - sigma sqrt(T).
- Delta = e^{-qT} N(d1) (call) or e^{-qT}(N(d1)-1) (put); gamma = e^{-qT} phi(d1)/(S sigma sqrt(T)).
- Theta reported per calendar day (annual / 365), vega per 1 volatility point (/100),
  rho per 1 rate point (/100). Contract value assumes 100-share multiplier.
- Implied volatility via bisection on [0.01%, 500%] after no-arbitrage bound checks.
- US single-name options are American-style and may be worth more than these values.

## Backtester (`backtest`)
- Long-only, all-in, fractional shares; signals computed from closes up to day t,
  executed at day t+1 open (buy-and-hold buys the first open). No lookahead.
- `fee_bps` charged on both buy and sell notional. No slippage, taxes or dividends.
- Open positions are liquidated at the last close for reporting. CAGR/Sharpe/vol use
  252 trading days; Sharpe uses the risk-free rate you pass. Simplified simulation.

## Risk (`risk_analysis`, `position_size`)
- Daily simple returns aligned on common trading dates; sample std; 252-day annualization.
- Historical VaR/CVaR use linear-interpolated percentiles; positive = loss, negative =
  the tail is still a gain. Parametric VaR/CVaR assume normal returns.
- Risk contributions = w_i * cov(r_i, r_p) / var(r_p); sum to ~100% of variance.
- Position size: shares = (account * risk%) / |entry - stop|; stop can come from ATR.
  Kelly = win_rate - (1 - win_rate)/payoff_ratio; half-Kelly = Kelly/2.

## Sentiment & catalysts
- StockTwits explicit Bullish/Bearish labels weight 1.0; unlabeled posts use a small
  finance lexicon with a 3-token negation window at weight 0.7. Score = (wb-wbear)/(wb+wbear).
  Labels: >=0.25 BULLISH, <=-0.25 BEARISH, else NEUTRAL.
- Catalyst headlines are tagged by keyword categories and tone = sign(positive word hits -
  negative word hits). This is triage, not NLP-grade sentiment.

## References & inspiration
- Public directory of free/open-source trading systems: https://chiefyai.xyz/premium-bots/
- Poly Edge Scanner scoring ideas: https://polyedgescanner.com/
- Official Robinhood agent/MCP help: https://robinhood.com/us/en/support/articles/onboarding-an-external-agent/
"#;

pub const ROBINHOOD: &str = r#"# Robinhood: public data here, official Trading MCP for real orders

`investor-mcp` uses Robinhood's public, unauthenticated market-data endpoints for
quotes, instruments, movers, fundamentals, historicals and option expirations. Public
data tools never ask for a Robinhood username, password, MFA code or OAuth token and
never place trades. Real equity orders exist only in the local dashboard's separate
approval-gated Robinhood Trading MCP panel described below (default OFF, Require my
approval ON; unknown outcomes are labelled and ids reused).

## Real trading: official Robinhood Trading MCP
- Endpoint: `https://agent.robinhood.com/mcp/trading`
- Auth: OAuth 2.0 authorization code + PKCE (S256), dynamic client registration.
  Your MCP client opens Robinhood's browser sign-in; investor-mcp never handles tokens.
- Agents can read across accounts but can only transact in a separately funded
  Agentic/MCP account. Keep trade approvals enabled so a human confirms each order.
- The local dashboard `/robinhood` screen also has an approval-gated **AI Stock Manager** with two switches: **AI Stock Manager ON/OFF** (default OFF) and **Require my approval ON/OFF** (default ON). With Require my approval ON, manager proposals wait for your Approve and Robinhood human trade approval must be ON so orders wait in the Robinhood app. Turning Require my approval OFF is a separate, explicit opt-in that lets the manager submit orders without asking you in the app (if Robinhood human approval is also OFF, orders can execute immediately). Only equity order review/place/cancel are reachable; all other write tools remain refused. Manager entries are grade A/B LONG GO plays inside their ET windows only, require a readable real account, dedupe by session|symbol across strategies, wait for breakout triggers, enforce 1% risk / 10% position / 20% daily new-buy caps (max 5 plans), and get stop/target-1-half/target-2/15:45 ET timed exit management that only sells held shares and follows the same approval switch. Turning the manager OFF cancels its tracked open orders; cancel itself works while OFF. A placement timeout is reported as UNKNOWN (not "not placed") and retries reuse the same ref_id. Dashboard POSTs are JSON-only and reject cross-origin/cross-site Origin/Sec-Fetch-Site and non-loopback Host headers; each request runs on its own thread so refreshes cannot block the OFF switch. Trading activity is logged locally owner-only (`trading_log.jsonl`).
- Connect it in the same MCP client that runs investor-mcp:
  - Claude Code: `claude mcp add robinhood-trading --transport http https://agent.robinhood.com/mcp/trading`
  - Claude Desktop: Settings -> Connectors -> Add custom connector -> URL above.
  - Codex / other clients: add a remote (HTTP) MCP server with that URL and finish OAuth.
- Run `robinhood_trading_status` here to verify reachability and inspect the OAuth
  metadata without authenticating.

## In-app connection (no Claude Code needed)
Click **🦅 Connect Robinhood** in the local dashboard (on any strategy page: 7 Plays,
Daily Mover, Ride & Sell, Smalls or Mind Move) and press **Sign in with Robinhood**. investor-mcp performs the OAuth 2.1
+ PKCE flow itself: it opens Robinhood's OAuth page in your browser, receives the
loopback callback on 127.0.0.1, exchanges the code, stores tokens owner-only (0600) in
`~/.investor-mcp/site_tokens.json`, refreshes them automatically, and lists the
official MCP tools. The panel then lets you run **read-only** Robinhood tools (e.g.
accounts, positions) right in the app. On the `/robinhood` screen, the **AI Stock
Manager** panel has two switches (manager OFF by default, Require my approval ON by
default): equity review/place/cancel is reachable only through that ticket (manager ON
+ your explicit approval + Robinhood human approval while Require my approval is ON);
all other write tools are refused before any request is sent. Tokens are never
printed, logged or returned by any API/page, and investor-mcp never sees your
Robinhood password.
Strategy session dates skip weekends and exchange holidays. Endpoints: `GET /api/robinhood` (status + probe + tool catalog),
`POST /api/robinhood/connect`, `POST /api/robinhood/logout`,
`POST /api/robinhood/refresh-tools`, `POST /api/robinhood/call` (read-only only).
Copyable Claude Code/Desktop/generic JSON setup is still available as an optional
collapsed section for using the same server in an external MCP client.

The **Robinhood** dashboard tab (`/robinhood`) is the full investing screen:
connected accounts/balances (masked account numbers), equity positions with live MCP
quotes and unrealized P&L, trade-approval state and pending approvals, plus a coverage
map of **what the Robinhood MCP manages** (read-only tools runnable here; equity
review/place/cancel approval-gated; other write tools listed but refused) and **what is
NOT managed by the MCP** (local strategies,
shadow ledger, paper book, AI research, order placement/cancellation, approval-setting
changes, money movement/tax documents, public data feeds). It is backed by
`GET /api/robinhood/overview`, which uses only read-only tools and never returns tokens.

## Suggested combined workflow
1. Research with investor-mcp tools (`stock_analysis`, `stocktwits_sentiment`,
   `catalyst_scan`, `backtest`, `risk_analysis`, `position_size`).
2. Paper trade and review the simulated portfolio (`paper_buy`, `paper_portfolio`).
3. If you decide to act, use the approval-gated AI Stock Manager on `/robinhood`
   (AI Stock Manager switch ON + Require my approval ON + Robinhood human trade
   approval ON) or preview/approve an order yourself in the Robinhood flow.
4. Remember: public data can be delayed, stale or briefly unavailable; paper fills are
   simulations and do not guarantee real fills. Nothing here is investment advice.
"#;

pub const STRATEGIES: &str = r#"# Daily Mover, Ride & Sell, Smalls, Mind Move and the Strategy Summary

All strategies (7 Plays, Daily Mover, Ride & Sell, Smalls, Mind Move) share the same play schema:
id, symbol, asset_type, direction, style, slot (morning/midday/afternoon ET window),
conviction 0–100 and grade, thesis, conditional entry rule (buy-limit zone or
stop-breakout trigger), stop with % from entry, target 1 (sell 50%) and target 2
(runner), reward/risk multiples, 1%-risk sizing example, management plan, hard exit
date/time and a paper-trade hint. Every play is research, never an order.

All generated slates also pass the automatic Trade Intelligence review described in the
main guide (rules + history + optional live/blind AI; NO_GO candidates replaced) and carry
`mind` and `account_fit` blocks. Sizing uses the connected agentic Robinhood MCP account
size when available (else $10,000); set `INVESTOR_ACCOUNT_SIZE` to override.

## Daily Mover (same-session $1–4+ swings)
- CLI: `investor-mcp daily-mover [--refresh] [--json] [--open]`
- MCP: `daily_mover_playbook` (optional `refresh`)
- Dashboard: `/daily-mover`
- Universe: common stocks only (no ETFs). Qualification (defaults): 20-day average
  daily range >= $1.00, at least 7 of the last 20 sessions with a range >= $1.00,
  20-day average dollar volume >= $20M, price >= $5. The universe is
  `MOVER_UNIVERSE` plus the top public Robinhood movers.
- Styles: `BREAKOUT_POP` (morning buy-stop above the prior high), `DIP_BUY` (midday
  buy-limit on a pullback into support), `RANGE_SCALP` (afternoon buy-limit in the
  lower part of the recent range). At most 7 plays, 3 morning / 2 midday / 2 afternoon.
- Levels: stop ≈ 0.6–0.8 ATR below the entry zone, target 1 at 1.5R (sell 50%),
  target 2 at 2.5R. Sizing example targets $100 risk on a $10,000 account.
- Hard exit: **15:50 ET on the session date** (`exit_by` = session date,
  `horizon_days` = 1). No overnight hold; if unfilled in its window, cancel and skip.

## Ride & Sell (pre-earnings run-up)
- CLI: `investor-mcp ride-sell [--refresh] [--json] [--open]`
- MCP: `ride_sell_playbook` (optional `refresh`)
- Dashboard: `/ride-sell`
- Universe: `RIDE_SELL_UNIVERSE` (large/mid-cap common stocks) + Robinhood movers.
  Earnings dates come from the public Robinhood endpoint
  `/marketdata/earnings/?symbol=SYM` (per symbol; future estimated report dates plus
  `timing` am/pm and a `verified` flag; rows with an actual EPS are past reports).
- Window: 2–21 calendar days before the report (`days_to_earnings`). Qualification:
  constructive trend (price above/near rising SMA20/SMA50), RSI 38–76, 1-month
  return > −6%, 3-month return > −12%, at least 4 of the last 10 closes up, edge or
  trend floor, price >= $5, 20-day dollar volume >= $20M. Up to 7 plays; stop ≈ 1.6 ATR,
  targets 1.5R / 2.5R; 50% off at target 1, stop to breakeven on the remainder.
- Hard exit: **15:40 ET on `exit_by`** (`earnings.sell_by_session`), the last safe
  session before the release: earnings-day close for AMC reports (when the date is a
  trading weekday), previous weekday for BMO or unknown timing (or weekend dates).
  Never hold through the earnings announcement as part of the plan. Dates/times are
  estimates companies can move — verify with investor relations.
- Each play carries an `earnings` object: `earnings_date`, `timing` (BMO/AMC/UNKNOWN),
  `timing_label`, `verified`, `days_to_earnings`, `sell_by_session`, `safe_exit_et`,
  `quarter`, `year`, source and note.

## Smalls ($1–$5 small-risk test plays, 24-hour cycle)
- CLI: `investor-mcp smalls [--refresh] [--json] [--open]`
- MCP: `smalls_playbook` (optional `refresh`)
- Dashboard: `/smalls`
- Universe: liquid US common stocks priced **$1.00–$5.00** (curated `SMALLS_UNIVERSE`
  plus Robinhood movers and StockTwits trending), 20-day average dollar volume >= $1M,
  average daily range >= 2.5%, common stocks only.
- Styles: `DIP_BUY` (RSI 25–45), `BREAKOUT_POP` (pressing the 20-day high with volume),
  `RANGE_SCALP` (lower-band buy). Up to 5 plays.
- Size caps: whole shares = min($50 / risk-per-share, $100 / entry). `sizing_example`
  and `account_fit` both show that small share count.
- Exit: **15:50 ET on `exit_by`** (next trading session, `horizon_days` = 2) — one
  overnight, about 24 hours. Sell 50% at target 1 and move the stop to breakeven.

## Mind Move (daily LLM/mind-map idea, 24-hour cycle)
- CLI: `investor-mcp mind-move [--refresh] [--json] [--open]`
- MCP: `mind_move_playbook` (optional `refresh`)
- Dashboard: `/mind-move`
- Pick source: configured AI providers (Muse 1.1, xAI, Perplexity, OpenCode Go) are
  asked for 1–3 picks in strict JSON grounded in the knowledge map, account size and
  price cap. If no key answers or picks are unusable, `orchestrator::find_ideas`
  (rules + own-history replay) fills in, then a short liquid-ticker fallback.
- Review: every pick is built from live public data (buy-limit entry, stop 1.5 ATR,
  targets 1.5R/2.5R, hard exit 15:50 ET on `exit_by`) and judged by Trade Intelligence.
  ADJUST/NO_GO picks remain on the page for reading; the AI Stock Manager acts only on GO.
- Each play carries `pick` with source (ai/mind_fallback), provider, model and why.

## Core Strategies (systematic ETF models)

Dashboard `/core` / CLI `investor-mcp core` / API `/api/core` adds three transparent
long-only monthly ETF models (research, no orders): **Multi-Factor Rotation** (11
broad/sector ETFs ranked by 6m/3m momentum, 100-day trend and low-volatility; top 3
inverse-vol weighted, cash fallback), **Risk Parity + Dual Momentum** (SPY/IWM/TLT/
GLD/XLU filtered by absolute momentum + 100-day trend, top 3 inverse-vol weighted),
and **Income & Hedge Overlay** (SCHD/JEPI/JEPQ/QYLD/XLP/XLV/XLU ranked with ROC-risk
penalty; top 2 income sleeve plus TLT/GLD/cash hedge sleeve that shifts defensive in
risk-off markets). Backtests use daily closes, 21-day rebalance and 5 bps turnover
cost; no taxes, fund fees, dividends or slippage beyond that cost. Not JPMorgan
proprietary strategies and not forecasts.

## Shadow performance & Strategy Summary
- CLI: `investor-mcp summary [--json] [--open]`
- MCP: `strategy_summary`
- Dashboard: `/summary`, plus `/api/daily-mover`, `/api/ride-sell`, `/api/smalls`,
  `/api/mind-move`, `/api/summary`.
- Every generated slate records each play (append-only, deduplicated by
  `session_date|play_id`) to `$INVESTOR_MCP_HOME/strategies/<id>/ledger.jsonl`
  (owner-only 0600) — **even if the user never takes the play**. Reloading a saved
  slate or refreshing does not double-count the same play id.
- Evaluation on public daily bars: entry fills only on the first bar on/after the
  session date (buy-limit zone or breakout trigger; a gap through the zone fills at
  the open), conservative stop-first when stop and target both touch the same session,
  50% at target 1 (stop moved to breakeven on remainder), remainder at target 2 or the
  `exit_by` close. No fees, slippage, taxes or dividends.
- Statuses: `PENDING` (session date in the future), `NO_ENTRY` (never filled or
  cancelled), `OPEN` (entered, not yet exited), `CLOSED_TARGET_1`,
  `CLOSED_TARGET_2`, `CLOSED_STOP`, `CLOSED_TIME_EXIT`, etc. Pending and no-entry
  plays are excluded from win rate/R; open plays are excluded from closed stats.
- Metrics per strategy and overall: plays tracked, pending, no_entry, entered, open,
  closed, wins, losses, trigger rate, win rate, avg R, total R, avg win R, avg loss R,
  profit factor, best/worst R, hypothetical account % and $ on a $10k account at 1%
  risk per play, plus recent tracked plays and current-slate status. Static summary
  HTML is written to `$INVESTOR_MCP_HOME/strategies/summary.html`; strategy pages save
  under `strategies/<id>/YYYY-MM-DD.json/.html` and `latest.html`.
- This is a hypothetical simulation of the plan rules, not the user's fills and not
  investment advice. The strategy slates never place orders; equity orders go only through the approval-gated AI Stock Manager panel.

## Trade Intelligence
- `trade_check` accepts a ticker alone (e.g. `R`): it scans every knowledge-map strategy's
  conditions and own-history replay for that stock, lists saved slate plays mentioning it,
  builds a live-data candidate plan and lets the AI trade mind take a crack; with entry,
  target and stop it judges that specific long trade. Every completed check is saved
  owner-only in `$INVESTOR_MCP_HOME/trade_check_history.json` (newest 50), and the
  dashboard's **History** button reopens past runs from disk without new AI/network calls
  (`GET /api/trade-check/history`, `POST /api/trade-check/history/get`).
  Results show visual guidance: colored GO/ADJUST/NO_GO block, per-provider AI tiles
  (✓ CONFIRM / ! CAUTION / ✗ AVOID / – not checked), strategy lineup blocks with score
  bars (✓ LINES UP / ! CAUTION / ✗ NO / ✗ NOT LIVE NOW), and matching green/amber/red
  coloring on the knowledge-map strategy nodes.
- `trade_ideas` finds live setups for a dollar move; `trading_knowledge` returns the
  sourced rules behind both.
- Verdicts: GO, ADJUST, NO_GO. Rules and price history decide; Perplexity can only lower one.
- Report failed and unknown checks to the user, not just the verdict. No ideas is a valid answer.
"#;

pub fn resource_list() -> Value {
    json!([
        {
            "uri": "investor://guide",
            "name": "guide",
            "title": "Investor MCP Guide",
            "description": "Overview, 7 Plays workflows, data sources, honesty rules and local state.",
            "mimeType": "text/markdown"
        },
        {
            "uri": "investor://seven-plays",
            "name": "seven-plays",
            "title": "Daily 7 Plays",
            "description": "How the daily 7 Plays slate works: timing windows, entry/stop/targets, 7-day exit, live statuses and dashboard.",
            "mimeType": "text/markdown"
        },
        {
            "uri": "investor://strategies",
            "name": "strategies",
            "title": "Daily Mover, Ride & Sell, Smalls, Mind Move & Strategy Summary",
            "description": "Daily Mover, Ride & Sell, Smalls and Mind Move rules, eligibility, exit timing, shadow-performance ledger and summary metrics.",
            "mimeType": "text/markdown"
        },
        {
            "uri": "investor://models",
            "name": "models",
            "title": "AI Research Models (Muse 1.1, xAI, Perplexity, OpenCode Go)",
            "description": "Optional AI providers: keys, research on the 7 Plays, ask, new strategy proposals, Mind Move picks, caching and privacy.",
            "mimeType": "text/markdown"
        },
        {
            "uri": "investor://methodology",
            "name": "methodology",
            "title": "Scoring & Methodology",
            "description": "Exact formula notes for stock/prediction-market scores, options, backtests, risk, sentiment and catalysts.",
            "mimeType": "text/markdown"
        },
        {
            "uri": "investor://robinhood",
            "name": "robinhood",
            "title": "Robinhood Connection Notes",
            "description": "Public data vs official Robinhood Trading MCP (OAuth, human approval, agentic account isolation) and the dashboard's approval-gated AI Stock Manager.",
            "mimeType": "text/markdown"
        }
    ])
}

pub fn resource_text(uri: &str) -> Option<&'static str> {
    match uri {
        "investor://guide" => Some(GUIDE),
        "investor://seven-plays" => Some(SEVEN_PLAYS),
        "investor://strategies" => Some(STRATEGIES),
        "investor://models" => Some(MODELS),
        "investor://methodology" => Some(METHODOLOGY),
        "investor://robinhood" => Some(ROBINHOOD),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resources_resolve() {
        let list = resource_list();
        let arr = list.as_array().unwrap();
        assert_eq!(arr.len(), 6);
        for r in arr {
            let uri = r["uri"].as_str().unwrap();
            assert!(resource_text(uri).is_some());
        }
        assert!(resource_text("investor://nope").is_none());
        assert!(GUIDE.contains("approval-gated AI Stock Manager"));
        assert!(SEVEN_PLAYS.contains("7 calendar days"));
        assert!(SEVEN_PLAYS.contains("09:30–11:00"));
        assert!(SEVEN_PLAYS.contains("Hard 7-day horizon"));
        assert!(SEVEN_PLAYS.contains("WINDOW_CLOSED"));
        assert!(STRATEGIES.contains("15:50 ET"));
        assert!(STRATEGIES.contains("15:40 ET"));
        assert!(STRATEGIES.contains("ledger.jsonl"));
        assert!(STRATEGIES.contains("2–21"));
        assert!(MODELS.contains("muse-ember-1.1"));
        assert!(MODELS.contains("PERPLEXITY_API_KEY"));
    }
}
