//! investor-mcp — local-first market research, prediction-market scanning,
//! backtesting, risk analytics and paper trading exposed over MCP.
//!
//! Nothing in this crate places real trades. Public market data is fetched
//! read-only; paper trades are stored in a local simulated ledger.

#![recursion_limit = "512"]

pub mod analysis;
pub mod backtest;
pub mod cli;
pub mod config;
pub mod core;
pub mod core_html;
pub mod daily_mover;
pub mod dashboard;
pub mod dividend_html;
pub mod dividends;
pub mod guide;
pub mod history;
pub mod http;
pub mod indicators;
pub mod intelligence_html;
pub mod knowledge;
pub mod mcp;
pub mod mind_move;
pub mod models;
pub mod news;
pub mod options;
pub mod orchestrator;
pub mod paper;
pub mod performance;
pub mod playbook;
pub mod playbook_html;
pub mod prediction;
pub mod replay;
pub mod research;
pub mod ride_sell;
pub mod risk;
pub mod robinhood;
pub mod sentiment;
pub mod sites;
pub mod smalls;
pub mod strategies;
pub mod tools;
pub mod trading;
pub mod util;
