//! StockTwits public streams: retail message sentiment (explicit labels plus a
//! small finance lexicon) and trending symbols.

use crate::http::HttpClient;
use crate::util::{decode_entities, truncate_chars, vf, vs};
use serde_json::{json, Value};
use std::time::Duration;

const POSITIVE: &[&str] = &[
    "buy",
    "buying",
    "bullish",
    "bull",
    "long",
    "longs",
    "calls",
    "call",
    "breakout",
    "breaking",
    "rally",
    "moon",
    "rip",
    "ripping",
    "beat",
    "beats",
    "strong",
    "stronger",
    "upgrade",
    "upgraded",
    "growth",
    "surge",
    "soaring",
    "soars",
    "record",
    "profit",
    "profits",
    "upside",
    "opportunity",
    "cheap",
    "undervalued",
    "bounce",
    "rebound",
    "gain",
    "gains",
    "green",
    "winner",
    "win",
    "wins",
    "approval",
    "approved",
    "partnership",
    "dividend",
    "buyback",
    "outperform",
    "momentum",
    "explosive",
    "love",
    "great",
    "good",
];
const NEGATIVE: &[&str] = &[
    "sell",
    "selling",
    "bearish",
    "bear",
    "short",
    "shorts",
    "puts",
    "put",
    "dump",
    "dumping",
    "crash",
    "crashing",
    "collapse",
    "miss",
    "misses",
    "weak",
    "weaker",
    "downgrade",
    "downgraded",
    "loss",
    "losses",
    "downside",
    "overvalued",
    "expensive",
    "bagholder",
    "bags",
    "rug",
    "fraud",
    "lawsuit",
    "probe",
    "investigation",
    "recall",
    "warning",
    "warns",
    "bankruptcy",
    "layoff",
    "layoffs",
    "cut",
    "cuts",
    "plunge",
    "plunges",
    "tank",
    "tanking",
    "red",
    "loser",
    "dilution",
    "diluted",
    "offering",
    "halt",
    "halted",
    "delisted",
];
const NEGATORS: &[&str] = &[
    "not", "no", "never", "without", "hardly", "barely", "dont", "isnt",
];

fn tokenize(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|s| !s.is_empty())
        .map(|s| s.trim_matches('\'').to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Lexicon tone of a social post: +1 bullish, -1 bearish, 0 neutral/ambiguous.
/// A simple 3-token negation window applies within each clause (so "not bullish,
/// selling" reads as bearish twice while "no reason to buy" flips "buy").
pub fn lexicon_tone(text: &str) -> i32 {
    let mut pos = 0i32;
    let mut neg = 0i32;
    for clause in text.split(['.', ',', ';', ':', '!', '?', '\n', '|']) {
        let tokens = tokenize(clause);
        for (i, tok) in tokens.iter().enumerate() {
            let is_pos = POSITIVE.contains(&tok.as_str());
            let is_neg = NEGATIVE.contains(&tok.as_str());
            if !is_pos && !is_neg {
                continue;
            }
            let start = i.saturating_sub(3);
            let negated = tokens[start..i]
                .iter()
                .any(|t| NEGATORS.contains(&t.as_str()));
            if is_pos {
                if negated {
                    neg += 1;
                } else {
                    pos += 1;
                }
            } else if negated {
                pos += 1;
            } else {
                neg += 1;
            }
        }
    }
    if pos > neg {
        1
    } else if neg > pos {
        -1
    } else {
        0
    }
}

fn explicit_label(msg: &Value) -> Option<&'static str> {
    let basic = msg
        .get("entities")
        .and_then(|e| e.get("sentiment"))
        .and_then(|s| s.get("basic"))
        .and_then(|b| b.as_str())?;
    if basic.eq_ignore_ascii_case("bullish") {
        Some("Bullish")
    } else if basic.eq_ignore_ascii_case("bearish") {
        Some("Bearish")
    } else {
        None
    }
}

/// Aggregate sentiment over StockTwits-style message objects.
pub fn analyze_messages(messages: &[Value]) -> Value {
    let mut explicit_bull = 0u32;
    let mut explicit_bear = 0u32;
    let mut inferred_bull = 0u32;
    let mut inferred_bear = 0u32;
    let mut neutral = 0u32;
    let mut weighted_bull = 0.0f64;
    let mut weighted_bear = 0.0f64;
    let mut samples: Vec<Value> = Vec::new();
    let analyzed = messages.len();

    for msg in messages {
        let raw_body = vs(msg, "body").unwrap_or_default();
        let body = decode_entities(&raw_body);
        let created = vs(msg, "created_at");
        let explicit = explicit_label(msg);
        let (label, weight, inferred) = if let Some(l) = explicit {
            if l == "Bullish" {
                explicit_bull += 1;
                weighted_bull += 1.0;
            } else {
                explicit_bear += 1;
                weighted_bear += 1.0;
            }
            (l, 1.0, false)
        } else {
            match lexicon_tone(&body) {
                1 => {
                    inferred_bull += 1;
                    weighted_bull += 0.7;
                    ("Bullish", 0.7, true)
                }
                -1 => {
                    inferred_bear += 1;
                    weighted_bear += 0.7;
                    ("Bearish", 0.7, true)
                }
                _ => {
                    neutral += 1;
                    ("Neutral", 0.0, false)
                }
            }
        };
        let _ = weight;
        if samples.len() < 5 && label != "Neutral" {
            samples.push(json!({
                "label": label,
                "explicit": !inferred,
                "created_at": created,
                "body": truncate_chars(body.trim(), 280),
            }));
        }
    }
    let denom = weighted_bull + weighted_bear;
    let score = if denom > 0.0 {
        (weighted_bull - weighted_bear) / denom
    } else {
        0.0
    };
    let label = if score >= 0.25 {
        "BULLISH"
    } else if score <= -0.25 {
        "BEARISH"
    } else {
        "NEUTRAL"
    };
    let participants = (explicit_bull + explicit_bear + inferred_bull + inferred_bear) as f64;
    let confidence = if participants >= 15.0 && score.abs() >= 0.5 {
        "HIGH"
    } else if participants >= 8.0 && score.abs() >= 0.3 {
        "MEDIUM"
    } else {
        "LOW"
    };
    json!({
        "messages_analyzed": analyzed,
        "label": label,
        "score": (score * 1000.0).round() / 1000.0,
        "confidence": confidence,
        "counts": {
            "explicit_bullish": explicit_bull,
            "explicit_bearish": explicit_bear,
            "inferred_bullish": inferred_bull,
            "inferred_bearish": inferred_bear,
            "neutral": neutral,
        },
        "weights": {"explicit_label": 1.0, "lexicon_inferred": 0.7},
        "samples": samples,
        "note": "Retail message sentiment is noisy, promotional and often sarcastic. Explicit labels come from StockTwits message entities; unlabeled posts use a small keyword lexicon with simple negation. Not investment advice.",
    })
}

pub fn normalize_social_symbol(raw: &str) -> Result<String, String> {
    let s = raw.trim().to_ascii_uppercase();
    if s.is_empty()
        || s.len() > 15
        || !s
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '.' || c == '-')
    {
        return Err(format!("invalid symbol '{raw}'"));
    }
    Ok(s)
}

/// Fetch a StockTwits symbol stream and aggregate its sentiment.
pub fn stocktwits_sentiment(
    http: &HttpClient,
    base: &str,
    symbol: &str,
    limit_messages: usize,
) -> Result<Value, String> {
    let sym = normalize_social_symbol(symbol)?;
    let url = format!("{base}/api/2/streams/symbol/{sym}.json");
    let data = http.get_json(&url, Duration::from_secs(45))?;
    let all = data
        .get("messages")
        .and_then(|x| x.as_array())
        .cloned()
        .unwrap_or_default();
    let msgs: Vec<Value> = all.into_iter().take(limit_messages).collect();
    let mut out = analyze_messages(&msgs);
    out["symbol"] = json!(sym);
    if let Some(s) = data.get("symbol") {
        out["title"] = json!(vs(s, "title"));
        out["exchange"] = json!(vs(s, "exchange"));
        out["watchlist_count"] = json!(vf(s, "watchlist_count"));
    }
    out["source"] = json!("StockTwits public stream");
    Ok(out)
}

/// Trending symbols from StockTwits.
pub fn stocktwits_trending(
    http: &HttpClient,
    base: &str,
    limit: usize,
) -> Result<Vec<Value>, String> {
    let url = format!("{base}/api/2/trending/symbols.json");
    let data = http.get_json(&url, Duration::from_secs(90))?;
    let symbols = data
        .get("symbols")
        .and_then(|x| x.as_array())
        .cloned()
        .unwrap_or_default();
    let out = symbols
        .iter()
        .take(limit)
        .filter_map(|s| {
            let sym = vs(s, "symbol")?;
            Some(json!({
                "symbol": sym,
                "title": vs(s, "title"),
                "exchange": vs(s, "exchange"),
                "watchlist_count": vf(s, "watchlist_count"),
            }))
        })
        .collect();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lexicon_handles_negation_and_plain_posts() {
        assert_eq!(lexicon_tone("Strong breakout, buying calls now!"), 1);
        assert_eq!(lexicon_tone("This looks weak, selling puts"), -1);
        assert_eq!(lexicon_tone("I am not bullish here"), -1);
        assert_eq!(lexicon_tone("not bullish, selling"), -1);
        assert_eq!(lexicon_tone("no reason to buy"), -1);
        assert_eq!(lexicon_tone("earnings tomorrow"), 0);
        assert_eq!(lexicon_tone("$AAPL to the moon"), 1);
    }

    #[test]
    fn explicit_labels_outweigh_inferred_and_weighting_works() {
        let msgs = vec![
            json!({"body": "bullish breakout", "entities": {"sentiment": {"basic": "Bullish"}}, "created_at": "t1"}),
            json!({"body": "not buying this", "entities": {"sentiment": {"basic": "Bearish"}}, "created_at": "t2"}),
            json!({"body": "great buy opportunity", "created_at": "t3"}),
        ];
        let v = analyze_messages(&msgs);
        assert_eq!(v["counts"]["explicit_bullish"], 1);
        assert_eq!(v["counts"]["explicit_bearish"], 1);
        assert_eq!(v["counts"]["inferred_bullish"], 1);
        assert_eq!(v["label"], "BULLISH");
        // (1.0 + 0.7 - 1.0) / 2.7 = 0.259
        assert!((v["score"].as_f64().unwrap() - 0.259).abs() < 0.002);
        assert_eq!(v["confidence"], "LOW");
        assert_eq!(v["samples"].as_array().unwrap().len(), 3);
    }

    #[test]
    fn empty_stream_is_neutral() {
        let v = analyze_messages(&[]);
        assert_eq!(v["label"], "NEUTRAL");
        assert_eq!(v["score"], 0.0);
        assert_eq!(v["confidence"], "LOW");
    }
}
