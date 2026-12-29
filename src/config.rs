//! Runtime configuration, overridable with environment variables (handy for tests).

use std::env;
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct Config {
    pub home: PathBuf,
    pub http_timeout_secs: u64,
    pub llm_timeout_secs: u64,
    pub cache_ttl_secs: u64,
    pub robinhood_base: String,
    pub robinhood_mcp_url: String,
    pub gamma_base: String,
    pub clob_base: String,
    pub kalshi_base: String,
    pub stocktwits_base: String,
    pub google_news_base: String,
    pub yahoo_base: String,
}

fn env_or(key: &str, default: &str) -> String {
    env::var(key)
        .ok()
        .map(|s| s.trim().trim_end_matches('/').to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| default.to_string())
}

fn env_u64(key: &str, default: u64) -> u64 {
    env::var(key)
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(default)
}

impl Config {
    pub fn from_env() -> Self {
        let home = env::var("INVESTOR_MCP_HOME")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                let base = env::var("HOME")
                    .map(PathBuf::from)
                    .unwrap_or_else(|_| PathBuf::from("."));
                base.join(".investor-mcp")
            });
        Config {
            home,
            http_timeout_secs: env_u64("INVESTOR_HTTP_TIMEOUT", 25).clamp(5, 120),
            llm_timeout_secs: env_u64("INVESTOR_LLM_TIMEOUT", 120).clamp(10, 600),
            cache_ttl_secs: env_u64("INVESTOR_CACHE_TTL", 10).min(3600),
            robinhood_base: env_or("INVESTOR_ROBINHOOD_BASE", "https://api.robinhood.com"),
            robinhood_mcp_url: env_or(
                "INVESTOR_ROBINHOOD_MCP_URL",
                "https://agent.robinhood.com/mcp/trading",
            ),
            gamma_base: env_or("INVESTOR_GAMMA_BASE", "https://gamma-api.polymarket.com"),
            clob_base: env_or("INVESTOR_CLOB_BASE", "https://clob.polymarket.com"),
            kalshi_base: env_or("INVESTOR_KALSHI_BASE", "https://api.elections.kalshi.com"),
            stocktwits_base: env_or("INVESTOR_STOCKTWITS_BASE", "https://api.stocktwits.com"),
            google_news_base: env_or("INVESTOR_GOOGLE_NEWS_BASE", "https://news.google.com"),
            yahoo_base: env_or("INVESTOR_YAHOO_BASE", "https://query1.finance.yahoo.com"),
        }
    }

    pub fn state_path(&self) -> PathBuf {
        self.home.join("paper.json")
    }
}
