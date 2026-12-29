//! Optional AI research providers: Muse 1.1 (Meta), xAI (Grok), Perplexity and
//! OpenCode Go (DeepSeek V4.1 Flash and other OpenCode Go models).
//!
//! Keys come from environment variables (first match) or from the local
//! owner-only `$INVESTOR_MCP_HOME/secrets.json` written by
//! `investor-mcp models set-key <provider>`. Keys are never printed, logged or
//! returned through MCP. All providers use OpenAI-compatible
//! `/chat/completions` endpoints (OpenCode Go adds its required
//! `x-opencode-session` header); Perplexity uses its Agent API (`/v1/agent`).

use crate::config::Config;
use crate::http::HttpClient;
use crate::util::{truncate_chars, write_private_atomic};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, Debug)]
pub struct ProviderSpec {
    pub id: &'static str,
    pub name: &'static str,
    pub base_url: &'static str,
    pub key_envs: &'static [&'static str],
    pub base_env: &'static str,
    pub model_env: &'static str,
    pub default_model: &'static str,
    pub web: &'static str,
}

pub const PROVIDERS: &[ProviderSpec] = &[
    ProviderSpec {
        id: "muse",
        name: "Muse 1.1 (Meta)",
        base_url: "https://api.meta.ai/v1",
        key_envs: &["MUSE_API_KEY", "MODEL_API_KEY", "META_API_KEY"],
        base_env: "INVESTOR_MUSE_BASE",
        model_env: "INVESTOR_MUSE_MODEL",
        default_model: "muse-ember-1.1",
        web: "Model knowledge only (no provider-side web search)",
    },
    ProviderSpec {
        id: "xai",
        name: "xAI (Grok)",
        base_url: "https://api.x.ai/v1",
        key_envs: &["XAI_API_KEY", "GROK_API_KEY"],
        base_env: "INVESTOR_XAI_BASE",
        model_env: "INVESTOR_XAI_MODEL",
        default_model: "grok-4.20-0309-reasoning",
        web: "Model knowledge only — legacy search_parameters Live Search is deprecated by xAI (HTTP 410); no web request is sent. Use Perplexity for live web research.",
    },
    ProviderSpec {
        id: "perplexity",
        name: "Perplexity",
        base_url: "https://api.perplexity.ai",
        key_envs: &["PERPLEXITY_API_KEY"],
        base_env: "INVESTOR_PERPLEXITY_BASE",
        model_env: "INVESTOR_PERPLEXITY_MODEL",
        default_model: "fast",
        web: "Live web search with citations (Perplexity Agent API). Model setting is an effort level: fast, low, medium, high, xhigh, ultra",
    },
    ProviderSpec {
        id: "opencode",
        name: "OpenCode Go",
        base_url: "https://opencode.ai/inference/go/openai/v1",
        key_envs: &["OPENCODE_API_KEY", "OPENCODE_GO_API_KEY"],
        base_env: "INVESTOR_OPENCODE_BASE",
        model_env: "INVESTOR_OPENCODE_MODEL",
        default_model: "deepseek-v4.1-flash",
        web: "Model knowledge only (OpenAI-compatible chat; sends the required x-opencode-session header). OpenCode Go is intended for coding-agent traffic — check its terms before using it for market research.",
    },
];

pub fn normalize_provider(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "muse" | "meta" | "meta-ai" | "metaai" | "muse-1.1" | "muse1.1" | "muse-ember"
        | "muse-ember-1.1" | "muse 1.1" => Some("muse"),
        "xai" | "x-ai" | "grok" | "x" | "grok-4" => Some("xai"),
        "perplexity" | "pplx" | "sonar" | "perplexity-ai" => Some("perplexity"),
        "opencode" | "opencode-go" | "opencode go" | "opencode_go" | "opencodego" | "oc-go" => {
            Some("opencode")
        }
        _ => None,
    }
}

pub fn spec(id: &str) -> Option<&'static ProviderSpec> {
    let id = normalize_provider(id)?;
    PROVIDERS.iter().find(|p| p.id == id)
}

pub fn resolve_spec(raw: &str) -> Result<&'static ProviderSpec, String> {
    spec(raw).ok_or_else(|| {
        format!(
            "unknown model provider '{raw}'; available: {}",
            PROVIDERS
                .iter()
                .map(|p| p.id)
                .collect::<Vec<_>>()
                .join(", ")
        )
    })
}

pub fn secrets_path(cfg: &Config) -> PathBuf {
    cfg.home.join("secrets.json")
}

pub fn models_path(cfg: &Config) -> PathBuf {
    cfg.home.join("models.json")
}

pub fn research_dir(cfg: &Config) -> PathBuf {
    cfg.home.join("research")
}

fn load_string_map(path: &Path) -> BTreeMap<String, String> {
    fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str::<BTreeMap<String, String>>(&t).ok())
        .unwrap_or_default()
}

fn save_string_map(path: &Path, map: &BTreeMap<String, String>) -> Result<(), String> {
    let body = serde_json::to_string_pretty(map)
        .map_err(|e| format!("could not serialize {}: {e}", path.display()))?;
    write_private_atomic(path, body.as_bytes())
}

#[derive(Default)]
struct ModelSettings {
    models: BTreeMap<String, String>,
    bases: BTreeMap<String, String>,
}

fn load_model_settings(cfg: &Config) -> ModelSettings {
    let Ok(text) = fs::read_to_string(models_path(cfg)) else {
        return ModelSettings::default();
    };
    let Ok(v) = serde_json::from_str::<Value>(&text) else {
        return ModelSettings::default();
    };
    let mut s = ModelSettings::default();
    for (key, target) in [("models", &mut s.models), ("bases", &mut s.bases)] {
        if let Some(obj) = v.get(key).and_then(|x| x.as_object()) {
            for (k, val) in obj {
                if let Some(text) = val.as_str() {
                    if !text.trim().is_empty() {
                        target.insert(k.clone(), text.trim().to_string());
                    }
                }
            }
        }
    }
    s
}

fn save_model_settings(cfg: &Config, s: &ModelSettings) -> Result<(), String> {
    let path = models_path(cfg);
    let body = serde_json::to_string_pretty(&json!({"models": s.models, "bases": s.bases}))
        .map_err(|e| format!("could not serialize {}: {e}", path.display()))?;
    write_private_atomic(&path, body.as_bytes())
}

fn env_nonempty(name: &str) -> Option<String> {
    env::var(name)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn env_key(spec: &ProviderSpec) -> Option<(String, String)> {
    for name in spec.key_envs {
        if let Some(k) = env_nonempty(name) {
            return Some((k, format!("env:{name}")));
        }
    }
    None
}

/// Resolve the API key and its source label (never serialized with the key).
pub fn resolve_key(cfg: &Config, spec: &ProviderSpec) -> Option<(String, String)> {
    if let Some((key, source)) = env_key(spec) {
        return Some((key, source));
    }
    let map = load_string_map(&secrets_path(cfg));
    map.get(spec.id)
        .filter(|k| !k.trim().is_empty())
        .map(|k| (k.clone(), "secrets.json".to_string()))
}

pub fn effective_model(cfg: &Config, spec: &ProviderSpec) -> (String, String) {
    if let Some(m) = env_nonempty(spec.model_env) {
        return (m, format!("env:{}", spec.model_env));
    }
    let s = load_model_settings(cfg);
    if let Some(m) = s.models.get(spec.id) {
        return (m.clone(), "models.json".to_string());
    }
    (spec.default_model.to_string(), "default".to_string())
}

pub fn effective_base(cfg: &Config, spec: &ProviderSpec) -> (String, String) {
    if let Some(b) = env_nonempty(spec.base_env) {
        return (
            b.trim_end_matches('/').to_string(),
            format!("env:{}", spec.base_env),
        );
    }
    let s = load_model_settings(cfg);
    if let Some(b) = s.bases.get(spec.id) {
        return (
            b.trim_end_matches('/').to_string(),
            "models.json".to_string(),
        );
    }
    (spec.base_url.to_string(), "default".to_string())
}

pub fn key_hint(spec: &ProviderSpec) -> &'static str {
    match spec.id {
        "xai" => "xAI keys usually start with `xai-` (not pplx- and not a Muse key).",
        "perplexity" => "Perplexity keys usually start with `pplx-` (not xai- and not a Muse key).",
        "muse" => "Meta Model API key for Muse 1.1 (muse-ember-1.1) — not an xAI (xai-...) or Perplexity (pplx-...) key.",
        "opencode" => "OpenCode Go API key from the OpenCode Console (personal API key or service-account key; env OPENCODE_API_KEY) — not an xAI (xai-...) or Perplexity (pplx-...) key. Default model: deepseek-v4.1-flash.",
        _ => "Paste the provider's API key.",
    }
}

pub fn provider_status(cfg: &Config, spec: &ProviderSpec) -> Value {
    let (model, model_source) = effective_model(cfg, spec);
    let (base_url, base_source) = effective_base(cfg, spec);
    let (key_configured, key_source) = match resolve_key(cfg, spec) {
        Some((_key, source)) => (true, Some(source)),
        None => (false, None),
    };
    json!({
        "id": spec.id,
        "name": spec.name,
        "model": model,
        "model_source": model_source,
        "default_model": spec.default_model,
        "base_url": base_url,
        "base_source": base_source,
        "key_configured": key_configured,
        "key_source": key_source,
        "key_env_names": spec.key_envs,
        "key_hint": key_hint(spec),
        "web_support": spec.web,
        "set_key_command": format!("investor-mcp models set-key {}", spec.id),
    })
}

/// Public provider table. Never contains key values, only sources/booleans.
pub fn status(cfg: &Config) -> Value {
    let providers: Vec<Value> = PROVIDERS.iter().map(|p| provider_status(cfg, p)).collect();
    let configured: Vec<&str> = PROVIDERS
        .iter()
        .filter(|p| resolve_key(cfg, p).is_some())
        .map(|p| p.id)
        .collect();
    json!({
        "providers": providers,
        "configured": configured,
        "secrets_file": secrets_path(cfg).display().to_string(),
        "secrets_file_exists": secrets_path(cfg).exists(),
        "models_file": models_path(cfg).display().to_string(),
        "how_to_add_key": "investor-mcp models set-key <muse|xai|perplexity|opencode>  (or export XAI_API_KEY / PERPLEXITY_API_KEY / MUSE_API_KEY / OPENCODE_API_KEY)",
        "precedence": "environment variables override stored secrets and model/base settings; stored secrets are owner-only (0600) under INVESTOR_MCP_HOME",
        "note": "API keys are never shown, logged or returned. AI answers are optional research input and can be wrong; verify facts and citations.",
    })
}

pub fn missing_key_message(spec: &ProviderSpec) -> String {
    format!(
        "No API key configured for {}. Run `investor-mcp models set-key {}` (hidden prompt) or export {}.",
        spec.name,
        spec.id,
        spec.key_envs.join(" / ")
    )
}

fn validate_key(raw: &str) -> Result<String, String> {
    let key = raw.trim().trim_matches('"').trim_matches('\'').trim();
    if key.is_empty() {
        return Err("API key is empty".into());
    }
    if key.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("API key contains whitespace or control characters".into());
    }
    Ok(key.to_string())
}

/// Validate a key and reject obvious provider mix-ups (e.g. a `pplx-...`
/// Perplexity key being saved for xAI, or an `xai-...` key saved for Muse).
pub fn validate_key_for_provider(spec: &ProviderSpec, raw_key: &str) -> Result<String, String> {
    let key = validate_key(raw_key)?;
    let lower = key.to_ascii_lowercase();
    if spec.id != "xai" && lower.starts_with("xai-") {
        return Err(format!(
            "That key starts with `xai-`, so it looks like an xAI (Grok) key — not a {} key. Save it under xAI instead: investor-mcp models set-key xai (or click Save key in the xAI (Grok) row).",
            spec.name
        ));
    }
    if spec.id != "perplexity" && lower.starts_with("pplx-") {
        return Err(format!(
            "That key starts with `pplx-`, so it looks like a Perplexity key — not a {} key. Save it under Perplexity instead: investor-mcp models set-key perplexity (or click Save key in the Perplexity row).",
            spec.name
        ));
    }
    Ok(key)
}

pub fn set_key(cfg: &Config, provider: &str, raw_key: &str) -> Result<Value, String> {
    let spec = resolve_spec(provider)?;
    let key = validate_key_for_provider(spec, raw_key)?;
    let path = secrets_path(cfg);
    let mut map = load_string_map(&path);
    map.insert(spec.id.to_string(), key);
    save_string_map(&path, &map)?;
    Ok(json!({
        "provider": spec.id,
        "name": spec.name,
        "stored_in": path.display().to_string(),
        "key_configured": true,
        "key_source": "secrets.json",
        "note": "Key saved owner-only (0600). The value is never printed or returned. Environment variables still take precedence if set.",
    }))
}

pub fn remove_key(cfg: &Config, provider: &str) -> Result<Value, String> {
    let spec = resolve_spec(provider)?;
    let path = secrets_path(cfg);
    let mut map = load_string_map(&path);
    let removed = map.remove(spec.id).is_some();
    if removed {
        save_string_map(&path, &map)?;
    }
    Ok(json!({
        "provider": spec.id,
        "removed_from_secrets_file": removed,
        "key_configured": resolve_key(cfg, spec).is_some(),
        "note": if env_key(spec).is_some() { "An environment variable is still providing a key for this provider." } else { "Only the local secrets file was touched; environment variables were not modified." },
    }))
}

pub fn set_model(cfg: &Config, provider: &str, model: &str) -> Result<Value, String> {
    let spec = resolve_spec(provider)?;
    let model = model.trim();
    if model.is_empty() || model.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("model id must be a non-empty token without whitespace".into());
    }
    let mut s = load_model_settings(cfg);
    s.models.insert(spec.id.to_string(), model.to_string());
    save_model_settings(cfg, &s)?;
    let mut out = provider_status(cfg, spec);
    out["note"] = json!("Saved model override in models.json; the model env variable still takes precedence if set.");
    Ok(out)
}

pub fn set_base(cfg: &Config, provider: &str, base: &str) -> Result<Value, String> {
    let spec = resolve_spec(provider)?;
    let base = base.trim().trim_end_matches('/');
    if !(base.starts_with("https://") || base.starts_with("http://")) {
        return Err("base URL must start with https:// or http://".into());
    }
    let mut s = load_model_settings(cfg);
    s.bases.insert(spec.id.to_string(), base.to_string());
    save_model_settings(cfg, &s)?;
    let mut out = provider_status(cfg, spec);
    out["note"] = json!("Saved base URL override in models.json; the base env variable still takes precedence if set.");
    Ok(out)
}

// ---------- chat completions ----------

#[derive(Clone, Debug)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
}

impl ChatMessage {
    pub fn system(content: &str) -> Self {
        ChatMessage {
            role: "system".into(),
            content: content.into(),
        }
    }

    pub fn user(content: &str) -> Self {
        ChatMessage {
            role: "user".into(),
            content: content.into(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct ChatOutput {
    pub provider_id: String,
    pub provider_name: String,
    pub model: String,
    pub content: String,
    pub citations: Vec<String>,
    pub usage: Value,
    pub finish_reason: Option<String>,
    pub latency_ms: u64,
}

pub fn redact(text: &str, secret: &str) -> String {
    if secret.is_empty() {
        text.to_string()
    } else {
        text.replace(secret, "***")
    }
}

fn snippet(body: &str, max: usize) -> String {
    let clean: String = body.split_whitespace().collect::<Vec<_>>().join(" ");
    truncate_chars(&clean, max)
}

pub fn extract_content(message: &Value) -> Option<String> {
    match message.get("content") {
        Some(Value::String(s)) => Some(s.clone()),
        Some(Value::Array(parts)) => {
            let mut out = String::new();
            for p in parts {
                match p {
                    Value::String(s) => out.push_str(s),
                    Value::Object(_) => {
                        if let Some(t) = p.get("text").and_then(|x| x.as_str()) {
                            out.push_str(t);
                        }
                    }
                    _ => {}
                }
            }
            Some(out)
        }
        _ => None,
    }
}

pub fn extract_citations(resp: &Value) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut push = |s: &str| {
        let t = s.trim();
        if !t.is_empty() && seen.insert(t.to_string()) {
            out.push(t.to_string());
        }
    };
    if let Some(arr) = resp.get("citations").and_then(|x| x.as_array()) {
        for c in arr {
            if let Some(s) = c.as_str() {
                push(s);
            } else if let Some(s) = c.get("url").and_then(|u| u.as_str()) {
                push(s);
            }
        }
    }
    if let Some(arr) = resp.get("search_results").and_then(|x| x.as_array()) {
        for r in arr {
            if let Some(s) = r.get("url").and_then(|u| u.as_str()) {
                push(s);
            }
        }
    }
    if let Some(arr) = resp
        .get("choices")
        .and_then(|c| c.as_array())
        .and_then(|a| a.first())
        .and_then(|c| c.get("message"))
        .and_then(|m| m.get("citations"))
        .and_then(|x| x.as_array())
    {
        for c in arr {
            if let Some(s) = c.as_str() {
                push(s);
            }
        }
    }
    out
}

/// Perplexity retired Sonar Chat Completions on 2026-09-27 in favour of the
/// Agent API, which takes an effort level instead of a Sonar model name. Saved
/// `sonar*` settings keep working through Perplexity's suggested mapping.
fn agent_effort(model: &str) -> Option<&str> {
    match model {
        "sonar" | "sonar-pro" => Some("fast"),
        "sonar-reasoning" | "sonar-reasoning-pro" => Some("low"),
        "sonar-deep-research" => Some("high"),
        "fast" | "low" | "medium" | "high" | "xhigh" | "ultra" => Some(model),
        _ => None,
    }
}

fn agent_payload(model: &str, messages: &[ChatMessage], recency: Option<&str>) -> Value {
    let join = |system: bool| {
        messages
            .iter()
            .filter(|m| (m.role == "system") == system)
            .map(|m| m.content.as_str())
            .collect::<Vec<_>>()
            .join("\n\n")
    };
    let mut tool = json!({"type": "web_search"});
    if let Some(r) = recency {
        tool["filters"] = json!({"search_recency_filter": r});
    }
    let mut payload = json!({"input": join(false), "tools": [tool]});
    let instructions = join(true);
    if !instructions.is_empty() {
        payload["instructions"] = json!(instructions);
    }
    match agent_effort(model) {
        Some(effort) => payload["effort"] = json!(effort),
        None => payload["model"] = json!(model),
    }
    payload
}

/// Read an Agent API response: answer text, source URLs, status.
fn parse_agent_response(val: &Value) -> (String, Vec<String>, Option<String>) {
    let mut text = String::new();
    let mut urls: Vec<String> = Vec::new();
    let mut push = |v: &Value| {
        if let Some(u) = v["url"].as_str().filter(|u| !u.trim().is_empty()) {
            if !urls.iter().any(|x| x == u) {
                urls.push(u.to_string());
            }
        }
    };
    for item in val["output"].as_array().into_iter().flatten() {
        match item["type"].as_str() {
            Some("search_results") => {
                item["results"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .for_each(&mut push);
            }
            Some("message") => {
                for part in item["content"].as_array().into_iter().flatten() {
                    if part["type"] == "output_text" {
                        text.push_str(part["text"].as_str().unwrap_or(""));
                        part["annotations"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .for_each(&mut push);
                    }
                }
            }
            _ => {}
        }
    }
    (text, urls, val["status"].as_str().map(|s| s.to_string()))
}

/// OpenCode Go asks each client for a stable `x-opencode-session` header so
/// it can route and cache prompts. One stable id per investor-mcp process is
/// enough for the short research conversations this app makes.
fn opencode_session_id() -> &'static str {
    static SESSION: OnceLock<String> = OnceLock::new();
    SESSION.get_or_init(|| {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let pid = std::process::id();
        format!("investor-mcp-{nanos:x}-{pid}")
    })
}

/// Send a chat completion to one provider. Perplexity searches the web by
/// design and returns citations; xAI, Muse and OpenCode Go use model knowledge only.
pub fn chat(
    cfg: &Config,
    provider: &str,
    messages: &[ChatMessage],
    web: bool,
) -> Result<ChatOutput, String> {
    chat_recent(cfg, provider, messages, web, None)
}

/// Like [`chat`], limiting Perplexity's sources to a recent period
/// (`day`, `week`, `month`, `year`). Other providers ignore `recency`.
pub fn chat_recent(
    cfg: &Config,
    provider: &str,
    messages: &[ChatMessage],
    web: bool,
    recency: Option<&str>,
) -> Result<ChatOutput, String> {
    let spec = resolve_spec(provider)?;
    let (key, key_source) = resolve_key(cfg, spec).ok_or_else(|| missing_key_message(spec))?;
    let (model, _) = effective_model(cfg, spec);
    let (base, _) = effective_base(cfg, spec);
    let agent_api = spec.id == "perplexity";
    let base = base.trim_end_matches('/');
    let url = if agent_api {
        format!("{}/v1/agent", base.trim_end_matches("/v1"))
    } else {
        format!("{base}/chat/completions")
    };
    let http = HttpClient::new(cfg.llm_timeout_secs);
    let payload = if agent_api {
        agent_payload(&model, messages, recency)
    } else {
        json!({
            "model": model,
            "messages": messages
                .iter()
                .map(|m| json!({"role": m.role, "content": m.content}))
                .collect::<Vec<_>>(),
            "stream": false,
        })
    };
    // Note: xAI's legacy chat-completions Live Search (`search_parameters`) is
    // deprecated (HTTP 410), so web is not sent for xAI; Perplexity performs
    // live web search by design and returns citations.
    let _ = web;
    let started = Instant::now();
    let extra_headers: Vec<(String, String)> = if spec.id == "opencode" {
        vec![(
            "x-opencode-session".to_string(),
            opencode_session_id().to_string(),
        )]
    } else {
        Vec::new()
    };
    let resp = http
        .post_json_bearer_headers(&url, &key, &payload.to_string(), &extra_headers)
        .map_err(|e| format!("{} request failed: {}", spec.name, redact(&e, &key)))?;
    let latency_ms = started.elapsed().as_millis() as u64;
    if !(200..300).contains(&resp.status) {
        let raw = snippet(&resp.body, 320);
        let msg = redact(&raw, &key);
        let hint = match resp.status {
            401 | 403 => format!(
                " Check the key with `investor-mcp models set-key {}` (current source: {}).",
                spec.id, key_source
            ),
            404 => format!(
                " The model '{model}' may not exist for this provider; try `investor-mcp models set-model {} <model>`.",
                spec.id
            ),
            429 => " Rate limit or quota hit; retry later or choose another provider.".to_string(),
            _ => String::new(),
        };
        return Err(format!(
            "{} API returned HTTP {}: {}{}",
            spec.name, resp.status, msg, hint
        ));
    }
    let val: Value = serde_json::from_str(&resp.body)
        .map_err(|e| format!("{} returned invalid JSON: {e}", spec.name))?;
    if let Some(err) = val.get("error").filter(|e| !e.is_null()) {
        return Err(format!(
            "{} API error: {}",
            spec.name,
            redact(&snippet(&err.to_string(), 320), &key)
        ));
    }
    if agent_api {
        let (content, citations, status) = parse_agent_response(&val);
        if content.trim().is_empty() {
            return Err(format!(
                "{} returned an empty message (status: {})",
                spec.name,
                status.as_deref().unwrap_or("unknown")
            ));
        }
        return Ok(ChatOutput {
            provider_id: spec.id.to_string(),
            provider_name: spec.name.to_string(),
            model,
            content,
            citations,
            usage: val.get("usage").cloned().unwrap_or(Value::Null),
            finish_reason: status,
            latency_ms,
        });
    }
    let choice = val
        .get("choices")
        .and_then(|c| c.as_array())
        .and_then(|a| a.first())
        .ok_or_else(|| format!("{} returned no choices", spec.name))?;
    let message = choice.get("message").cloned().unwrap_or(Value::Null);
    let content = extract_content(&message)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| format!("{} returned an empty message", spec.name))?;
    let citations = extract_citations(&val);
    let usage = val.get("usage").cloned().unwrap_or(Value::Null);
    let finish_reason = choice
        .get("finish_reason")
        .and_then(|x| x.as_str())
        .map(|s| s.to_string());
    Ok(ChatOutput {
        provider_id: spec.id.to_string(),
        provider_name: spec.name.to_string(),
        model,
        content,
        citations,
        usage,
        finish_reason,
        latency_ms,
    })
}

/// Tiny live connectivity test for one provider.
pub fn test_provider(cfg: &Config, provider: &str) -> Result<Value, String> {
    let out = chat(
        cfg,
        provider,
        &[
            ChatMessage::system("You are a connectivity test. Reply with exactly OK."),
            ChatMessage::user("Reply: OK"),
        ],
        false,
    )?;
    Ok(json!({
        "provider": out.provider_id,
        "name": out.provider_name,
        "model": out.model,
        "ok": true,
        "reply": truncate_chars(out.content.trim(), 120),
        "latency_ms": out.latency_ms,
        "usage": out.usage,
    }))
}

/// Parse the pair list style used by CLIs (`xai,perplexity`).
pub fn parse_provider_list(raw: &str) -> Result<Vec<&'static ProviderSpec>, String> {
    let mut out: Vec<&'static ProviderSpec> = Vec::new();
    for part in raw.split(',') {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        let spec = resolve_spec(p)?;
        if !out.iter().any(|x| x.id == spec.id) {
            out.push(spec);
        }
    }
    if out.is_empty() {
        return Err("no providers given".into());
    }
    Ok(out)
}

/// Providers to use: the requested list, or every provider with a key.
pub fn select_providers(
    cfg: &Config,
    requested: Option<&[String]>,
) -> Result<Vec<&'static ProviderSpec>, String> {
    match requested {
        Some(list) if !list.is_empty() => {
            let mut out: Vec<&'static ProviderSpec> = Vec::new();
            for raw in list {
                for spec in parse_provider_list(raw)? {
                    if !out.iter().any(|x| x.id == spec.id) {
                        out.push(spec);
                    }
                }
            }
            Ok(out)
        }
        _ => {
            let configured: Vec<&'static ProviderSpec> = PROVIDERS
                .iter()
                .filter(|p| resolve_key(cfg, p).is_some())
                .collect();
            if configured.is_empty() {
                return Err(
                    "No AI model providers are configured. Add at least one key:\n  investor-mcp models set-key perplexity\n  investor-mcp models set-key xai\n  investor-mcp models set-key muse\n  investor-mcp models set-key opencode\n(or export PERPLEXITY_API_KEY / XAI_API_KEY / MUSE_API_KEY / OPENCODE_API_KEY / OPENCODE_GO_API_KEY) then check with `investor-mcp models`."
                        .into(),
                );
            }
            Ok(configured)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn perplexity_agent_payload_maps_old_sonar_settings() {
        let msgs = [ChatMessage::system("sys"), ChatMessage::user("hi")];
        let p = agent_payload("sonar-pro", &msgs, Some("week"));
        assert_eq!(p["effort"], "fast");
        assert!(p.get("model").is_none() && p.get("messages").is_none());
        assert_eq!(p["instructions"], "sys");
        assert_eq!(p["input"], "hi");
        assert_eq!(p["tools"][0]["filters"]["search_recency_filter"], "week");
        let p = agent_payload("vendor/some-model", &msgs, None);
        assert_eq!(p["model"], "vendor/some-model");
        assert!(p.get("effort").is_none());
        assert_eq!(p["tools"], json!([{"type": "web_search"}]));
    }

    #[test]
    fn perplexity_agent_response_yields_text_and_unique_sources() {
        let v = json!({"status": "completed", "output": [
            {"type": "search_results", "results": [{"id": 1, "url": "https://a"}, {"id": 2, "url": "https://b"}]},
            {"type": "message", "content": [
                {"type": "output_text", "text": "Hello ", "annotations": [{"url": "https://a"}]},
                {"type": "output_text", "text": "there"}]}
        ]});
        let (text, urls, status) = parse_agent_response(&v);
        assert_eq!(text, "Hello there");
        assert_eq!(urls, vec!["https://a", "https://b"]);
        assert_eq!(status.as_deref(), Some("completed"));
    }
    use tempfile::tempdir;

    fn test_cfg(home: &Path) -> Config {
        Config {
            home: home.to_path_buf(),
            http_timeout_secs: 10,
            llm_timeout_secs: 10,
            cache_ttl_secs: 0,
            robinhood_base: "http://127.0.0.1:1".into(),
            robinhood_mcp_url: "http://127.0.0.1:1/mcp".into(),
            gamma_base: "http://127.0.0.1:1".into(),
            clob_base: "http://127.0.0.1:1".into(),
            kalshi_base: "http://127.0.0.1:1".into(),
            stocktwits_base: "http://127.0.0.1:1".into(),
            google_news_base: "http://127.0.0.1:1".into(),
            yahoo_base: "http://127.0.0.1:1".into(),
        }
    }

    #[test]
    fn provider_aliases_resolve() {
        assert_eq!(normalize_provider("Muse 1.1"), Some("muse"));
        assert_eq!(normalize_provider("meta"), Some("muse"));
        assert_eq!(normalize_provider("grok"), Some("xai"));
        assert_eq!(normalize_provider("XAI"), Some("xai"));
        assert_eq!(normalize_provider("pplx"), Some("perplexity"));
        assert_eq!(normalize_provider("nope"), None);
        assert_eq!(
            resolve_spec("muse").unwrap().default_model,
            "muse-ember-1.1"
        );
        assert_eq!(resolve_spec("xai").unwrap().base_url, "https://api.x.ai/v1");
        assert_eq!(
            resolve_spec("perplexity").unwrap().base_url,
            "https://api.perplexity.ai"
        );
        let list = parse_provider_list("muse,xai, perplexity,xai").unwrap();
        assert_eq!(
            list.iter().map(|p| p.id).collect::<Vec<_>>(),
            vec!["muse", "xai", "perplexity"]
        );
        assert!(parse_provider_list("bogus").is_err());
    }

    #[test]
    fn redact_and_response_parsing() {
        assert_eq!(
            redact("error sk-secret-123 occurred", "sk-secret-123"),
            "error *** occurred"
        );
        assert_eq!(redact("nothing", ""), "nothing");
        assert_eq!(
            extract_content(&json!({"content": "hello"})).unwrap(),
            "hello"
        );
        assert_eq!(
            extract_content(&json!({"content": [{"type": "text", "text": "he"}, {"type": "text", "text": "llo"}]})).unwrap(),
            "hello"
        );
        let resp = json!({
            "citations": ["https://a.example/1", "https://a.example/2"],
            "search_results": [{"url": "https://a.example/2"}, {"url": "https://a.example/3"}]
        });
        assert_eq!(
            extract_citations(&resp),
            vec![
                "https://a.example/1",
                "https://a.example/2",
                "https://a.example/3"
            ]
        );
        assert!(extract_citations(&json!({})).is_empty());
    }

    #[test]
    fn reject_obvious_provider_key_mixups() {
        let xai = resolve_spec("xai").unwrap();
        let pplx = resolve_spec("perplexity").unwrap();
        let muse = resolve_spec("muse").unwrap();
        // A Perplexity key saved as xAI -> clear hint to use perplexity.
        let err = validate_key_for_provider(xai, "pplx-abc123").unwrap_err();
        assert!(err.contains("Perplexity"), "{err}");
        assert!(err.contains("models set-key perplexity"), "{err}");
        // An xAI key saved as Perplexity -> hint to use xai.
        let err = validate_key_for_provider(pplx, "xai-abc123").unwrap_err();
        assert!(err.contains("xAI"), "{err}");
        assert!(err.contains("models set-key xai"), "{err}");
        // Either known prefix saved as Muse -> rejected with guidance.
        assert!(validate_key_for_provider(muse, "xai-abc123")
            .unwrap_err()
            .contains("xAI"));
        assert!(validate_key_for_provider(muse, "pplx-abc123")
            .unwrap_err()
            .contains("Perplexity"));
        // Correct placements and unknown formats pass.
        assert_eq!(
            validate_key_for_provider(xai, "xai-abc123").unwrap(),
            "xai-abc123"
        );
        assert_eq!(
            validate_key_for_provider(pplx, "pplx-abc123").unwrap(),
            "pplx-abc123"
        );
        assert_eq!(
            validate_key_for_provider(muse, "some-meta-key-123").unwrap(),
            "some-meta-key-123"
        );
        // General key hygiene still applies.
        assert!(validate_key_for_provider(xai, "xai-abc 123").is_err());
        assert!(validate_key_for_provider(xai, "").is_err());
    }

    #[test]
    fn secrets_and_model_settings_store_roundtrip() {
        let dir = tempdir().unwrap();
        let cfg = test_cfg(dir.path());
        // Use a provider whose env key is not set in this test process.
        assert!(resolve_key(&cfg, resolve_spec("perplexity").unwrap()).is_none());
        let saved = set_key(&cfg, "pplx", "  pplx-test-key-123  ").unwrap();
        assert_eq!(saved["provider"], "perplexity");
        assert!(!saved.to_string().contains("pplx-test-key-123"));
        let path = secrets_path(&cfg);
        assert!(path.exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        let (key, source) = resolve_key(&cfg, resolve_spec("perplexity").unwrap()).unwrap();
        assert_eq!(key, "pplx-test-key-123");
        assert_eq!(source, "secrets.json");
        let status = status(&cfg);
        assert!(!status.to_string().contains("pplx-test-key-123"));
        let pplx = status["providers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == "perplexity")
            .unwrap();
        assert_eq!(pplx["key_configured"], true);
        assert_eq!(pplx["key_source"], "secrets.json");

        // Invalid keys rejected.
        assert!(set_key(&cfg, "perplexity", "").is_err());
        assert!(set_key(&cfg, "perplexity", "has space").is_err());
        assert!(set_key(&cfg, "bogus", "abc").is_err());

        // Model & base overrides persist without touching secrets.
        let m = set_model(&cfg, "xai", "grok-test-model").unwrap();
        assert_eq!(m["model"], "grok-test-model");
        assert_eq!(m["model_source"], "models.json");
        let b = set_base(&cfg, "muse", "http://127.0.0.1:9999/v1/").unwrap();
        assert_eq!(b["base_url"], "http://127.0.0.1:9999/v1");
        assert!(set_base(&cfg, "muse", "ftp://bad").is_err());
        // Only the stored model is overridden; other providers still default.
        let xai_default = effective_model(&cfg, resolve_spec("muse").unwrap()).0;
        assert_eq!(xai_default, "muse-ember-1.1");

        let removed = remove_key(&cfg, "perplexity").unwrap();
        assert_eq!(removed["removed_from_secrets_file"], true);
        assert!(resolve_key(&cfg, resolve_spec("perplexity").unwrap()).is_none());
        // Removing again is a no-op.
        assert_eq!(
            remove_key(&cfg, "perplexity").unwrap()["removed_from_secrets_file"],
            false
        );
    }
}
