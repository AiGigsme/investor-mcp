//! Headline catalyst triage from Google News RSS (keyword tagging + tone).
//! Deterministic, transparent and intentionally simple: this is a triage aid,
//! not NLP-grade news analysis.

use crate::http::HttpClient;
use crate::util::{decode_entities, format_iso, truncate_chars, urlencode};
use serde_json::{json, Map, Value};

#[derive(Clone, Debug)]
pub struct NewsItem {
    pub title: String,
    pub link: String,
    pub pub_date: String,
    pub source: String,
}

fn strip_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn extract_tag(block: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}");
    let start = block.find(&open)?;
    let after_open = &block[start + open.len()..];
    let gt = after_open.find('>')?;
    let content_start = start + open.len() + gt + 1;
    let close = format!("</{tag}>");
    let end_rel = block[content_start..].find(&close)?;
    let raw = &block[content_start..content_start + end_rel];
    let raw = raw
        .trim()
        .strip_prefix("<![CDATA[")
        .and_then(|s| s.strip_suffix("]]>"))
        .unwrap_or(raw.trim());
    Some(strip_html(&decode_entities(raw)).trim().to_string())
}

/// Parse Google News RSS items (title/link/pubDate/source).
pub fn parse_rss(xml: &str, max_items: usize) -> Vec<NewsItem> {
    let mut out = Vec::new();
    let mut rest = xml;
    while out.len() < max_items {
        let Some(start) = rest.find("<item>") else {
            break;
        };
        let Some(end_rel) = rest[start..].find("</item>") else {
            break;
        };
        let block = &rest[start + 6..start + end_rel];
        rest = &rest[start + end_rel + 7..];
        let title = extract_tag(block, "title").unwrap_or_default();
        if title.is_empty() {
            continue;
        }
        out.push(NewsItem {
            title,
            link: extract_tag(block, "link").unwrap_or_default(),
            pub_date: extract_tag(block, "pubDate").unwrap_or_default(),
            source: extract_tag(block, "source").unwrap_or_default(),
        });
    }
    out
}

const CATEGORY_KEYWORDS: &[(&str, &[&str])] = &[
    (
        "EARNINGS",
        &[
            "earnings",
            "eps",
            "revenue",
            "quarterly",
            "results",
            "profit",
            "profits",
            "sales",
        ],
    ),
    (
        "GUIDANCE",
        &[
            "guidance",
            "outlook",
            "forecast",
            "forecasts",
            "raises",
            "lowers",
            "cuts outlook",
        ],
    ),
    (
        "ANALYST",
        &[
            "analyst",
            "analysts",
            "upgrade",
            "upgrades",
            "downgrade",
            "downgrades",
            "price target",
            "rating",
            "overweight",
            "underweight",
        ],
    ),
    (
        "M&A",
        &[
            "acquisition",
            "acquire",
            "acquires",
            "merger",
            "merge",
            "buyout",
            "takeover",
            "stake",
            "deal",
        ],
    ),
    (
        "REGULATORY",
        &[
            "fda",
            "regulator",
            "regulatory",
            "approval",
            "approved",
            "antitrust",
            "probe",
            "investigation",
            "fine",
            "settlement",
            "ban",
            "sanctions",
            "license",
        ],
    ),
    (
        "LEGAL",
        &[
            "lawsuit",
            "court",
            "sec",
            "doj",
            "ftc",
            "verdict",
            "guilty",
            "class action",
            "sues",
            "sued",
        ],
    ),
    (
        "PRODUCT",
        &[
            "launch",
            "launches",
            "launched",
            "unveils",
            "release",
            "releases",
            "partnership",
            "contract",
            "wins",
            "order",
            "orders",
            "supply",
        ],
    ),
    (
        "MACRO",
        &[
            "fed",
            "inflation",
            "cpi",
            "jobs",
            "payrolls",
            "rate cut",
            "rate hike",
            "tariff",
            "tariffs",
            "gdp",
            "recession",
            "treasury",
            "yields",
        ],
    ),
    (
        "PERSONNEL",
        &[
            "ceo",
            "cfo",
            "resigns",
            "steps down",
            "appoints",
            "layoffs",
            "hiring",
            "hires",
        ],
    ),
    (
        "CAPITAL",
        &[
            "dividend",
            "buyback",
            "repurchase",
            "split",
            "offering",
            "ipo",
            "raises stake",
        ],
    ),
    (
        "CRYPTO",
        &[
            "bitcoin",
            "ethereum",
            "crypto",
            "stablecoin",
            "token",
            "blockchain",
            "etf",
        ],
    ),
];

const POSITIVE_WORDS: &[&str] = &[
    "beat",
    "beats",
    "surge",
    "surges",
    "soar",
    "soars",
    "jump",
    "jumps",
    "rally",
    "rallies",
    "upgrade",
    "upgraded",
    "raises",
    "raised",
    "record",
    "strong",
    "growth",
    "win",
    "wins",
    "approval",
    "approved",
    "partnership",
    "profit",
    "bullish",
    "outperform",
    "higher",
    "gain",
    "gains",
    "boost",
    "boosts",
    "breakthrough",
    "expand",
    "expands",
    "buyback",
    "dividend",
    "tops",
    "exceeds",
    "best",
    "opportunity",
    "upside",
    "rebound",
];
const NEGATIVE_WORDS: &[&str] = &[
    "miss",
    "misses",
    "plunge",
    "plunges",
    "drop",
    "drops",
    "fall",
    "falls",
    "slump",
    "slumps",
    "downgrade",
    "downgraded",
    "cuts",
    "cut",
    "weak",
    "loss",
    "losses",
    "lawsuit",
    "probe",
    "investigation",
    "warning",
    "warns",
    "recall",
    "layoffs",
    "bankruptcy",
    "halt",
    "halted",
    "fraud",
    "declines",
    "lower",
    "fears",
    "risk",
    "risks",
    "selloff",
    "bearish",
    "underperform",
    "fine",
    "penalty",
    "worst",
    "slump",
    "tumble",
    "tumbles",
    "plunge",
    "sinks",
];

fn contains_phrase(haystack_lower: &str, phrase: &str) -> bool {
    if phrase.contains(' ') {
        haystack_lower.contains(phrase)
    } else {
        haystack_lower
            .split(|c: char| !c.is_alphanumeric())
            .any(|w| w == phrase)
    }
}

/// Tag a headline with catalyst categories and a -1/0/+1 tone.
pub fn classify_headline(title: &str) -> (Vec<String>, i32) {
    let lower = title.to_lowercase();
    let mut tags = Vec::new();
    for (cat, words) in CATEGORY_KEYWORDS {
        if words.iter().any(|w| contains_phrase(&lower, w)) {
            tags.push((*cat).to_string());
        }
    }
    let pos = POSITIVE_WORDS
        .iter()
        .filter(|w| contains_phrase(&lower, w))
        .count();
    let neg = NEGATIVE_WORDS
        .iter()
        .filter(|w| contains_phrase(&lower, w))
        .count();
    let tone = if pos > neg {
        1
    } else if neg > pos {
        -1
    } else {
        0
    };
    (tags, tone)
}

/// Obvious template/quote pages that Google News surfaces ahead of real articles.
fn is_junk_headline(title: &str) -> bool {
    let t = title.to_lowercase();
    let junk_patterns = [
        "meta_title_quote",
        "stock price, quote",
        "stock price and data",
        "stock price, news",
        "stock price and news",
        "quote & history",
        "price, quote",
        "futures - cme group",
        "stock price today",
        "stock price & news",
    ];
    junk_patterns.iter().any(|p| t.contains(p))
}

fn fetch_symbol_news(
    http: &HttpClient,
    base: &str,
    query: &str,
    max_items: usize,
) -> Result<Vec<NewsItem>, String> {
    let url = format!(
        "{base}/rss/search?q={}&hl=en-US&gl=US&ceid=US:en",
        urlencode(query)
    );
    let xml = http.get_text(&url, "application/rss+xml, application/xml, text/xml")?;
    // Pull extra items and drop obvious quote/template pages before truncating.
    let raw_limit = (max_items * 4 + 10).min(100);
    let items: Vec<NewsItem> = parse_rss(&xml, raw_limit)
        .into_iter()
        .filter(|i| !is_junk_headline(&i.title))
        .take(max_items)
        .collect();
    if items.is_empty() {
        return Err(format!("no usable news items found for query '{query}'"));
    }
    Ok(items)
}

/// Scan headlines for each target (or the broad market when `symbols` is empty).
pub fn scan_catalysts(
    http: &HttpClient,
    base: &str,
    symbols: &[String],
    days: u32,
    limit_per_symbol: usize,
    now: f64,
) -> Result<Value, String> {
    let targets: Vec<String> = if symbols.is_empty() {
        vec!["MARKET".into()]
    } else {
        symbols
            .iter()
            .map(|s| s.trim().to_ascii_uppercase())
            .collect()
    };
    let mut results: Vec<Value> = Vec::new();
    let mut errors: Vec<String> = Vec::new();
    for sym in &targets {
        let query = if sym == "MARKET" {
            format!("stock market today when:{days}d")
        } else {
            format!("{sym} stock when:{days}d")
        };
        match fetch_symbol_news(http, base, &query, limit_per_symbol) {
            Ok(items) => {
                let mut cat_counts: Map<String, Value> = Map::new();
                let mut tone_sum = 0i32;
                let mut headlines: Vec<Value> = Vec::new();
                for item in &items {
                    let (tags, tone) = classify_headline(&item.title);
                    tone_sum += tone;
                    for t in &tags {
                        let c = cat_counts.get(t).and_then(|x| x.as_u64()).unwrap_or(0) + 1;
                        cat_counts.insert(t.clone(), json!(c));
                    }
                    headlines.push(json!({
                        "title": truncate_chars(&item.title, 220),
                        "tags": tags,
                        "tone": tone,
                        "source": item.source,
                        "pub_date": item.pub_date,
                        "link": item.link,
                    }));
                }
                let count = items.len() as f64;
                let avg = if count > 0.0 {
                    tone_sum as f64 / count
                } else {
                    0.0
                };
                let tone_label = if avg >= 0.25 {
                    "POSITIVE"
                } else if avg <= -0.25 {
                    "NEGATIVE"
                } else if tone_sum == 0 {
                    "NEUTRAL"
                } else {
                    "MIXED"
                };
                let mut cats: Vec<(String, u64)> = cat_counts
                    .iter()
                    .map(|(k, v)| (k.clone(), v.as_u64().unwrap_or(0)))
                    .collect();
                cats.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
                let dominant: Vec<String> = cats.iter().take(4).map(|(k, _)| k.clone()).collect();
                results.push(json!({
                    "symbol": sym,
                    "query": query,
                    "headline_count": items.len(),
                    "tone_score": (avg * 100.0).round() / 100.0,
                    "tone_label": tone_label,
                    "dominant_catalysts": dominant,
                    "catalyst_counts": Value::Object(cat_counts),
                    "headlines": headlines,
                }));
            }
            Err(e) => {
                errors.push(format!("{sym}: {e}"));
                results.push(json!({"symbol": sym, "error": e}));
            }
        }
    }
    if errors.len() == targets.len() && !targets.is_empty() {
        return Err(format!(
            "news lookup failed for every target: {}",
            errors.join(" | ")
        ));
    }
    let mut out = json!({
        "source": "Google News RSS headlines",
        "as_of": format_iso(now),
        "window_days": days,
        "results": results,
        "note": "Keyword-based catalyst tags and tone (positive/negative word counts). Headlines are truncated and links go through Google News redirects. Triage only - read the source and do your own research; not investment advice.",
    });
    if !errors.is_empty() {
        out["warnings"] = json!(errors);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rss_parser_handles_cdata_entities_and_source() {
        let xml = r#"<?xml version="1.0"?><rss><channel>
        <item><title><![CDATA[Apple beats earnings &amp; raises guidance - Yahoo Finance]]></title>
        <link>https://news.google.com/rss/articles/abc?oc=5&amp;hl=en</link>
        <pubDate>Thu, 24 Dec 2026 20:04:46 GMT</pubDate>
        <source url="https://finance.yahoo.com">Yahoo Finance</source></item>
        <item><title>Second &lt;b&gt;headline&lt;/b&gt; - Reuters</title>
        <link>https://example.com/2</link><pubDate>Fri</pubDate><source>Reuters</source></item>
        </channel></rss>"#;
        let items = parse_rss(xml, 10);
        assert_eq!(items.len(), 2);
        assert!(items[0]
            .title
            .contains("Apple beats earnings & raises guidance"));
        assert_eq!(items[0].source, "Yahoo Finance");
        assert!(items[0].link.contains("&hl=en"));
        assert_eq!(items[1].title, "Second headline - Reuters");
        assert!(parse_rss(xml, 1).len() == 1);
    }

    #[test]
    fn classification_tags_and_tone() {
        let (tags, tone) =
            classify_headline("Apple beats earnings, raises guidance and announces buyback");
        assert!(tags.contains(&"EARNINGS".to_string()));
        assert!(tags.contains(&"GUIDANCE".to_string()));
        assert!(tags.contains(&"CAPITAL".to_string()));
        assert_eq!(tone, 1);
        let (tags, tone) = classify_headline("Regulator opens probe after recall, shares plunge");
        assert!(tags.contains(&"REGULATORY".to_string()));
        assert_eq!(tone, -1);
        let (tags, tone) = classify_headline("Company publishes annual report");
        assert!(tags.is_empty());
        assert_eq!(tone, 0);
        // word-boundary check: "cut" should not match "executive"
        let (_, tone) = classify_headline("Executive publishes annual report");
        assert_eq!(tone, 0);
    }

    #[test]
    fn junk_quote_pages_are_filtered() {
        assert!(is_junk_headline("META_TITLE_QUOTE - Yahoo Finance"));
        assert!(is_junk_headline(
            "Apple (AAPL) Stock Price, News, Quote & History - Benzinga"
        ));
        assert!(is_junk_headline("Apple Futures - CME Group"));
        assert!(!is_junk_headline(
            "Apple beats earnings and raises guidance - Reuters"
        ));
    }
}
