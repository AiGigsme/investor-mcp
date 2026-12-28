//! Tool registry: JSON Schemas/descriptions plus the dispatcher that executes
//! each tool against the public data sources and local paper ledger.

use crate::analysis::build_stock_analysis;
use crate::backtest::{run_backtest, BacktestParams};
use crate::config::Config;
use crate::http::HttpClient;
use crate::news;
use crate::options::{evaluate_option, input_echo, OptionQuery};
use crate::paper::{self, PaperState, DEFAULT_INITIAL_CASH};
use crate::playbook;
use crate::prediction;
use crate::risk::{analyze_returns, position_size, PositionSizeInput, RiskInput};
use crate::robinhood::{self, normalize_symbol};
use crate::sentiment;
use crate::util::{as_f64, days_until_date, now_iso, now_unix, round_to};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::fs;

const DEFAULT_SCAN_SYMBOLS: &[&str] = &[
    "AAPL", "MSFT", "NVDA", "AMZN", "GOOGL", "META", "TSLA", "AVGO", "JPM", "SPY",
];

pub struct Ctx {
    pub cfg: Config,
    pub http: HttpClient,
}

pub struct ToolDef {
    pub name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub input_schema: Value,
    pub read_only: bool,
    pub destructive: bool,
    pub idempotent: bool,
    pub open_world: bool,
}

impl ToolDef {
    pub fn to_mcp_json(&self) -> Value {
        json!({
            "name": self.name,
            "title": self.title,
            "description": self.description,
            "inputSchema": self.input_schema,
            "annotations": {
                "title": self.title,
                "readOnlyHint": self.read_only,
                "destructiveHint": self.destructive,
                "idempotentHint": self.idempotent,
                "openWorldHint": self.open_world,
            }
        })
    }
}

fn schema(properties: Value, required: &[&str]) -> Value {
    json!({"type": "object", "properties": properties, "required": required})
}

#[allow(clippy::too_many_arguments)]
fn tool(
    name: &'static str,
    title: &'static str,
    description: &'static str,
    input_schema: Value,
    read_only: bool,
    destructive: bool,
    idempotent: bool,
    open_world: bool,
) -> ToolDef {
    ToolDef {
        name,
        title,
        description,
        input_schema,
        read_only,
        destructive,
        idempotent,
        open_world,
    }
}

pub fn tool_definitions() -> Vec<ToolDef> {
    vec![
        tool(
            "robinhood_quote",
            "Robinhood Public Quotes",
            "Public Robinhood quotes (no login): last trade, bid, ask, previous close, change % and extended-hours price for 1-20 US-listed stock/ETF tickers. Read-only market data.",
            schema(
                json!({
                    "symbols": {
                        "type": "array", "items": {"type": "string"}, "minItems": 1, "maxItems": 20,
                        "description": "US-listed tickers, e.g. [\"AAPL\", \"SPY\"]"
                    }
                }),
                &["symbols"],
            ),
            true,
            false,
            true,
            true,
        ),
        tool(
            "robinhood_instrument",
            "Robinhood Instrument Search",
            "Look up Robinhood instrument metadata by ticker or company name: symbol, name, exchange, tradeability, fractional support, country, IPO/list date and chain id.",
            schema(
                json!({
                    "query": {"type": "string", "description": "Ticker or company name, e.g. \"AAPL\" or \"apple\""},
                    "limit": {"type": "integer", "minimum": 1, "maximum": 10, "default": 5}
                }),
                &["query"],
            ),
            true,
            false,
            true,
            true,
        ),
        tool(
            "robinhood_movers",
            "Robinhood S&P 500 Movers",
            "Current S&P 500 top gainers or losers from Robinhood's public movers endpoint, with price, percent change, short description and updated time.",
            schema(
                json!({
                    "direction": {"type": "string", "enum": ["up", "down"], "default": "up"},
                    "limit": {"type": "integer", "minimum": 1, "maximum": 10, "default": 10}
                }),
                &[],
            ),
            true,
            false,
            true,
            true,
        ),
        tool(
            "robinhood_history",
            "Robinhood Price History",
            "Daily, weekly or monthly OHLCV bars from Robinhood's public historicals endpoint (regular trading hours). Returns the most recent `limit` bars plus range metadata.",
            schema(
                json!({
                    "symbol": {"type": "string", "description": "US-listed ticker, e.g. AAPL"},
                    "interval": {"type": "string", "enum": ["day", "week", "month"], "default": "day"},
                    "span": {"type": "string", "enum": ["month", "3month", "year", "5year"], "default": "year"},
                    "limit": {"type": "integer", "minimum": 1, "maximum": 500, "default": 60, "description": "How many of the most recent bars to return"}
                }),
                &["symbol"],
            ),
            true,
            false,
            true,
            true,
        ),
        tool(
            "robinhood_option_expirations",
            "Robinhood Option Expirations",
            "List option expiration dates and chain metadata for a ticker from Robinhood's public options chains endpoint. Expiration metadata only; option quotes/Greeks are not public without login.",
            schema(
                json!({
                    "symbol": {"type": "string", "description": "Underlying ticker, e.g. AAPL"}
                }),
                &["symbol"],
            ),
            true,
            false,
            true,
            true,
        ),
        tool(
            "robinhood_trading_status",
            "Official Robinhood Trading MCP Status",
            "Probe the official Robinhood Trading MCP endpoint (https://agent.robinhood.com/mcp/trading): reachability, OAuth 401 challenge, protected-resource and authorization-server metadata, and connect examples. Never sends credentials or places orders.",
            schema(json!({}), &[]),
            true,
            false,
            true,
            true,
        ),
        tool(
            "stock_analysis",
            "Stock Technical & Fundamental Snapshot",
            "Full snapshot for one ticker: live Robinhood quote, 1-year daily indicators (SMA 20/50/200, EMA, RSI 14, MACD, Bollinger, ATR, annualized volatility, momentum, 52-week range, volume surge), Robinhood fundamentals, events, and a transparent 0-100 heuristic edge score with signal/setup. Technical heuristic, not a forecast or advice.",
            schema(
                json!({
                    "symbol": {"type": "string", "description": "US-listed ticker, e.g. NVDA"}
                }),
                &["symbol"],
            ),
            true,
            false,
            true,
            true,
        ),
        tool(
            "stock_scanner",
            "Stock Momentum Scanner",
            "Scan up to 20 tickers (or, when `symbols` is omitted, current Robinhood S&P 500 movers) and rank them by the heuristic edge score. Returns compact rows with price, signal, setup, RSI, momentum, trend, volume ratio and volatility. Heuristic screen, not a prediction.",
            schema(
                json!({
                    "symbols": {"type": "array", "items": {"type": "string"}, "maxItems": 20, "description": "Tickers to scan. Omit to build the universe from S&P 500 movers (falling back to a liquid default watchlist)."},
                    "include_movers": {"type": "boolean", "description": "Add current S&P 500 gainers/losers to the universe. Defaults to true only when `symbols` is omitted."},
                    "limit": {"type": "integer", "minimum": 1, "maximum": 20, "default": 10},
                    "min_edge": {"type": "number", "minimum": 0, "maximum": 100, "default": 0}
                }),
                &[],
            ),
            true,
            false,
            true,
            true,
        ),
        tool(
            "options_calculator",
            "Options Pricing & Greeks",
            "European Black-Scholes-Merton price, intrinsic/time value, breakeven and Greeks (delta, gamma, theta/day, vega per 1% vol, rho per 1% rate) for a call and/or put. Optionally solve implied volatility from a market premium. Theoretical reference; US equity options are American-style.",
            schema(
                json!({
                    "spot": {"type": "number", "exclusiveMinimum": 0, "description": "Underlying price"},
                    "strike": {"type": "number", "exclusiveMinimum": 0},
                    "days_to_expiry": {"type": "number", "minimum": 0, "maximum": 3650, "description": "Calendar days to expiry (or use `expiry`)"},
                    "expiry": {"type": "string", "description": "Expiry date YYYY-MM-DD (alternative to days_to_expiry; interpreted in UTC)"},
                    "volatility": {"type": "number", "minimum": 0.0001, "maximum": 5, "default": 0.3, "description": "Annualized volatility as a decimal (0.30 = 30%)"},
                    "risk_free_rate": {"type": "number", "minimum": -0.05, "maximum": 0.25, "default": 0.04, "description": "Continuous risk-free rate as a decimal"},
                    "dividend_yield": {"type": "number", "minimum": -0.05, "maximum": 0.25, "default": 0.0, "description": "Continuous dividend yield as a decimal"},
                    "option_type": {"type": "string", "enum": ["call", "put", "both"], "default": "both"},
                    "contracts": {"type": "number", "minimum": 0.01, "maximum": 10000, "default": 1, "description": "Number of 100-share contracts for value totals"},
                    "market_price": {"type": "number", "exclusiveMinimum": 0, "description": "Observed premium per share; if given, solves implied volatility for each requested option type"}
                }),
                &["spot", "strike"],
            ),
            true,
            false,
            true,
            false,
        ),
        tool(
            "backtest",
            "Strategy Backtester",
            "Long-only daily backtest on Robinhood public historicals with next-open execution (signals at close, orders at next open) and per-side costs. Strategies: sma_cross, rsi_mean_reversion, momentum, buy_and_hold. Reports CAGR, Sharpe, max drawdown, win rate, profit factor, exposure, fees and trade list. Simplified simulation, not a forecast.",
            schema(
                json!({
                    "symbol": {"type": "string", "description": "US-listed ticker, e.g. SPY"},
                    "strategy": {"type": "string", "enum": ["sma_cross", "rsi_mean_reversion", "momentum", "buy_and_hold"], "default": "sma_cross"},
                    "years": {"type": "integer", "enum": [1, 2, 5], "default": 2, "description": "History window (2y uses the last ~2 years of 5-year daily data)"},
                    "fast": {"type": "integer", "minimum": 2, "maximum": 100, "default": 20, "description": "sma_cross fast SMA period"},
                    "slow": {"type": "integer", "minimum": 3, "maximum": 250, "default": 50, "description": "sma_cross slow SMA period"},
                    "rsi_period": {"type": "integer", "minimum": 2, "maximum": 100, "default": 14},
                    "rsi_buy": {"type": "number", "minimum": 1, "maximum": 99, "default": 30, "description": "rsi_mean_reversion entry threshold"},
                    "rsi_sell": {"type": "number", "minimum": 1, "maximum": 99, "default": 70, "description": "rsi_mean_reversion exit threshold"},
                    "momentum_lookback": {"type": "integer", "minimum": 2, "maximum": 250, "default": 60, "description": "momentum strategy lookback in trading days"},
                    "fee_bps": {"type": "number", "minimum": 0, "maximum": 100, "default": 5, "description": "Cost in basis points per side (buy and sell)"},
                    "initial_cash": {"type": "number", "minimum": 100, "maximum": 1000000000, "default": 100000},
                    "risk_free_rate": {"type": "number", "minimum": 0, "maximum": 0.25, "default": 0.02}
                }),
                &["symbol"],
            ),
            true,
            false,
            true,
            true,
        ),
        tool(
            "risk_analysis",
            "Portfolio Risk Analysis",
            "Analyze a portfolio's daily-return risk from Robinhood historicals: annualized return/volatility, Sharpe, Sortino, max drawdown, historical & parametric VaR/CVaR, beta/correlation vs a benchmark, per-asset risk contributions, correlation matrix and concentration. Uses the paper portfolio if `symbols` is omitted.",
            schema(
                json!({
                    "symbols": {"type": "array", "items": {"type": "string"}, "minItems": 1, "maxItems": 10, "description": "Tickers. Omit to analyze current paper positions."},
                    "weights": {"type": "array", "items": {"type": "number", "minimum": 0}, "minItems": 1, "maxItems": 10, "description": "Relative weights matching `symbols` (normalized internally); default equal weight"},
                    "benchmark": {"type": "string", "default": "SPY"},
                    "lookback_days": {"type": "integer", "minimum": 30, "maximum": 1260, "default": 252},
                    "risk_free_rate": {"type": "number", "minimum": 0, "maximum": 0.25, "default": 0.02}
                }),
                &[],
            ),
            true,
            false,
            true,
            true,
        ),
        tool(
            "position_size",
            "Risk-Based Position Sizing",
            "Compute share count and notional from account size, entry, stop (or ATR-based stop), risk-per-trade %, optional take-profit (R:R), and optional win rate/payoff for Kelly fractions. Educational math only.",
            schema(
                json!({
                    "account_size": {"type": "number", "exclusiveMinimum": 0},
                    "entry_price": {"type": "number", "exclusiveMinimum": 0},
                    "stop_price": {"type": "number", "exclusiveMinimum": 0, "description": "Stop price (or omit and provide atr)"},
                    "atr": {"type": "number", "exclusiveMinimum": 0, "description": "ATR per share used to derive the stop when stop_price is omitted"},
                    "atr_multiplier": {"type": "number", "minimum": 0.1, "maximum": 10, "default": 2.0},
                    "risk_pct": {"type": "number", "minimum": 0.01, "maximum": 100, "default": 1.0, "description": "Percent of account risked if the stop is hit"},
                    "take_profit": {"type": "number", "exclusiveMinimum": 0},
                    "win_rate": {"type": "number", "minimum": 0, "maximum": 1, "description": "Historical win probability as a fraction (0.55 = 55%); requires payoff_ratio"},
                    "payoff_ratio": {"type": "number", "exclusiveMinimum": 0, "description": "Average win / average loss; requires win_rate"},
                    "direction": {"type": "string", "enum": ["long", "short"], "default": "long"}
                }),
                &["account_size", "entry_price"],
            ),
            true,
            false,
            true,
            false,
        ),
        tool(
            "polymarket_scan",
            "Polymarket Edge Scanner",
            "Fetch active Polymarket markets from Gamma (sorted by 24h volume) and rank them with the polyedgescanner-style heuristic edge score (uncertainty, payout multiple, volume momentum, liquidity, volume tier, time-to-resolution). Returns top picks with score breakdown. Heuristic screen, not a probability estimate or advice.",
            schema(
                json!({
                    "limit": {"type": "integer", "minimum": 10, "maximum": 500, "default": 300, "description": "Markets to fetch from Gamma"},
                    "top": {"type": "integer", "minimum": 1, "maximum": 25, "default": 10},
                    "min_edge": {"type": "number", "minimum": 0, "maximum": 100, "default": 40},
                    "query": {"type": "string", "description": "Optional case-insensitive filter on question/slug"}
                }),
                &[],
            ),
            true,
            false,
            true,
            true,
        ),
        tool(
            "polymarket_orderbook",
            "Polymarket Order Book",
            "Fetch a Polymarket CLOB order book snapshot by token_id or market slug (outcome YES/NO): best bid/ask, spread, midpoint, top-10 depth and bid/ask imbalance. Read-only public data.",
            schema(
                json!({
                    "token_id": {"type": "string", "description": "CLOB token id (preferred if known)"},
                    "slug": {"type": "string", "description": "Gamma market slug; resolved to a token id via Gamma"},
                    "outcome": {"type": "string", "default": "YES", "description": "YES or NO (or another outcome name) when using slug"}
                }),
                &[],
            ),
            true,
            false,
            true,
            true,
        ),
        tool(
            "kalshi_scan",
            "Kalshi Edge Scanner",
            "Fetch open Kalshi events with nested markets and rank active, traded markets using the polyedgescanner-style heuristic edge score (uncertainty, payout, volume/OI tiers, spread, recent price move, time-to-close). Supports legacy cents and newer dollar/fp fields. Heuristic screen, not a probability estimate.",
            schema(
                json!({
                    "pages": {"type": "integer", "minimum": 1, "maximum": 3, "default": 1, "description": "Event pages of 200 to fetch"},
                    "top": {"type": "integer", "minimum": 1, "maximum": 25, "default": 10},
                    "min_edge": {"type": "number", "minimum": 0, "maximum": 100, "default": 25},
                    "query": {"type": "string", "description": "Optional case-insensitive filter on title/ticker/category"}
                }),
                &[],
            ),
            true,
            false,
            true,
            true,
        ),
        tool(
            "stocktwits_sentiment",
            "StockTwits Sentiment",
            "Aggregate recent StockTwits messages for a ticker: explicit Bullish/Bearish labels plus a small finance lexicon with negation for unlabeled posts, weighted score (-1..1), confidence, counts and sample posts. Noisy retail signal; not advice.",
            schema(
                json!({
                    "symbol": {"type": "string", "description": "Ticker, e.g. AAPL or BTC.X"},
                    "limit": {"type": "integer", "minimum": 5, "maximum": 30, "default": 30}
                }),
                &["symbol"],
            ),
            true,
            false,
            true,
            true,
        ),
        tool(
            "market_pulse",
            "Market Pulse",
            "Quick discovery snapshot: Robinhood S&P 500 gainers, losers and StockTwits trending symbols. Partial results are returned if one source fails.",
            schema(
                json!({
                    "limit": {"type": "integer", "minimum": 1, "maximum": 10, "default": 5}
                }),
                &[],
            ),
            true,
            false,
            true,
            true,
        ),
        tool(
            "catalyst_scan",
            "Catalyst Headline Scanner",
            "Pull recent Google News RSS headlines for tickers (or current paper positions, or the broad market) and tag each headline with catalyst categories (EARNINGS, GUIDANCE, ANALYST, M&A, REGULATORY, LEGAL, PRODUCT, MACRO, PERSONNEL, CAPITAL, CRYPTO) and a keyword tone. Deterministic triage aid, not sentiment-grade NLP or advice.",
            schema(
                json!({
                    "symbols": {"type": "array", "items": {"type": "string"}, "minItems": 1, "maxItems": 8, "description": "Tickers to scan. Omit to use paper positions, or broad market if flat."},
                    "days": {"type": "integer", "minimum": 1, "maximum": 14, "default": 3},
                    "limit_per_symbol": {"type": "integer", "minimum": 1, "maximum": 15, "default": 8}
                }),
                &[],
            ),
            true,
            false,
            true,
            true,
        ),
        tool(
            "paper_buy",
            "Paper Buy (Simulated)",
            "Simulate buying a stock/ETF in the local paper portfolio at the live Robinhood ask (fallback: last trade), with no commission. Specify either quantity or a dollar notional. No real order is placed. State is stored under ~/.investor-mcp (override INVESTOR_MCP_HOME).",
            schema(
                json!({
                    "symbol": {"type": "string", "description": "US-listed ticker"},
                    "quantity": {"type": "number", "exclusiveMinimum": 0, "description": "Shares to buy (or use `notional`)"},
                    "notional": {"type": "number", "exclusiveMinimum": 0, "description": "Dollar amount to invest (or use `quantity`)"},
                    "note": {"type": "string", "maxLength": 500, "description": "Optional thesis/note stored in the trade log"}
                }),
                &["symbol"],
            ),
            false,
            false,
            false,
            true,
        ),
        tool(
            "paper_sell",
            "Paper Sell (Simulated)",
            "Simulate selling shares in the paper portfolio at the live Robinhood bid (fallback: last trade). Omit `quantity` to sell the entire position. No shorting; no real order is placed.",
            schema(
                json!({
                    "symbol": {"type": "string", "description": "US-listed ticker"},
                    "quantity": {"type": "number", "exclusiveMinimum": 0, "description": "Shares to sell; omit to sell all"},
                    "note": {"type": "string", "maxLength": 500}
                }),
                &["symbol"],
            ),
            false,
            false,
            false,
            true,
        ),
        tool(
            "paper_portfolio",
            "Paper Portfolio",
            "Show the local simulated portfolio marked to live Robinhood quotes: cash, positions with avg cost and unrealized P&L, weights, realized P&L, total equity and return %. Falls back to cost basis with a warning if a quote fails.",
            schema(json!({}), &[]),
            true,
            false,
            true,
            true,
        ),
        tool(
            "paper_history",
            "Paper Trade History",
            "List simulated trades newest first plus realized P&L statistics. Read-only view of the local paper ledger.",
            schema(
                json!({
                    "limit": {"type": "integer", "minimum": 1, "maximum": 200, "default": 50}
                }),
                &[],
            ),
            true,
            false,
            true,
            false,
        ),
        tool(
            "paper_reset",
            "Reset Paper Account",
            "Reset the simulated paper account: clears positions and trade history and restores cash to `initial_cash` (default 100000). Does not affect any real brokerage account.",
            schema(
                json!({
                    "initial_cash": {"type": "number", "minimum": 100, "maximum": 1000000000, "default": 100000}
                }),
                &[],
            ),
            false,
            true,
            true,
            false,
        ),
        tool(
            "daily_playbook",
            "7 Plays — Daily Trade Slate",
            "Get the daily 7 Plays slate: up to seven reviewed, conditional stock/ETF swing-trade plans (with a 3/2/2 split across US/Eastern morning, midday and afternoon entry windows). Each play includes a thesis, entry zone or breakout trigger, stop loss, target 1 (sell 50%), target 2 (runner), ~1%-risk sizing example, confirmation/invalidation rules, a day-by-day management plan and a hard exit within 7 calendar days, plus StockTwits sentiment and catalyst headlines. Generates and saves the session's slate (JSON + standalone HTML under ~/.investor-mcp/playbooks) when missing; refresh=true rebuilds today's/next-session slate. Includes live status and an IF FLAT / IF IN action per play, and a paper_buy hint. Research only — no real orders.",
            schema(
                json!({
                    "refresh": {"type": "boolean", "default": false, "description": "Rebuild the slate instead of returning the saved one for this session"}
                }),
                &[],
            ),
            false,
            false,
            true,
            true,
        ),
        tool(
            "play_review",
            "Review 7 Plays vs Live Quotes",
            "Check the saved 7 Plays slate against latest public Robinhood quotes and the US/Eastern clock. Returns per-play status (SCHEDULED, UPCOMING, WAIT_TRIGGER, WAIT_PULLBACK, BELOW_ZONE, IN_ZONE, ENTRY_TRIGGERED, TARGET_1_HIT, TARGET_2_HIT, STOP_HIT, WINDOW_CLOSED), a concrete IF FLAT / IF IN action for now, and distances to stop/targets. Read-only; does not place orders. Run daily_playbook first if no slate exists for the session.",
            schema(json!({}), &[]),
            true,
            false,
            true,
            true,
        ),
        tool(
            "list_models",
            "List AI Research Models",
            "Show the optional AI research providers available for researching the 7 Plays or proposing new strategies: Muse 1.1 (Meta, default muse-ember-1.1), xAI (Grok), Perplexity (live web search + citations), and OpenCode Go (default deepseek-v4.1-flash). Reports configured status, key source (environment variable name or local secrets file; key values are never shown), effective model/base URL and web support. Add keys only via CLI: investor-mcp models set-key <muse|xai|perplexity|opencode> (hidden prompt) or env MUSE_API_KEY / XAI_API_KEY / PERPLEXITY_API_KEY / OPENCODE_API_KEY.",
            schema(json!({}), &[]),
            true,
            false,
            true,
            false,
        ),
        tool(
            "research_playbook",
            "AI Research on the 7 Plays",
            "Have the configured AI models (Muse 1.1, xAI, Perplexity) research today's 7 Plays slate: per-play verdict (CONFIRM/CAUTION/AVOID), confidence, concise summary, key risks and catalysts/news, model overall take, one new strategy idea per model, consensus per play (ties break toward the more cautious verdict) and citations where the provider returns them. Saves results to playbooks/{date}.research.json/.md and re-renders the HTML cards with AI verdicts. Requires at least one API key (see list_models); optional and cached unless refresh=true. AI output can be wrong or stale — verify facts and citations. Never places orders.",
            schema(
                json!({
                    "models": {"type": "array", "items": {"type": "string"}, "minItems": 1, "maxItems": 3, "description": "Providers to ask, e.g. [\"xai\",\"perplexity\",\"muse\"] (aliases grok/meta accepted). Default: all providers with configured keys."},
                    "refresh": {"type": "boolean", "default": false, "description": "Ask the models again instead of reusing cached research for the same slate"},
                    "web": {"type": "boolean", "default": true, "description": "Enable provider-side web search where supported (currently Perplexity, which returns citations; xAI and Muse use model knowledge only — xAI legacy search is deprecated)"}
                }),
                &[],
            ),
            false,
            false,
            false,
            true,
        ),
        tool(
            "ask_models",
            "Ask AI Models",
            "Ask the configured AI research models (Muse 1.1, xAI, Perplexity) a free-form question about markets, a ticker, the 7 Plays slate, or any research topic. By default includes the current saved 7 Plays slate + regime as grounding context (when one exists). Returns each model's answer, latency, usage and any citations. Read-only and unsaved; verify facts/citations. Requires configured provider keys.",
            schema(
                json!({
                    "prompt": {"type": "string", "minLength": 1, "description": "Question or research request"},
                    "models": {"type": "array", "items": {"type": "string"}, "minItems": 1, "maxItems": 3, "description": "Providers to ask (default: all with keys configured)"},
                    "web": {"type": "boolean", "default": true, "description": "Enable provider-side web search where supported (currently Perplexity; xAI/Muse use model knowledge only)"},
                    "include_playbook_context": {"type": "boolean", "default": true, "description": "Include the saved 7 Plays slate + market regime as grounding context"}
                }),
                &["prompt"],
            ),
            true,
            false,
            false,
            true,
        ),
        tool(
            "model_strategy",
            "Ask Models for a New Strategy",
            "Ask the configured AI models (Muse 1.1, xAI, Perplexity) to propose a new, concrete, rules-based 1-7 day swing-trading strategy for US stocks/ETFs (or refine an idea you supply): edge hypothesis, universe/filters, entry trigger + ET timing window, stop/risk, targets and 7-day exit, sizing, invalidation and pseudocode. Includes the current 7 Plays slate as context so proposals complement it. Returns each model's proposal, citations, usage. Read-only and unsaved; not investment advice or a guarantee. Requires configured provider keys.",
            schema(
                json!({
                    "idea": {"type": "string", "description": "Optional rough idea or focus to refine into a testable strategy; omit for a fresh proposal that complements today's slate"},
                    "models": {"type": "array", "items": {"type": "string"}, "minItems": 1, "maxItems": 3, "description": "Providers to ask (default: all with keys configured)"},
                    "web": {"type": "boolean", "default": true, "description": "Enable provider-side web search where supported (currently Perplexity; xAI/Muse use model knowledge only)"}
                }),
                &[],
            ),
            true,
            false,
            false,
            true,
        ),
        tool(
            "daily_mover_playbook",
            "Daily Mover Slate — Same-Session $1–4+ Swings",
            "Generate or load the Daily Mover strategy slate for today's/next US session: up to 7 common stocks with repeated $1–4+ daily dollar ranges (20-day average range, count of $1+ days, dollar-volume liquidity) traded as same-session plays across morning/midday/afternoon ET windows. Styles: BREAKOUT_POP (buy-stop above prior high), DIP_BUY (buy-limit dip), RANGE_SCALP (lower-band limit). Each play has entry/stop/targets (1.5R/2.5R), 1%-risk sizing, a hard exit by 15:50 ET on the SAME session (no overnight hold), live review, mover metrics, sentiment/catalysts, a paper hint and shadow-performance tracking. Saves JSON + HTML under strategies/daily_mover. Research only — no real orders.",
            schema(
                json!({"refresh": {"type": "boolean", "default": false, "description": "Rebuild the slate instead of returning the saved one for this session"}}),
                &[],
            ),
            false,
            false,
            true,
            true,
        ),
        tool(
            "ride_sell_playbook",
            "Ride & Sell Slate — Pre-Earnings Run-Up",
            "Generate or load the Ride & Sell strategy slate for today's/next US session: up to 7 common stocks reporting earnings in 2–21 days that are in a constructive, gradually climbing pre-earnings drift (SMA/RSI/momentum/up-day consistency/volume filters). Each play buys a controlled pullback zone in an assigned ET window, rides strength, sells 50% at target 1 (1.5R), moves the stop to breakeven, targets 2.5R, and MUST exit the remainder by 15:40 ET on exit_by — the last safe session before the earnings release (earnings-day close for after-close reports, prior session for before-open/unknown). Includes earnings metadata (date, timing, estimated/verified, days away), management plan, live review, shadow performance and JSON + HTML saved under strategies/ride_sell. Research only — no real orders and never holds through the binary event as part of the plan.",
            schema(
                json!({"refresh": {"type": "boolean", "default": false, "description": "Rebuild the slate instead of returning the saved one for this session"}}),
                &[],
            ),
            false,
            false,
            true,
            true,
        ),
        tool(
            "smalls_playbook",
            "Smalls Slate — $1–$5 Small-Risk Test Plays",
            "Generate or load the Smalls strategy slate for today's/next US session: up to 5 liquid US common stocks priced $1.00–$5.00 (20-day average dollar volume >= $1M and average daily range >= 2.5%), using dip-buy, breakout and range-bounce entry styles. Deliberately tiny test sizing: whole shares capped at $50 risk at the stop and $100 position value per play, sold 50% at target 1 and exited by 15:50 ET next session (about a 24-hour cycle). Includes entry/stop/targets, management plan, sentiment/catalysts, Trade Intelligence review, live review, paper hint and shadow-performance tracking. Saves JSON + HTML under strategies/smalls. Research only — no real orders.",
            schema(
                json!({"refresh": {"type": "boolean", "default": false, "description": "Rebuild the slate instead of returning the saved one for this session"}}),
                &[],
            ),
            false,
            false,
            true,
            true,
        ),
        tool(
            "mind_move_playbook",
            "Mind Move Slate — Daily Idea from the Mind Map & LLMs",
            "Generate or load the Mind Move slate for today's/next US session: one to three daily ideas for a 24-hour cycle. Configured AI providers (Muse, xAI, Perplexity, OpenCode Go) are asked to pick candidates grounded in the trading knowledge map, account size and price cap; if no AI key answers or picks are unusable, the local knowledge-map mind (rules + own-history replay) fills in so the daily cycle still has an idea. Every pick is built from live public data (buy-limit entry, stop 1.5 ATR, targets 1.5R/2.5R, hard exit 15:50 ET on exit_by) and reviewed by Trade Intelligence; ADJUST/NO_GO picks stay visible for reading while the AI Stock Manager acts only on GO. Saves JSON + HTML under strategies/mind_move. Research only — LLM output can be wrong; no real orders.",
            schema(
                json!({"refresh": {"type": "boolean", "default": false, "description": "Rebuild the slate instead of returning the saved one for this session"}}),
                &[],
            ),
            false,
            false,
            true,
            true,
        ),
        tool(
            "strategy_summary",
            "Strategy Performance Summary (Shadow-Tracked)",
            "Show shadow-tracked performance for all strategies — 7 Plays, Daily Mover, Ride & Sell, Smalls and Mind Move — even if you never took a play. Every generated play is recorded append-only per strategy and evaluated against public daily bars (entry only on its session day, stop-first conservative ordering, 50% at target 1, stop to breakeven, remainder at target 2 or exit_by close, no fees/slippage). Returns per-strategy and overall metrics (plays tracked, pending, no entry, entered, open, closed, trigger rate, win rate, avg R, total R, avg win/loss R, profit factor, best/worst R, hypothetical account % and $ at 1% risk per play), recent tracked plays, current slate status and the saved summary HTML path. Writes the ledger/summary HTML locally; no real orders.",
            schema(json!({}), &[]),
            false,
            false,
            true,
            true,
        ),
        tool(
            "trade_check",
            "Check a Trade Idea",
            "Judge a trade against the sourced trading knowledge map, replay the same plan on the stock's own daily history, look for earnings and news inside the holding window, and research it live with Perplexity when a key is configured. **A ticker alone is enough**: pass `text` as \"R\" (or `symbol` with no prices) and it scans every knowledge-map strategy for setups that line up on that stock right now, adds saved slate plays mentioning it, builds a live-data candidate plan, and lets the trade mind (rules, history, AI) take a crack at it. If you do give entry/target (and optional stop/shares/holding time), it checks your specific plan and returns GO, ADJUST or NO_GO with every check explained plus a better-tested version when one exists. AI research can lower a rating, never raise it. Research only: never places orders.",
            schema(
                json!({
                    "text": {"type": "string", "maxLength": 500, "description": "A ticker alone (e.g. \"R\" or \"check R\") to ask which strategies line up, or plain English trade, e.g. \"buy 50 AAPL at 190, sell at 192.50, stop 188.75\". Separate fields override it."},
                    "symbol": {"type": "string", "description": "Ticker, e.g. R (entry/target optional: with no prices the tool scans strategies)"},
                    "entry": {"type": "number", "description": "Buy price (optional; omit with target to scan strategies for a ticker)"},
                    "target": {"type": "number", "description": "Sell price (optional; omit with entry to scan strategies for a ticker)"},
                    "stop": {"type": "number", "description": "Stop-loss price. Default: one average daily range below entry (or 1.5 ATR in a ticker scan)"},
                    "shares": {"type": "number"},
                    "hold_sessions": {"type": "integer", "minimum": 1, "maximum": 20, "default": 2, "description": "Trading sessions held, counting the entry day. 2 is about 24 hours"},
                    "account": {"type": "number", "description": "Account size in dollars, for the risk and position-size checks"},
                    "risk_pct": {"type": "number", "default": 1, "description": "Percent of the account to risk, at most 2"},
                    "setup": {"type": "string", "enum": ["limit", "breakout"], "description": "limit buys at or below entry; breakout buys only if price rises to entry"},
                    "ai": {"type": "boolean", "default": true, "description": "Use Perplexity live research (costs API credit)"}
                }),
                &[],
            ),
            true,
            false,
            true,
            true,
        ),
        tool(
            "trade_ideas",
            "Find Swing Trade Ideas",
            "Scan liquid stocks for knowledge-map setups that are live now and fit a dollar move (default $1-3 per share within about 24 hours). Only setups that made money when replayed on that stock's own history survive, then the best are checked for earnings, news and live Perplexity research. Can return no ideas. Each idea is recorded in the shadow-performance ledger. Research only: never places orders.",
            schema(
                json!({
                    "min_move": {"type": "number", "default": 1, "description": "Smallest target in dollars per share"},
                    "max_move": {"type": "number", "default": 3, "description": "Largest target in dollars per share"},
                    "max_hold_sessions": {"type": "integer", "minimum": 1, "maximum": 20, "default": 3},
                    "symbols": {"type": "array", "items": {"type": "string"}, "minItems": 1, "maxItems": 80, "description": "Default: about 190 liquid stocks across every sector"},
                    "max_price": {"type": "number", "description": "Highest share price. Default: a price the account can buy five shares of within 25% of its value"},
                    "account": {"type": "number"},
                    "risk_pct": {"type": "number", "default": 1},
                    "top": {"type": "integer", "minimum": 1, "maximum": 5, "default": 3},
                    "ai": {"type": "boolean", "default": true, "description": "Use Perplexity live research, plus blind second opinions from Muse and Grok when configured (costs API credit)"}
                }),
                &[],
            ),
            false,
            false,
            true,
            true,
        ),
        tool(
            "trading_knowledge",
            "Trading Knowledge Map",
            "The sourced knowledge map behind trade_check and trade_ideas: branches, claims, reasons, sources, caveats, the exact rule each node applies, and the strategies with their conditions. Includes any user files in ~/.investor-mcp/knowledge.",
            schema(json!({}), &[]),
            true,
            false,
            true,
            false,
        ),
    ]
}

// ---------- argument helpers ----------

fn non_empty_str(args: &Value, key: &str) -> Result<String, String> {
    match args.get(key) {
        Some(Value::String(s)) if !s.trim().is_empty() => Ok(s.trim().to_string()),
        Some(Value::String(_)) => Err(format!("`{key}` must not be empty")),
        Some(_) => Err(format!("`{key}` must be a string")),
        None => Err(format!("missing required argument `{key}`")),
    }
}

fn opt_str(args: &Value, key: &str) -> Result<Option<String>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => {
            let t = s.trim();
            if t.is_empty() {
                Ok(None)
            } else {
                Ok(Some(t.to_string()))
            }
        }
        Some(_) => Err(format!("`{key}` must be a string")),
    }
}

fn opt_f64(args: &Value, key: &str) -> Result<Option<f64>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => as_f64(v)
            .map(Some)
            .ok_or_else(|| format!("`{key}` must be a number")),
    }
}

fn req_f64(args: &Value, key: &str) -> Result<f64, String> {
    opt_f64(args, key)?.ok_or_else(|| format!("missing required argument `{key}`"))
}

fn in_range(name: &str, value: f64, min: f64, max: f64) -> Result<f64, String> {
    if value.is_finite() && value >= min && value <= max {
        Ok(value)
    } else {
        Err(format!("`{name}` must be between {min} and {max}"))
    }
}

fn opt_usize(
    args: &Value,
    key: &str,
    min: usize,
    max: usize,
    default: usize,
) -> Result<usize, String> {
    match opt_f64(args, key)? {
        None => Ok(default),
        Some(v) => {
            if v.fract() != 0.0 || v < min as f64 || v > max as f64 {
                Err(format!(
                    "`{key}` must be an integer between {min} and {max}"
                ))
            } else {
                Ok(v as usize)
            }
        }
    }
}

fn opt_bool(args: &Value, key: &str) -> Result<Option<bool>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(Value::String(s)) if s.eq_ignore_ascii_case("true") => Ok(Some(true)),
        Some(Value::String(s)) if s.eq_ignore_ascii_case("false") => Ok(Some(false)),
        Some(_) => Err(format!("`{key}` must be a boolean")),
    }
}

fn opt_str_list(
    args: &Value,
    key: &str,
    min: usize,
    max: usize,
) -> Result<Option<Vec<String>>, String> {
    let v = match args.get(key) {
        None | Some(Value::Null) => return Ok(None),
        Some(v) => v,
    };
    let raw: Vec<String> = match v {
        Value::String(s) => vec![s.clone()],
        Value::Array(arr) => {
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                match item.as_str() {
                    Some(s) => out.push(s.to_string()),
                    None => return Err(format!("`{key}` must be an array of strings")),
                }
            }
            out
        }
        _ => return Err(format!("`{key}` must be an array of strings")),
    };
    let cleaned: Vec<String> = raw
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if cleaned.len() < min || cleaned.len() > max {
        return Err(format!(
            "`{key}` must contain between {min} and {max} non-empty strings"
        ));
    }
    Ok(Some(cleaned))
}

fn opt_num_list(
    args: &Value,
    key: &str,
    min: usize,
    max: usize,
) -> Result<Option<Vec<f64>>, String> {
    let v = match args.get(key) {
        None | Some(Value::Null) => return Ok(None),
        Some(v) => v,
    };
    let arr = v
        .as_array()
        .ok_or_else(|| format!("`{key}` must be an array of numbers"))?;
    if arr.len() < min || arr.len() > max {
        return Err(format!(
            "`{key}` must contain between {min} and {max} numbers"
        ));
    }
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let x = as_f64(item).ok_or_else(|| format!("`{key}` must be an array of numbers"))?;
        out.push(x);
    }
    Ok(Some(out))
}

fn normalize_symbols(raw: &[String]) -> Result<Vec<String>, String> {
    raw.iter().map(|s| normalize_symbol(s)).collect()
}

impl Ctx {
    pub fn new(cfg: Config) -> Self {
        let http = HttpClient::new(cfg.http_timeout_secs);
        Ctx { cfg, http }
    }

    pub fn call(&self, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "robinhood_quote" => self.robinhood_quote(args),
            "robinhood_instrument" => self.robinhood_instrument(args),
            "robinhood_movers" => self.robinhood_movers(args),
            "robinhood_history" => self.robinhood_history(args),
            "robinhood_option_expirations" => self.robinhood_option_expirations(args),
            "robinhood_trading_status" => self.robinhood_trading_status(),
            "stock_analysis" => self.stock_analysis(args),
            "stock_scanner" => self.stock_scanner(args),
            "options_calculator" => self.options_calculator(args),
            "backtest" => self.backtest(args),
            "risk_analysis" => self.risk_analysis(args),
            "position_size" => self.position_size(args),
            "polymarket_scan" => self.polymarket_scan(args),
            "polymarket_orderbook" => self.polymarket_orderbook(args),
            "kalshi_scan" => self.kalshi_scan(args),
            "stocktwits_sentiment" => self.stocktwits_sentiment(args),
            "market_pulse" => self.market_pulse(args),
            "catalyst_scan" => self.catalyst_scan(args),
            "paper_buy" => self.paper_buy(args),
            "paper_sell" => self.paper_sell(args),
            "paper_portfolio" => self.paper_portfolio(),
            "paper_history" => self.paper_history(args),
            "paper_reset" => self.paper_reset(args),
            "daily_playbook" => self.daily_playbook(args),
            "play_review" => self.play_review(),
            "list_models" => self.list_models(),
            "research_playbook" => self.research_playbook(args),
            "ask_models" => self.ask_models(args),
            "model_strategy" => self.model_strategy(args),
            "daily_mover_playbook" => self.strategy_slate(args, "daily_mover"),
            "ride_sell_playbook" => self.strategy_slate(args, "ride_sell"),
            "smalls_playbook" => self.strategy_slate(args, "smalls"),
            "mind_move_playbook" => self.strategy_slate(args, "mind_move"),
            "strategy_summary" => self.strategy_summary(),
            "trade_check" => self.trade_check(args),
            "trade_ideas" => self.trade_ideas(args),
            "trading_knowledge" => serde_json::to_value(crate::knowledge::load(&self.cfg))
                .map_err(|e| format!("could not read the knowledge map: {e}")),
            other => Err(format!("unknown tool '{other}'")),
        }
    }

    fn rh(&self) -> &str {
        &self.cfg.robinhood_base
    }

    fn robinhood_quote(&self, args: &Value) -> Result<Value, String> {
        let symbols = opt_str_list(args, "symbols", 1, 20)?
            .ok_or_else(|| "missing required argument `symbols`".to_string())?;
        let (quotes, missing) = robinhood::quotes(&self.http, self.rh(), &symbols)?;
        Ok(json!({
            "source": "Robinhood public quotes (no login)",
            "as_of": now_iso(),
            "quotes": quotes.iter().map(|q| q.to_json()).collect::<Vec<_>>(),
            "missing": missing,
        }))
    }

    fn robinhood_instrument(&self, args: &Value) -> Result<Value, String> {
        let query = non_empty_str(args, "query")?;
        let limit = opt_usize(args, "limit", 1, 10, 5)?;
        let results = robinhood::instrument_search(&self.http, self.rh(), &query, limit)?;
        Ok(json!({
            "source": "Robinhood public instruments",
            "query": query,
            "returned": results.len(),
            "results": results,
        }))
    }

    fn robinhood_movers(&self, args: &Value) -> Result<Value, String> {
        let direction = opt_str(args, "direction")?.unwrap_or_else(|| "up".into());
        if direction != "up" && direction != "down" {
            return Err("`direction` must be 'up' or 'down'".into());
        }
        let limit = opt_usize(args, "limit", 1, 10, 10)?;
        let movers = robinhood::movers(&self.http, self.rh(), &direction, limit)?;
        Ok(json!({
            "source": "Robinhood public S&P 500 movers",
            "direction": direction,
            "as_of": now_iso(),
            "returned": movers.len(),
            "movers": movers,
        }))
    }

    fn robinhood_history(&self, args: &Value) -> Result<Value, String> {
        let symbol = normalize_symbol(&non_empty_str(args, "symbol")?)?;
        let interval = opt_str(args, "interval")?.unwrap_or_else(|| "day".into());
        let span = opt_str(args, "span")?.unwrap_or_else(|| "year".into());
        let limit = opt_usize(args, "limit", 1, 500, 60)?;
        let bars = robinhood::history(&self.http, self.rh(), &symbol, &interval, &span)?;
        let total = bars.len();
        let start = total.saturating_sub(limit);
        let tail = &bars[start..];
        Ok(json!({
            "source": "Robinhood public historicals (regular hours)",
            "symbol": symbol,
            "interval": interval,
            "span": span,
            "total_bars": total,
            "returned": tail.len(),
            "first_date": bars.first().map(|b| b.date.clone()),
            "last_date": bars.last().map(|b| b.date.clone()),
            "bars": tail,
            "note": "Returned bars are the most recent `limit` bars in chronological order.",
        }))
    }

    fn robinhood_option_expirations(&self, args: &Value) -> Result<Value, String> {
        let symbol = normalize_symbol(&non_empty_str(args, "symbol")?)?;
        robinhood::option_expirations(&self.http, self.rh(), &symbol)
    }

    fn robinhood_trading_status(&self) -> Result<Value, String> {
        robinhood::trading_status(&self.http, &self.cfg.robinhood_mcp_url)
    }

    fn stock_analysis(&self, args: &Value) -> Result<Value, String> {
        let symbol = normalize_symbol(&non_empty_str(args, "symbol")?)?;
        let quote = robinhood::quote(&self.http, self.rh(), &symbol)?;
        let bars = robinhood::history(&self.http, self.rh(), &symbol, "day", "year")?;
        let now = now_iso();
        let mut analysis = build_stock_analysis(&symbol, &quote, &bars, None, &now)?;
        match robinhood::fundamentals(&self.http, self.rh(), &symbol) {
            Ok(f) => {
                analysis["fundamentals"] = f;
            }
            Err(e) => {
                analysis["warnings"] = json!([format!("fundamentals unavailable: {e}")]);
            }
        }
        analysis["sources"] = json!([
            "Robinhood public quotes",
            "Robinhood public daily historicals (1 year, regular hours)",
            "Robinhood public fundamentals"
        ]);
        Ok(analysis)
    }

    fn stock_scanner(&self, args: &Value) -> Result<Value, String> {
        let symbols_arg = opt_str_list(args, "symbols", 1, 20)?;
        let include_flag = opt_bool(args, "include_movers")?;
        let include_movers = include_flag.unwrap_or(symbols_arg.is_none());
        let limit = opt_usize(args, "limit", 1, 20, 10)?;
        let min_edge = in_range(
            "min_edge",
            opt_f64(args, "min_edge")?.unwrap_or(0.0),
            0.0,
            100.0,
        )?;
        let mut warnings: Vec<String> = Vec::new();
        let mut syms: Vec<String> = match symbols_arg {
            Some(raw) => normalize_symbols(&raw)?,
            None => Vec::new(),
        };
        if include_movers {
            for dir in ["up", "down"] {
                match robinhood::movers(&self.http, self.rh(), dir, 10) {
                    Ok(list) => {
                        for m in list {
                            if let Some(s) = m.get("symbol").and_then(|x| x.as_str()) {
                                if let Ok(sym) = normalize_symbol(s) {
                                    syms.push(sym);
                                }
                            }
                        }
                    }
                    Err(e) => warnings.push(format!("movers ({dir}) unavailable: {e}")),
                }
            }
        }
        if syms.is_empty() {
            syms = DEFAULT_SCAN_SYMBOLS.iter().map(|s| s.to_string()).collect();
            if include_movers {
                warnings
                    .push("movers returned no symbols; using the default liquid watchlist".into());
            }
        }
        let mut seen = HashSet::new();
        syms.retain(|s| seen.insert(s.clone()));
        syms.truncate(20);
        let (quotes, missing) = robinhood::quotes(&self.http, self.rh(), &syms)?;
        let qmap: HashMap<String, robinhood::Quote> =
            quotes.into_iter().map(|q| (q.symbol.clone(), q)).collect();
        let as_of = now_iso();
        let mut picks: Vec<Value> = Vec::new();
        let mut errors: Vec<Value> = missing
            .iter()
            .map(|m| json!({"symbol": m, "error": "no public Robinhood quote (missing or unsupported)"}))
            .collect();
        for sym in &syms {
            let Some(q) = qmap.get(sym) else {
                continue;
            };
            match robinhood::history(&self.http, self.rh(), sym, "day", "year") {
                Ok(bars) => match build_stock_analysis(sym, q, &bars, None, &as_of) {
                    Ok(a) => picks.push(json!({
                        "symbol": sym,
                        "price": a["price"],
                        "daily_change_pct": a["daily_change_pct"],
                        "edge_score": a["edge_score"],
                        "signal": a["signal"],
                        "direction": a["direction"],
                        "setup": a["setup"],
                        "rsi14": a["rsi14"],
                        "return_1mo_pct": a["momentum"]["return_1mo_pct"],
                        "return_3mo_pct": a["momentum"]["return_3mo_pct"],
                        "volume_ratio": a["volume"]["ratio"],
                        "volatility_annualized_pct": a["volatility_annualized_pct"],
                        "range_52w_position": a["range_52w"]["position"],
                        "trend_stack": a["trend"]["stack"],
                    })),
                    Err(e) => errors.push(json!({"symbol": sym, "error": e})),
                },
                Err(e) => errors.push(json!({"symbol": sym, "error": e})),
            }
        }
        if picks.is_empty() && !errors.is_empty() {
            return Err(format!(
                "stock scan produced no results ({} errors); first error: {}",
                errors.len(),
                errors[0]["error"].as_str().unwrap_or("unknown")
            ));
        }
        picks.sort_by(|a, b| {
            b["edge_score"]
                .as_f64()
                .unwrap_or(0.0)
                .partial_cmp(&a["edge_score"].as_f64().unwrap_or(0.0))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let scored = picks.len();
        picks.retain(|p| p["edge_score"].as_f64().unwrap_or(0.0) >= min_edge);
        picks.truncate(limit);
        let mut out = json!({
            "as_of": as_of,
            "universe_size": syms.len(),
            "scanned": scored,
            "returned": picks.len(),
            "min_edge": min_edge,
            "include_movers": include_movers,
            "picks": picks,
            "errors": errors,
            "scoring": "0-100 momentum/trend/volume composite (see stock_analysis score_breakdown); ranked by edge_score descending.",
            "note": "Heuristic technical screen, not a forecast or investment advice. Scan uses 1 year of daily bars and no fundamentals to keep requests low.",
        });
        if !warnings.is_empty() {
            out["warnings"] = json!(warnings);
        }
        Ok(out)
    }

    fn options_calculator(&self, args: &Value) -> Result<Value, String> {
        let spot = req_f64(args, "spot")?;
        let strike = req_f64(args, "strike")?;
        if !(spot > 0.0 && spot.is_finite()) || !(strike > 0.0 && strike.is_finite()) {
            return Err("`spot` and `strike` must be positive numbers".into());
        }
        let days = match opt_f64(args, "days_to_expiry")? {
            Some(d) => d,
            None => match opt_str(args, "expiry")? {
                Some(exp) => {
                    let d = days_until_date(&exp, now_unix()).ok_or_else(|| {
                        "`expiry` must be a date in YYYY-MM-DD format".to_string()
                    })?;
                    if d < 0 {
                        return Err(format!("`expiry` {exp} is in the past"));
                    }
                    d as f64
                }
                None => return Err("provide `days_to_expiry` or `expiry` (YYYY-MM-DD)".into()),
            },
        };
        let days = in_range("days_to_expiry", days, 0.0, 3650.0)?;
        let vol = in_range(
            "volatility",
            opt_f64(args, "volatility")?.unwrap_or(0.30),
            0.0001,
            5.0,
        )?;
        let r = in_range(
            "risk_free_rate",
            opt_f64(args, "risk_free_rate")?.unwrap_or(0.04),
            -0.05,
            0.25,
        )?;
        let q = in_range(
            "dividend_yield",
            opt_f64(args, "dividend_yield")?.unwrap_or(0.0),
            -0.05,
            0.25,
        )?;
        let contracts = in_range(
            "contracts",
            opt_f64(args, "contracts")?.unwrap_or(1.0),
            0.01,
            10_000.0,
        )?;
        let option_type = opt_str(args, "option_type")?.unwrap_or_else(|| "both".into());
        if !["call", "put", "both"].contains(&option_type.as_str()) {
            return Err("`option_type` must be call, put or both".into());
        }
        let market_price = match opt_f64(args, "market_price")? {
            Some(m) if m > 0.0 && m.is_finite() => Some(m),
            Some(_) => return Err("`market_price` must be positive".into()),
            None => None,
        };
        let t = days / 365.0;
        let make = |is_call: bool| -> Result<Value, String> {
            evaluate_option(&OptionQuery {
                spot,
                strike,
                t_years: t,
                r,
                q,
                vol,
                is_call,
                market_price,
                contracts,
            })
        };
        let mut options = Map::new();
        match option_type.as_str() {
            "call" => {
                options.insert("call".into(), make(true)?);
            }
            "put" => {
                options.insert("put".into(), make(false)?);
            }
            _ => {
                options.insert("call".into(), make(true)?);
                options.insert("put".into(), make(false)?);
            }
        }
        let mut warnings: Vec<String> = Vec::new();
        if market_price.is_some() && option_type == "both" {
            warnings.push("`market_price` was applied to both call and put; use option_type=call or put when solving implied volatility.".into());
        }
        let mut inputs = input_echo(spot, strike, t, r, q, vol);
        inputs["contracts"] = json!(contracts);
        let mut out = json!({
            "inputs": inputs,
            "options": Value::Object(options),
            "note": "European Black-Scholes-Merton values; US equity options are American-style and can be worth more due to early exercise (especially puts and dividends). Theta is per calendar day, vega/rho per 1 percentage point. Not a quote or advice.",
        });
        if !warnings.is_empty() {
            out["warnings"] = json!(warnings);
        }
        Ok(out)
    }

    fn backtest(&self, args: &Value) -> Result<Value, String> {
        let symbol = normalize_symbol(&non_empty_str(args, "symbol")?)?;
        let strategy = opt_str(args, "strategy")?.unwrap_or_else(|| "sma_cross".into());
        let years = opt_usize(args, "years", 1, 5, 2)?;
        if years != 1 && years != 2 && years != 5 {
            return Err("`years` must be 1, 2 or 5".into());
        }
        let params = BacktestParams {
            strategy: strategy.clone(),
            fast: opt_usize(args, "fast", 2, 100, 20)?,
            slow: opt_usize(args, "slow", 3, 250, 50)?,
            rsi_period: opt_usize(args, "rsi_period", 2, 100, 14)?,
            rsi_buy: in_range(
                "rsi_buy",
                opt_f64(args, "rsi_buy")?.unwrap_or(30.0),
                1.0,
                99.0,
            )?,
            rsi_sell: in_range(
                "rsi_sell",
                opt_f64(args, "rsi_sell")?.unwrap_or(70.0),
                1.0,
                99.0,
            )?,
            momentum_lookback: opt_usize(args, "momentum_lookback", 2, 250, 60)?,
            fee_bps: in_range(
                "fee_bps",
                opt_f64(args, "fee_bps")?.unwrap_or(5.0),
                0.0,
                100.0,
            )?,
            initial_cash: in_range(
                "initial_cash",
                opt_f64(args, "initial_cash")?.unwrap_or(100_000.0),
                100.0,
                1e9,
            )?,
            risk_free_rate: in_range(
                "risk_free_rate",
                opt_f64(args, "risk_free_rate")?.unwrap_or(0.02),
                0.0,
                0.25,
            )?,
        };
        if params.strategy == "rsi_mean_reversion" && params.rsi_buy >= params.rsi_sell {
            return Err("rsi_buy must be less than rsi_sell".into());
        }
        let span = if years == 1 { "year" } else { "5year" };
        let mut bars = robinhood::history(&self.http, self.rh(), &symbol, "day", span)?;
        if years == 2 {
            let keep = 505;
            if bars.len() > keep {
                bars = bars[bars.len() - keep..].to_vec();
            }
        }
        let result = run_backtest(&bars, &params)?;
        let mut obj = result
            .as_object()
            .cloned()
            .ok_or_else(|| "internal error: backtest result was not an object".to_string())?;
        obj.insert("symbol".into(), json!(symbol));
        obj.insert("requested_years".into(), json!(years));
        obj.insert(
            "data".into(),
            json!({
                "source": "Robinhood public daily historicals (regular hours)",
                "bars": bars.len(),
                "first_date": bars.first().map(|b| b.date.clone()),
                "last_date": bars.last().map(|b| b.date.clone()),
            }),
        );
        Ok(Value::Object(obj))
    }

    fn risk_analysis(&self, args: &Value) -> Result<Value, String> {
        let symbols_arg = opt_str_list(args, "symbols", 1, 10)?;
        let weights_arg = opt_num_list(args, "weights", 1, 10)?;
        let benchmark =
            normalize_symbol(&opt_str(args, "benchmark")?.unwrap_or_else(|| "SPY".into()))?;
        let lookback = opt_usize(args, "lookback_days", 30, 1260, 252)?;
        let rf = in_range(
            "risk_free_rate",
            opt_f64(args, "risk_free_rate")?.unwrap_or(0.02),
            0.0,
            0.25,
        )?;
        let mut warnings: Vec<String> = Vec::new();
        let (symbols, weights, cash_weight, from_paper) = if let Some(raw_symbols) = symbols_arg {
            let syms = normalize_symbols(&raw_symbols)?;
            let weights = match weights_arg {
                Some(w) => {
                    if w.len() != syms.len() {
                        return Err("`weights` must have the same length as `symbols`".into());
                    }
                    if w.iter().any(|x| *x < 0.0) {
                        return Err("`weights` must be non-negative".into());
                    }
                    w
                }
                None => vec![1.0; syms.len()],
            };
            (syms, weights, 0.0, false)
        } else {
            if weights_arg.is_some() {
                return Err("`weights` requires `symbols`".into());
            }
            let state = PaperState::load(&self.cfg.home)?;
            if state.positions.is_empty() {
                return Err("no `symbols` provided and the paper portfolio has no positions; pass `symbols` or make a paper_buy first".into());
            }
            let syms: Vec<String> = state.positions.keys().cloned().collect();
            let mut qmap: HashMap<String, robinhood::Quote> = HashMap::new();
            match robinhood::quotes(&self.http, self.rh(), &syms) {
                Ok((qs, _missing)) => {
                    for q in qs {
                        qmap.insert(q.symbol.clone(), q);
                    }
                }
                Err(e) => warnings.push(format!(
                    "live quotes unavailable ({e}); paper weights fall back to cost basis"
                )),
            }
            let mut weights = Vec::with_capacity(syms.len());
            for s in &syms {
                let pos = &state.positions[s];
                let price = qmap.get(s).map(|q| q.price).unwrap_or(pos.avg_cost);
                weights.push((pos.quantity * price).max(0.0));
            }
            let mv: f64 = weights.iter().sum();
            let equity = state.cash + mv;
            let cash_weight = if equity > 0.0 {
                state.cash / equity
            } else {
                0.0
            };
            (syms, weights, cash_weight, true)
        };
        if symbols.len() > 10 {
            return Err("at most 10 symbols can be analyzed".into());
        }
        let span = if lookback > 252 { "5year" } else { "year" };
        let mut maps: Vec<HashMap<String, f64>> = Vec::with_capacity(symbols.len());
        let mut first_dates: Vec<String> = Vec::new();
        for (i, sym) in symbols.iter().enumerate() {
            let bars = robinhood::history(&self.http, self.rh(), sym, "day", span)
                .map_err(|e| format!("history for {sym} failed: {e}"))?;
            if i == 0 {
                first_dates = bars.iter().map(|b| b.date.clone()).collect();
            }
            maps.push(bars.into_iter().map(|b| (b.date, b.close)).collect());
        }
        let mut bench_map: Option<HashMap<String, f64>> = None;
        match robinhood::history(&self.http, self.rh(), &benchmark, "day", span) {
            Ok(bars) => {
                bench_map = Some(bars.into_iter().map(|b| (b.date, b.close)).collect());
            }
            Err(e) => warnings.push(format!("benchmark {benchmark} unavailable: {e}")),
        }
        let mut dates: Vec<String> = first_dates
            .into_iter()
            .filter(|d| {
                maps.iter().all(|m| m.contains_key(d))
                    && bench_map
                        .as_ref()
                        .map(|b| b.contains_key(d))
                        .unwrap_or(true)
            })
            .collect();
        let want = lookback + 1;
        if dates.len() > want {
            dates = dates[dates.len() - want..].to_vec();
        }
        if dates.len() < 21 {
            return Err(format!(
                "only {} overlapping daily bars across {} (need at least 21); try fewer symbols or a longer history",
                dates.len(),
                symbols.join(", ")
            ));
        }
        let rets: Vec<Vec<f64>> = maps
            .iter()
            .map(|m| {
                dates
                    .windows(2)
                    .map(|w| m[&w[1]] / m[&w[0]] - 1.0)
                    .collect()
            })
            .collect();
        let bench_rets: Option<Vec<f64>> = bench_map.as_ref().map(|bm| {
            dates
                .windows(2)
                .map(|w| bm[&w[1]] / bm[&w[0]] - 1.0)
                .collect()
        });
        let mut out = analyze_returns(&RiskInput {
            symbols: &symbols,
            weights: &weights,
            asset_returns: &rets,
            benchmark_returns: bench_rets.as_deref(),
            benchmark_symbol: &benchmark,
            cash_weight,
            risk_free_rate: rf,
        })?;
        out["data"] = json!({
            "source": "Robinhood public daily historicals (regular hours)",
            "from_date": dates.first(),
            "to_date": dates.last(),
            "observations": dates.len() - 1,
        });
        out["using_paper_portfolio"] = json!(from_paper);
        if !warnings.is_empty() {
            let mut all = out
                .get("warnings")
                .and_then(|w| w.as_array())
                .cloned()
                .unwrap_or_default();
            all.extend(warnings.into_iter().map(Value::String));
            out["warnings"] = json!(all);
        }
        Ok(out)
    }

    fn position_size(&self, args: &Value) -> Result<Value, String> {
        let account_size = req_f64(args, "account_size")?;
        let entry_price = req_f64(args, "entry_price")?;
        let stop_price = opt_f64(args, "stop_price")?;
        let atr = opt_f64(args, "atr")?;
        if stop_price.is_none() && atr.is_none() {
            return Err("provide `stop_price` or `atr`".into());
        }
        let direction = opt_str(args, "direction")?.unwrap_or_else(|| "long".into());
        if direction != "long" && direction != "short" {
            return Err("`direction` must be 'long' or 'short'".into());
        }
        let win_rate = opt_f64(args, "win_rate")?;
        let payoff_ratio = opt_f64(args, "payoff_ratio")?;
        if win_rate.is_some() != payoff_ratio.is_some() {
            return Err(
                "provide both `win_rate` and `payoff_ratio` for Kelly sizing, or neither".into(),
            );
        }
        position_size(&PositionSizeInput {
            account_size,
            entry_price,
            stop_price,
            atr,
            atr_multiplier: in_range(
                "atr_multiplier",
                opt_f64(args, "atr_multiplier")?.unwrap_or(2.0),
                0.1,
                10.0,
            )?,
            risk_pct: in_range(
                "risk_pct",
                opt_f64(args, "risk_pct")?.unwrap_or(1.0),
                0.01,
                100.0,
            )?,
            take_profit: opt_f64(args, "take_profit")?,
            win_rate,
            payoff_ratio,
            direction,
        })
    }

    fn polymarket_scan(&self, args: &Value) -> Result<Value, String> {
        let limit = opt_usize(args, "limit", 10, 500, 300)?;
        let top = opt_usize(args, "top", 1, 25, 10)?;
        let min_edge = in_range(
            "min_edge",
            opt_f64(args, "min_edge")?.unwrap_or(40.0),
            0.0,
            100.0,
        )?;
        let query = opt_str(args, "query")?;
        prediction::polymarket_scan(
            &self.http,
            &self.cfg.gamma_base,
            limit,
            top,
            min_edge,
            query.as_deref(),
            now_unix(),
        )
    }

    fn kalshi_scan(&self, args: &Value) -> Result<Value, String> {
        let pages = opt_usize(args, "pages", 1, 3, 1)?;
        let top = opt_usize(args, "top", 1, 25, 10)?;
        let min_edge = in_range(
            "min_edge",
            opt_f64(args, "min_edge")?.unwrap_or(25.0),
            0.0,
            100.0,
        )?;
        let query = opt_str(args, "query")?;
        prediction::kalshi_scan(
            &self.http,
            &self.cfg.kalshi_base,
            pages,
            top,
            min_edge,
            query.as_deref(),
            now_unix(),
        )
    }

    fn polymarket_orderbook(&self, args: &Value) -> Result<Value, String> {
        let token_id = opt_str(args, "token_id")?;
        let slug = opt_str(args, "slug")?;
        if token_id.is_none() && slug.is_none() {
            return Err("provide `token_id` or `slug`".into());
        }
        let outcome = opt_str(args, "outcome")?.unwrap_or_else(|| "YES".into());
        prediction::polymarket_orderbook(
            &self.http,
            &self.cfg.gamma_base,
            &self.cfg.clob_base,
            token_id.as_deref(),
            slug.as_deref(),
            Some(&outcome),
        )
    }

    fn stocktwits_sentiment(&self, args: &Value) -> Result<Value, String> {
        let symbol = non_empty_str(args, "symbol")?;
        let limit = opt_usize(args, "limit", 5, 30, 30)?;
        sentiment::stocktwits_sentiment(&self.http, &self.cfg.stocktwits_base, &symbol, limit)
    }

    fn market_pulse(&self, args: &Value) -> Result<Value, String> {
        let limit = opt_usize(args, "limit", 1, 10, 5)?;
        let mut warnings: Vec<String> = Vec::new();
        let mut sources = 0u32;
        let gainers = match robinhood::movers(&self.http, self.rh(), "up", limit) {
            Ok(m) => {
                sources += 1;
                m
            }
            Err(e) => {
                warnings.push(format!("Robinhood gainers unavailable: {e}"));
                Vec::new()
            }
        };
        let losers = match robinhood::movers(&self.http, self.rh(), "down", limit) {
            Ok(m) => {
                sources += 1;
                m
            }
            Err(e) => {
                warnings.push(format!("Robinhood losers unavailable: {e}"));
                Vec::new()
            }
        };
        let trending =
            match sentiment::stocktwits_trending(&self.http, &self.cfg.stocktwits_base, 30) {
                Ok(mut t) => {
                    sources += 1;
                    t.truncate(limit);
                    t
                }
                Err(e) => {
                    warnings.push(format!("StockTwits trending unavailable: {e}"));
                    Vec::new()
                }
            };
        if sources == 0 {
            return Err(format!(
                "all market pulse sources failed: {}",
                warnings.join(" | ")
            ));
        }
        let mut out = json!({
            "as_of": now_iso(),
            "gainers": gainers,
            "losers": losers,
            "social_trending": trending,
            "sources": [
                "Robinhood public S&P 500 movers",
                "StockTwits public trending symbols"
            ],
        });
        if !warnings.is_empty() {
            out["warnings"] = json!(warnings);
        }
        Ok(out)
    }

    fn catalyst_scan(&self, args: &Value) -> Result<Value, String> {
        let symbols_arg = opt_str_list(args, "symbols", 1, 8)?;
        let days = opt_usize(args, "days", 1, 14, 3)?;
        let limit_per_symbol = opt_usize(args, "limit_per_symbol", 1, 15, 8)?;
        let mut used_paper = false;
        let symbols: Vec<String> = match symbols_arg {
            Some(raw) => normalize_symbols(&raw)?,
            None => {
                let state = PaperState::load(&self.cfg.home)?;
                let syms: Vec<String> = state.positions.keys().cloned().collect();
                if !syms.is_empty() {
                    used_paper = true;
                }
                syms
            }
        };
        let mut out = news::scan_catalysts(
            &self.http,
            &self.cfg.google_news_base,
            &symbols,
            days as u32,
            limit_per_symbol,
            now_unix(),
        )?;
        out["used_paper_portfolio_symbols"] = json!(used_paper);
        if symbols.is_empty() {
            out["scope"] = json!("broad market (no symbols provided and paper portfolio is flat)");
        }
        Ok(out)
    }

    fn validate_note(args: &Value) -> Result<Option<String>, String> {
        let note = opt_str(args, "note")?;
        if let Some(n) = &note {
            if n.chars().count() > 500 {
                return Err("`note` must be at most 500 characters".into());
            }
        }
        Ok(note)
    }

    fn paper_buy(&self, args: &Value) -> Result<Value, String> {
        let symbol = normalize_symbol(&non_empty_str(args, "symbol")?)?;
        let quantity = opt_f64(args, "quantity")?;
        let notional = opt_f64(args, "notional")?;
        let note = Self::validate_note(args)?;
        match (quantity, notional) {
            (Some(q), None) if q > 0.0 => {}
            (None, Some(n)) if n > 0.0 => {}
            (Some(_), Some(_)) => {
                return Err("provide either `quantity` or `notional`, not both".into())
            }
            (None, None) => return Err("provide `quantity` or `notional`".into()),
            _ => return Err("`quantity`/`notional` must be positive".into()),
        }
        let mut state = PaperState::load(&self.cfg.home)?;
        let quote = robinhood::quote(&self.http, self.rh(), &symbol)?;
        let fill = if quote.ask > 0.0 {
            quote.ask
        } else {
            quote.price
        };
        let mut result = state.execute_buy(&symbol, quantity, notional, fill, note, now_iso())?;
        state.save(&self.cfg.home)?;
        result["live_quote"] = json!({
            "bid": round_to(quote.bid, 4),
            "ask": round_to(quote.ask, 4),
            "last": round_to(quote.price, 4),
            "updated_at": quote.updated_at,
            "fill_rule": "ask if available, otherwise last trade",
        });
        result["account"] = json!({
            "cash": round_to(state.cash, 2),
            "positions": state.positions.len(),
        });
        Ok(result)
    }

    fn paper_sell(&self, args: &Value) -> Result<Value, String> {
        let symbol = normalize_symbol(&non_empty_str(args, "symbol")?)?;
        let quantity = opt_f64(args, "quantity")?;
        if let Some(q) = quantity {
            if !(q > 0.0 && q.is_finite()) {
                return Err("`quantity` must be positive".into());
            }
        }
        let note = Self::validate_note(args)?;
        let mut state = PaperState::load(&self.cfg.home)?;
        if !state.positions.contains_key(&symbol) {
            return Err(format!("no paper position in {symbol} to sell"));
        }
        let quote = robinhood::quote(&self.http, self.rh(), &symbol)?;
        let fill = if quote.bid > 0.0 {
            quote.bid
        } else {
            quote.price
        };
        let mut result = state.execute_sell(&symbol, quantity, fill, note, now_iso())?;
        state.save(&self.cfg.home)?;
        result["live_quote"] = json!({
            "bid": round_to(quote.bid, 4),
            "ask": round_to(quote.ask, 4),
            "last": round_to(quote.price, 4),
            "updated_at": quote.updated_at,
            "fill_rule": "bid if available, otherwise last trade",
        });
        result["account"] = json!({
            "cash": round_to(state.cash, 2),
            "positions": state.positions.len(),
        });
        Ok(result)
    }

    fn paper_portfolio(&self) -> Result<Value, String> {
        let state = PaperState::load(&self.cfg.home)?;
        let syms: Vec<String> = state.positions.keys().cloned().collect();
        let mut quotes: HashMap<String, robinhood::Quote> = HashMap::new();
        let mut errors: HashMap<String, String> = HashMap::new();
        if !syms.is_empty() {
            match robinhood::quotes(&self.http, self.rh(), &syms) {
                Ok((qs, missing)) => {
                    for q in qs {
                        quotes.insert(q.symbol.clone(), q);
                    }
                    for m in missing {
                        errors.insert(m, "no public quote returned".into());
                    }
                }
                Err(e) => {
                    for s in &syms {
                        errors.insert(s.clone(), e.clone());
                    }
                }
            }
        }
        Ok(state.portfolio(&quotes, &errors, &now_iso()))
    }

    fn paper_history(&self, args: &Value) -> Result<Value, String> {
        let limit = opt_usize(args, "limit", 1, 200, 50)?;
        let state = PaperState::load(&self.cfg.home)?;
        Ok(state.history(limit))
    }

    fn paper_reset(&self, args: &Value) -> Result<Value, String> {
        let initial_cash = in_range(
            "initial_cash",
            opt_f64(args, "initial_cash")?.unwrap_or(DEFAULT_INITIAL_CASH),
            100.0,
            1e9,
        )?;
        let previous = PaperState::load(&self.cfg.home).ok();
        let state = paper::reset_state(initial_cash)?;
        state.save(&self.cfg.home)?;
        let mut out = json!({
            "status": "reset",
            "initial_cash": round_to(state.initial_cash, 2),
            "cash": round_to(state.cash, 2),
            "ts": now_iso(),
            "note": "Simulated paper account reset. No real brokerage account was touched.",
        });
        if let Some(prev) = previous {
            out["previous"] = json!({
                "positions_cleared": prev.positions.len(),
                "trades_cleared": prev.trades.len(),
                "cash_before": round_to(prev.cash, 2),
            });
        }
        Ok(out)
    }

    fn daily_playbook(&self, args: &Value) -> Result<Value, String> {
        let refresh = opt_bool(args, "refresh")?.unwrap_or(false);
        let b = playbook::load_or_generate(&self.cfg, &self.http, refresh, now_unix())?;
        Ok(json!({
            "generated_now": b.generated,
            "session_date": b.session_date,
            "playbook": b.playbook,
            "review": b.review,
            "research": b.research,
            "research_available": b.research.is_some(),
            "paths": {
                "json": b.json_path.display().to_string(),
                "html": b.html_path.display().to_string(),
                "research_json": crate::research::research_path(&self.cfg, &b.session_date).display().to_string(),
            },
            "note": "Conditional research plans, not investment advice. Entries may never trigger; honor stops and the 7-day time stop. No real orders are placed — use the paper_buy hint for a simulated fill or your broker (e.g. official Robinhood Trading MCP) with approval for real trades. Optional AI research (Muse 1.1 / xAI / Perplexity) is included when cached; run research_playbook or `investor-mcp research` to ask the models.",
        }))
    }

    fn play_review(&self) -> Result<Value, String> {
        let (session_date, _) = crate::util::next_session_date(now_unix());
        let (json_path, _) = playbook::playbook_paths(&self.cfg, &session_date);
        if !json_path.exists() {
            return Err(format!(
                "no 7 Plays slate exists yet for {session_date}; call daily_playbook (or run `investor-mcp playbook`) first"
            ));
        }
        let text = fs::read_to_string(&json_path)
            .map_err(|e| format!("could not read {}: {e}", json_path.display()))?;
        let pb: Value = serde_json::from_str(&text).map_err(|e| {
            format!(
                "playbook file {} is corrupt: {e}; regenerate with daily_playbook refresh=true",
                json_path.display()
            )
        })?;
        let review =
            playbook::review_playbook(&pb, &self.http, &self.cfg.robinhood_base, now_unix());
        let cached = crate::research::load_cached_research(&self.cfg, &pb);
        Ok(json!({
            "session_date": session_date,
            "review": review,
            "ai_research_available": cached.is_some(),
            "json_path": json_path.display().to_string(),
        }))
    }

    fn list_models(&self) -> Result<Value, String> {
        let mut status = crate::models::status(&self.cfg);
        status["note"] = json!("Keys are never shown, logged or returned. Add or rotate keys only via CLI: `investor-mcp models set-key <muse|xai|perplexity|opencode>` (hidden prompt), or env MUSE_API_KEY / MODEL_API_KEY / XAI_API_KEY / PERPLEXITY_API_KEY / OPENCODE_API_KEY. Check connectivity with `investor-mcp models test`. Optional AI research can be wrong; verify facts and citations.");
        Ok(status)
    }

    fn research_playbook(&self, args: &Value) -> Result<Value, String> {
        let models = opt_str_list(args, "models", 1, 3)?;
        let refresh = opt_bool(args, "refresh")?.unwrap_or(false);
        let web = opt_bool(args, "web")?.unwrap_or(true);
        let now = now_unix();
        let b = playbook::load_or_generate(&self.cfg, &self.http, false, now)?;
        let research = crate::research::ensure_research(
            &self.cfg,
            &b.playbook,
            models.as_deref(),
            web,
            refresh,
            now,
        )?;
        let html_path = playbook::save_html(&self.cfg, &b.playbook, &b.review, Some(&research))?;
        let cached = research["cached"].as_bool().unwrap_or(false);
        Ok(json!({
            "session_date": b.session_date,
            "research_cached": cached,
            "research": research,
            "research_path": crate::research::research_path(&self.cfg, &b.session_date).display().to_string(),
            "html_path": html_path.display().to_string(),
            "note": "AI research is optional input, can be wrong or stale, and may hallucinate; verify facts and citations before acting. Cached research is reused for the same slate unless refresh=true. No real orders are placed.",
        }))
    }

    fn ask_models(&self, args: &Value) -> Result<Value, String> {
        let prompt = non_empty_str(args, "prompt")?;
        let models = opt_str_list(args, "models", 1, 3)?;
        let web = opt_bool(args, "web")?.unwrap_or(true);
        let include_context = opt_bool(args, "include_playbook_context")?.unwrap_or(true);
        let now = now_unix();
        let pb = if include_context {
            playbook::load_existing(&self.cfg, now)
        } else {
            None
        };
        crate::research::ask_models(
            &self.cfg,
            &prompt,
            models.as_deref(),
            web,
            include_context,
            pb.as_ref(),
            now,
        )
    }

    fn model_strategy(&self, args: &Value) -> Result<Value, String> {
        let idea = opt_str(args, "idea")?;
        let models = opt_str_list(args, "models", 1, 3)?;
        let web = opt_bool(args, "web")?.unwrap_or(true);
        let now = now_unix();
        let pb = playbook::load_existing(&self.cfg, now);
        crate::research::strategy_models(
            &self.cfg,
            idea.as_deref(),
            models.as_deref(),
            web,
            pb.as_ref(),
            now,
        )
    }

    fn strategy_slate(&self, args: &Value, id: &str) -> Result<Value, String> {
        let refresh = opt_bool(args, "refresh")?.unwrap_or(false);
        let b =
            crate::strategies::load_or_generate(&self.cfg, &self.http, id, refresh, now_unix())?;
        Ok(json!({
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
            },
            "note": "Conditional research plans, not investment advice. Every generated play is recorded in the shadow-performance ledger whether or not you take it. No real orders are placed; use the paper_buy hint for a simulated trade or Robinhood's official Trading MCP with approval for real trades.",
        }))
    }

    fn trade_check(&self, args: &Value) -> Result<Value, String> {
        use crate::knowledge::Setup;
        use crate::orchestrator::{
            check_symbol_trade, check_trade, parse_idea, parse_symbol_only, TradeIdea,
        };
        let text = opt_str(args, "text")?.filter(|t| !t.trim().is_empty());
        let mut base: Option<TradeIdea> = None;
        let mut symbol_only: Option<String> = None;
        if let Some(t) = &text {
            if t.chars().count() > 500 {
                return Err("`text` must be at most 500 characters".into());
            }
            match parse_idea(t) {
                Ok(b) => base = Some(b),
                Err(e) => match parse_symbol_only(t) {
                    Ok(sym) => symbol_only = Some(sym),
                    Err(_) => return Err(e),
                },
            }
        }
        let explicit_symbol = opt_str(args, "symbol")?.filter(|s| !s.trim().is_empty());
        let symbol = explicit_symbol
            .or_else(|| base.as_ref().map(|b| b.symbol.clone()))
            .or(symbol_only)
            .ok_or_else(|| "missing `symbol` (or describe the trade in `text`)".to_string())?;
        let b = base.as_ref();
        let num = |key: &str, fallback: Option<f64>| -> Result<Option<f64>, String> {
            Ok(opt_f64(args, key)?.or(fallback))
        };
        let entry = num("entry", b.map(|b| b.entry))?;
        let target = num("target", b.map(|b| b.target))?;
        let stop = num("stop", b.and_then(|b| b.stop))?;
        let shares = num("shares", b.and_then(|b| b.shares))?;
        let account = num("account", b.and_then(|b| b.account))?;
        let hold = opt_usize(args, "hold_sessions", 1, 20, b.map_or(2, |b| b.hold))?;
        let risk_pct = opt_f64(args, "risk_pct")?.unwrap_or(1.0);
        let setup = match opt_str(args, "setup")?.as_deref() {
            None | Some("") => b.and_then(|b| b.setup),
            Some("limit") => Some(Setup::Limit),
            Some("breakout") => Some(Setup::Breakout),
            Some(_) => return Err("`setup` must be limit or breakout".into()),
        };
        let ai = opt_bool(args, "ai")?.unwrap_or(true);
        let result = match (entry, target) {
            (Some(entry), Some(target)) => {
                let idea = TradeIdea {
                    symbol,
                    entry,
                    target,
                    stop,
                    shares,
                    account,
                    hold,
                    risk_pct,
                    setup,
                };
                check_trade(&self.cfg, &self.http, &idea, ai, now_unix())
            }
            _ => check_symbol_trade(
                &self.cfg,
                &self.http,
                &symbol,
                account,
                Some(hold),
                risk_pct,
                ai,
                now_unix(),
            ),
        };
        let mut out = result?;
        // Keep the completed run locally so the History button can reopen it
        // without calling any AI provider again.
        if let Ok(meta) = crate::history::save_check(&self.cfg, args, &out) {
            if let Some(o) = out.as_object_mut() {
                o.insert("history_id".into(), meta["id"].clone());
                o.insert("history_saved_at".into(), meta["saved_at"].clone());
            }
        }
        Ok(out)
    }

    fn trade_ideas(&self, args: &Value) -> Result<Value, String> {
        let req = crate::orchestrator::IdeaRequest {
            symbols: opt_str_list(args, "symbols", 1, 80)?.unwrap_or_default(),
            min_move: opt_f64(args, "min_move")?.unwrap_or(1.0),
            max_move: opt_f64(args, "max_move")?.unwrap_or(3.0),
            max_hold: opt_usize(args, "max_hold_sessions", 1, 20, 3)?,
            account: opt_f64(args, "account")?,
            risk_pct: opt_f64(args, "risk_pct")?.unwrap_or(1.0),
            top: opt_usize(args, "top", 1, 5, 3)?,
            max_price: opt_f64(args, "max_price")?,
        };
        let ai = opt_bool(args, "ai")?.unwrap_or(true);
        crate::orchestrator::find_ideas(&self.cfg, &self.http, &req, ai, now_unix())
    }

    fn strategy_summary(&self) -> Result<Value, String> {
        let mut summary = crate::strategies::strategy_summary(&self.cfg, &self.http, now_unix())?;
        if let Some(obj) = summary.as_object_mut() {
            obj.insert(
                "summary_html".into(),
                json!(crate::strategies::summary_path(&self.cfg)
                    .display()
                    .to_string()),
            );
            obj.insert(
                "note".into(),
                json!("Shadow performance only — every generated play is simulated on daily bars whether or not you took it; hypothetical 1% risk per play, not your actual fills and not investment advice. No real orders."),
            );
        }
        Ok(summary)
    }
}
