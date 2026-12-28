//! Blocking HTTP helper built on ureq, with a tiny TTL JSON cache.

use serde_json::Value;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub struct HttpResponse {
    pub status: u16,
    pub headers: HashMap<String, String>,
    pub body: String,
}

pub struct HttpClient {
    agent: ureq::Agent,
    cache: Mutex<HashMap<String, (Instant, Value)>>,
}

fn host_of(url: &str) -> &str {
    url.split('/').nth(2).unwrap_or(url)
}

fn snippet(body: &str) -> String {
    let clean: String = body.split_whitespace().collect::<Vec<_>>().join(" ");
    let short: String = clean.chars().take(280).collect();
    if short.is_empty() {
        "(empty body)".to_string()
    } else {
        short
    }
}

impl HttpClient {
    pub fn new(timeout_secs: u64) -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(8))
            .timeout(Duration::from_secs(timeout_secs))
            .user_agent(concat!(
                "investor-mcp/",
                env!("CARGO_PKG_VERSION"),
                " (public market research; +local)"
            ))
            .build();
        HttpClient {
            agent,
            cache: Mutex::new(HashMap::new()),
        }
    }

    fn marshal(
        &self,
        url: &str,
        result: Result<ureq::Response, ureq::Error>,
    ) -> Result<HttpResponse, String> {
        match result {
            Ok(resp) => {
                let status = resp.status();
                let mut headers = HashMap::new();
                for name in resp.headers_names() {
                    if let Some(v) = resp.header(&name) {
                        headers.insert(name.to_ascii_lowercase(), v.to_string());
                    }
                }
                let body = resp
                    .into_string()
                    .map_err(|e| format!("could not read response from {}: {e}", host_of(url)))?;
                Ok(HttpResponse {
                    status,
                    headers,
                    body,
                })
            }
            Err(ureq::Error::Status(code, resp)) => {
                let mut headers = HashMap::new();
                for name in resp.headers_names() {
                    if let Some(v) = resp.header(&name) {
                        headers.insert(name.to_ascii_lowercase(), v.to_string());
                    }
                }
                let body = resp.into_string().unwrap_or_default();
                Ok(HttpResponse {
                    status: code,
                    headers,
                    body,
                })
            }
            Err(ureq::Error::Transport(t)) => {
                Err(format!("network error calling {}: {t}", host_of(url)))
            }
        }
    }

    /// Raw request that returns non-2xx responses as `Ok(HttpResponse)`.
    pub fn request(
        &self,
        method: &str,
        url: &str,
        accept: &str,
        body: Option<&str>,
        content_type: Option<&str>,
    ) -> Result<HttpResponse, String> {
        let result = match method {
            "GET" => self.agent.get(url).set("Accept", accept).call(),
            "POST" => {
                let req = self
                    .agent
                    .post(url)
                    .set("Accept", accept)
                    .set("Content-Type", content_type.unwrap_or("application/json"));
                req.send_string(body.unwrap_or(""))
            }
            other => return Err(format!("unsupported HTTP method {other}")),
        };
        self.marshal(url, result)
    }

    /// POST JSON with an Authorization: Bearer header. The bearer value is
    /// never logged; callers must redact it from any error message they show.
    pub fn post_json_bearer(
        &self,
        url: &str,
        bearer: &str,
        body: &str,
    ) -> Result<HttpResponse, String> {
        self.post_json_bearer_headers(url, bearer, body, &[])
    }

    /// POST JSON with an Authorization: Bearer header and extra request
    /// headers (for providers that require e.g. `x-opencode-session`).
    pub fn post_json_bearer_headers(
        &self,
        url: &str,
        bearer: &str,
        body: &str,
        extra: &[(String, String)],
    ) -> Result<HttpResponse, String> {
        let mut headers = vec![
            ("Accept".into(), "application/json".into()),
            ("Content-Type".into(), "application/json".into()),
            ("Authorization".into(), format!("Bearer {bearer}")),
        ];
        headers.extend(extra.iter().cloned());
        self.request_with_headers("POST", url, &headers, Some(body))
    }

    /// Raw request with arbitrary headers (used for OAuth + hosted MCP
    /// sessions). Non-2xx responses are returned as `Ok(HttpResponse)` so
    /// callers can inspect 401 challenges and MCP error bodies. Never logs
    /// header values.
    pub fn request_with_headers(
        &self,
        method: &str,
        url: &str,
        headers: &[(String, String)],
        body: Option<&str>,
    ) -> Result<HttpResponse, String> {
        let mut req = self.agent.request(method, url);
        for (k, v) in headers {
            req = req.set(k, v);
        }
        let result = if method.eq_ignore_ascii_case("POST") {
            req.send_string(body.unwrap_or(""))
        } else {
            req.call()
        };
        self.marshal(url, result)
    }

    pub fn get_text(&self, url: &str, accept: &str) -> Result<String, String> {
        let resp = self.request("GET", url, accept, None, None)?;
        if !(200..300).contains(&resp.status) {
            return Err(format!(
                "HTTP {} from {}: {}",
                resp.status,
                host_of(url),
                snippet(&resp.body)
            ));
        }
        Ok(resp.body)
    }

    pub fn get_json(&self, url: &str, ttl: Duration) -> Result<Value, String> {
        if !ttl.is_zero() {
            if let Ok(cache) = self.cache.lock() {
                if let Some((at, value)) = cache.get(url) {
                    if at.elapsed() < ttl {
                        return Ok(value.clone());
                    }
                }
            }
        }
        let body = self.get_text(url, "application/json")?;
        let value: Value = serde_json::from_str(&body)
            .map_err(|e| format!("invalid JSON from {}: {e}", host_of(url)))?;
        if !ttl.is_zero() {
            if let Ok(mut cache) = self.cache.lock() {
                if cache.len() > 256 {
                    cache.retain(|_, (at, _)| at.elapsed() < Duration::from_secs(300));
                }
                cache.insert(url.to_string(), (Instant::now(), value.clone()));
            }
        }
        Ok(value)
    }
}
