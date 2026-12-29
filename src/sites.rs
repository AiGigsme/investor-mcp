//! In-app hosted MCP connections (Sites) — Robinhood's official Trading MCP.
//!
//! Mirrors Ultimate Harness's Sites flow: OAuth 2.1 authorization-code + PKCE
//! (S256) via dynamic client registration, a loopback callback on 127.0.0.1,
//! refresh tokens, and a Streamable-HTTP MCP session (initialize, tools/list,
//! tools/call with JSON or SSE replies). Tokens live owner-only (0600) in
//! `$INVESTOR_MCP_HOME/site_tokens.json` and are never printed or returned.
//! This module only exposes read-only tool calls; order/execution tools are
//! refused here and must be approved by the human in Robinhood's own flow.

use crate::config::Config;
use crate::http::{HttpClient, HttpResponse};
use crate::util::{now_unix, truncate_chars, urlencode, write_private_atomic};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::thread::JoinHandle;
use std::time::Duration;

const MCP_PROTOCOL: &str = "2025-06-18";
const LOGIN_TIMEOUT_SECS: u64 = 300;
pub const ROBINHOOD_SITE: &str = "robinhood";

fn default_auth() -> String {
    "oauth".to_string()
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct SiteTool {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub input_schema: Value,
    #[serde(default)]
    pub read_only: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Site {
    pub name: String,
    pub url: String,
    #[serde(default = "default_auth")]
    pub auth: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub client_id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub preset: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
    #[serde(default)]
    pub tools: Vec<SiteTool>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tools_fetched_at: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub added_at: String,
}

#[derive(Default, Serialize, Deserialize)]
struct SitesFile {
    #[serde(default)]
    sites: Vec<Site>,
}

pub fn sites_path(cfg: &Config) -> PathBuf {
    cfg.home.join("sites.json")
}

pub fn tokens_path(cfg: &Config) -> PathBuf {
    cfg.home.join("site_tokens.json")
}

fn load_sites_at(home: &Path) -> Vec<Site> {
    let path = home.join("sites.json");
    std::fs::read_to_string(&path)
        .ok()
        .and_then(|t| serde_json::from_str::<SitesFile>(&t).ok())
        .map(|f| f.sites)
        .unwrap_or_default()
}

fn save_sites_at(home: &Path, sites: &[Site]) -> Result<(), String> {
    let body = serde_json::to_string_pretty(&SitesFile {
        sites: sites.to_vec(),
    })
    .map_err(|e| format!("could not serialize sites: {e}"))?;
    write_private_atomic(&home.join("sites.json"), body.as_bytes())
}

pub fn get_site(cfg: &Config, name: &str) -> Option<Site> {
    load_sites_at(&cfg.home)
        .into_iter()
        .find(|s| s.name == name)
}

fn default_robinhood_site(url: &str) -> Site {
    Site {
        name: ROBINHOOD_SITE.into(),
        url: url.into(),
        auth: "oauth".into(),
        client_id: String::new(),
        preset: "robinhood".into(),
        notes: "Official Robinhood Trading MCP — sign in with Robinhood OAuth from the investor-mcp dashboard; tokens are stored owner-only on this computer. Read-only tools run directly; equity review/place/cancel is approval-gated by the AI Stock Manager switches.".into(),
        tools: Vec::new(),
        tools_fetched_at: String::new(),
        added_at: String::new(),
    }
}

/// Return the saved Robinhood site without writing anything (used by status
/// views so merely opening the dashboard never mutates state).
pub fn robinhood_site_view(cfg: &Config) -> Site {
    get_site(cfg, ROBINHOOD_SITE).unwrap_or_else(|| default_robinhood_site(&cfg.robinhood_mcp_url))
}

/// Ensure the Robinhood preset exists in `sites.json` and points at the
/// configured official Trading MCP URL, returning the saved site.
pub fn ensure_robinhood(cfg: &Config) -> Result<Site, String> {
    let mut sites = load_sites_at(&cfg.home);
    let now = crate::util::now_iso();
    if let Some(site) = sites.iter_mut().find(|s| s.name == ROBINHOOD_SITE) {
        let mut changed = false;
        if site.url != cfg.robinhood_mcp_url {
            site.url = cfg.robinhood_mcp_url.clone();
            site.client_id.clear();
            site.tools.clear();
            site.tools_fetched_at.clear();
            changed = true;
        }
        if site.auth.is_empty() {
            site.auth = "oauth".into();
            changed = true;
        }
        let out = site.clone();
        if changed {
            save_sites_at(&cfg.home, &sites)?;
        }
        return Ok(out);
    }
    let mut site = default_robinhood_site(&cfg.robinhood_mcp_url);
    site.added_at = now;
    let out = site.clone();
    sites.push(site);
    save_sites_at(&cfg.home, &sites)?;
    Ok(out)
}

fn update_site(cfg: &Config, name: &str, f: impl FnOnce(&mut Site)) -> Result<Site, String> {
    let mut sites = load_sites_at(&cfg.home);
    let Some(site) = sites.iter_mut().find(|s| s.name == name) else {
        return Err(format!("unknown site `{name}`"));
    };
    f(site);
    let out = site.clone();
    save_sites_at(&cfg.home, &sites)?;
    Ok(out)
}

// ---------------------------------------------------------------- tokens

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Tokens {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub expires_at: u64,
    #[serde(default)]
    pub token_endpoint: String,
    #[serde(default)]
    pub client_id: String,
    #[serde(default)]
    pub resource: String,
}

fn load_token_file(cfg: &Config) -> HashMap<String, Tokens> {
    std::fs::read_to_string(tokens_path(cfg))
        .ok()
        .and_then(|t| serde_json::from_str::<HashMap<String, Tokens>>(&t).ok())
        .unwrap_or_default()
}

fn save_token_file(cfg: &Config, map: &HashMap<String, Tokens>) -> Result<(), String> {
    if map.is_empty() {
        let _ = std::fs::remove_file(tokens_path(cfg));
        return Ok(());
    }
    let body = serde_json::to_string_pretty(map)
        .map_err(|e| format!("could not serialize site tokens: {e}"))?;
    write_private_atomic(&tokens_path(cfg), body.as_bytes())
}

fn load_tokens(cfg: &Config, name: &str) -> Option<Tokens> {
    load_token_file(cfg)
        .get(name)
        .cloned()
        .filter(|t| !t.access_token.is_empty())
}

fn save_tokens(cfg: &Config, name: &str, t: &Tokens) -> Result<(), String> {
    let mut map = load_token_file(cfg);
    map.insert(name.to_string(), t.clone());
    save_token_file(cfg, &map)
}

/// Safe, human status of a site's credentials (never the token).
pub fn auth_status(cfg: &Config, site: &Site) -> String {
    match site.auth.as_str() {
        "none" => "no sign-in needed".to_string(),
        _ => match load_tokens(cfg, &site.name) {
            None => "Not signed in".to_string(),
            Some(t) => {
                let left = t.expires_at as i64 - now_unix() as i64;
                if left > 0 {
                    format!(
                        "Signed in · token expires in {}m{}",
                        (left / 60).max(1),
                        if t.refresh_token.is_some() {
                            " (auto-refresh)"
                        } else {
                            ""
                        }
                    )
                } else if t.refresh_token.is_some() {
                    "Signed in · token expired, will refresh automatically".to_string()
                } else {
                    "Session expired · sign in again".to_string()
                }
            }
        },
    }
}

pub fn signed_in(cfg: &Config, site: &Site) -> bool {
    if site.auth == "none" {
        return true;
    }
    match load_tokens(cfg, &site.name) {
        None => false,
        Some(t) => t.expires_at > now_unix() as u64 || t.refresh_token.is_some(),
    }
}

// ----------------------------------------------------------- oauth bits

fn rand_bytes(n: usize) -> Vec<u8> {
    let mut buf = vec![0u8; n];
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        if f.read_exact(&mut buf).is_ok() {
            return buf;
        }
    }
    let seed = format!(
        "{}:{}:{:?}",
        now_unix(),
        std::process::id(),
        std::thread::current().id()
    );
    let mut out = Vec::new();
    let mut i = 0u32;
    while out.len() < n {
        out.extend_from_slice(&Sha256::digest(format!("{seed}:{i}").as_bytes()));
        i += 1;
    }
    out.truncate(n);
    out
}

/// base64url without padding (RFC 4648 §5).
pub fn b64url(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(A[(n >> 18) as usize & 63] as char);
        out.push(A[(n >> 12) as usize & 63] as char);
        if chunk.len() > 1 {
            out.push(A[(n >> 6) as usize & 63] as char);
        }
        if chunk.len() > 2 {
            out.push(A[n as usize & 63] as char);
        }
    }
    out
}

pub fn pkce_pair() -> (String, String) {
    let verifier = b64url(&rand_bytes(32));
    let challenge = b64url(&Sha256::digest(verifier.as_bytes()));
    (verifier, challenge)
}

fn url_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => {
                if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                    out.push(v);
                    i += 2;
                } else {
                    out.push(b'%');
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn check_url(url: &str) -> Result<(), String> {
    if url.starts_with("https://") {
        return Ok(());
    }
    if url.starts_with("http://127.0.0.1") || url.starts_with("http://localhost") {
        return Ok(());
    }
    Err("only https:// URLs (or localhost http for tests) are allowed".into())
}

fn origin_of(url: &str) -> String {
    let parts: Vec<&str> = url.splitn(4, '/').collect();
    if parts.len() >= 3 {
        format!("{}//{}", parts[0], parts[2])
    } else {
        url.trim_end_matches('/').to_string()
    }
}

fn get_json(http: &HttpClient, url: &str) -> Result<Value, String> {
    check_url(url)?;
    let r = http.request("GET", url, "application/json", None, None)?;
    if r.status >= 400 {
        return Err(format!("GET {url}: HTTP {}", r.status));
    }
    serde_json::from_str(&r.body).map_err(|e| format!("GET {url}: bad JSON ({e})"))
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Discovery {
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    pub registration_endpoint: Option<String>,
    pub scopes: String,
}

/// MCP URL -> (401 challenge) protected-resource metadata -> authorization
/// server metadata. Tries the origin-level well-known URL first (what
/// Robinhood serves), then issuer-scoped variants.
pub fn discover(http: &HttpClient, mcp_url: &str) -> Result<Discovery, String> {
    check_url(mcp_url)?;
    let init = json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {
            "protocolVersion": MCP_PROTOCOL,
            "capabilities": {},
            "clientInfo": {"name": "investor-mcp", "version": env!("CARGO_PKG_VERSION")}
        }
    });
    let probe = http.request_with_headers(
        "POST",
        mcp_url,
        &[
            (
                "Accept".into(),
                "application/json, text/event-stream".into(),
            ),
            ("Content-Type".into(), "application/json".into()),
        ],
        Some(&init.to_string()),
    )?;
    let mut resource_meta: Option<String> = None;
    if let Some(h) = &probe.headers.get("www-authenticate") {
        for part in h.split(',') {
            let part = part.trim().trim_start_matches("Bearer").trim();
            if let Some(v) = part.strip_prefix("resource_metadata=") {
                resource_meta = Some(v.trim_matches('"').to_string());
            }
        }
    }
    let origin = origin_of(mcp_url);
    let resource_meta = resource_meta.unwrap_or_else(|| {
        let path = mcp_url
            .strip_prefix(&origin)
            .unwrap_or("")
            .trim_end_matches('/');
        format!("{origin}/.well-known/oauth-protected-resource{path}")
    });
    let meta = get_json(http, &resource_meta)?;
    let auth_server = meta
        .get("authorization_servers")
        .and_then(|a| a.as_array())
        .and_then(|a| a.first())
        .and_then(|a| a.as_str())
        .ok_or("no authorization_servers in the endpoint's resource metadata")?
        .trim_end_matches('/')
        .to_string();
    let as_origin = origin_of(&auth_server);
    let mut candidates = vec![format!(
        "{as_origin}/.well-known/oauth-authorization-server"
    )];
    if auth_server != as_origin {
        candidates.push(format!(
            "{auth_server}/.well-known/oauth-authorization-server"
        ));
        candidates.push(format!("{auth_server}/.well-known/openid-configuration"));
    }
    candidates.push(format!("{as_origin}/.well-known/openid-configuration"));
    let mut as_meta = None;
    for url in candidates {
        if let Ok(v) = get_json(http, &url) {
            if v.get("authorization_endpoint").is_some() && v.get("token_endpoint").is_some() {
                as_meta = Some(v);
                break;
            }
        }
    }
    let as_meta = as_meta.ok_or("could not load the authorization-server metadata")?;
    let field = |k: &str| as_meta.get(k).and_then(|v| v.as_str()).map(str::to_string);
    let scopes = meta
        .get("scopes_supported")
        .and_then(|s| s.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_default();
    let d = Discovery {
        authorization_endpoint: field("authorization_endpoint")
            .ok_or("no authorization_endpoint in auth-server metadata")?,
        token_endpoint: field("token_endpoint")
            .ok_or("no token_endpoint in auth-server metadata")?,
        registration_endpoint: field("registration_endpoint"),
        scopes,
    };
    check_url(&d.authorization_endpoint)?;
    check_url(&d.token_endpoint)?;
    if let Some(r) = &d.registration_endpoint {
        check_url(r)?;
    }
    Ok(d)
}

fn register_client(
    http: &HttpClient,
    reg_ep: &str,
    redirect: &str,
    scope: &str,
) -> Result<String, String> {
    let payload = json!({
        "client_name": "investor-mcp",
        "redirect_uris": [redirect],
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
        "token_endpoint_auth_method": "none",
        "scope": scope
    });
    let r = http.request_with_headers(
        "POST",
        reg_ep,
        &[
            ("Accept".into(), "application/json".into()),
            ("Content-Type".into(), "application/json".into()),
        ],
        Some(&payload.to_string()),
    )?;
    let v: Value = serde_json::from_str(&r.body)
        .map_err(|_| format!("client registration failed: HTTP {}", r.status))?;
    v.get("client_id")
        .and_then(|c| c.as_str())
        .map(str::to_string)
        .ok_or_else(|| format!("client registration gave no client_id (HTTP {})", r.status))
}

fn post_token(http: &HttpClient, token_ep: &str, form: &[(&str, &str)]) -> Result<Tokens, String> {
    let body = form
        .iter()
        .filter(|(_, v)| !v.is_empty())
        .map(|(k, v)| format!("{}={}", k, urlencode(v)))
        .collect::<Vec<_>>()
        .join("&");
    let r = http.request_with_headers(
        "POST",
        token_ep,
        &[
            ("Accept".into(), "application/json".into()),
            (
                "Content-Type".into(),
                "application/x-www-form-urlencoded".into(),
            ),
        ],
        Some(&body),
    )?;
    let v: Value = serde_json::from_str(&r.body)
        .map_err(|_| format!("token request failed: HTTP {}", r.status))?;
    let access = v
        .get("access_token")
        .and_then(|a| a.as_str())
        .ok_or_else(|| {
            format!(
                "token request failed: HTTP {} {}",
                r.status,
                v.get("error")
                    .and_then(|e| e.as_str())
                    .unwrap_or("(no access_token)")
            )
        })?
        .to_string();
    Ok(Tokens {
        access_token: access,
        refresh_token: v
            .get("refresh_token")
            .and_then(|a| a.as_str())
            .map(str::to_string),
        expires_at: now_unix() as u64
            + v.get("expires_in").and_then(|a| a.as_u64()).unwrap_or(3600),
        token_endpoint: token_ep.to_string(),
        ..Default::default()
    })
}

fn refresh_tokens(
    cfg: &Config,
    http: &HttpClient,
    name: &str,
    t: &Tokens,
) -> Result<Tokens, String> {
    let Some(rt) = t.refresh_token.as_deref() else {
        return Err(format!(
            "site `{name}` token expired and has no refresh token; sign in again"
        ));
    };
    let mut next = post_token(
        http,
        &t.token_endpoint,
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", rt),
            ("client_id", &t.client_id),
            ("resource", &t.resource),
        ],
    )?;
    next.client_id = t.client_id.clone();
    next.resource = t.resource.clone();
    if next.refresh_token.is_none() {
        next.refresh_token = t.refresh_token.clone();
    }
    save_tokens(cfg, name, &next)?;
    Ok(next)
}

/// Bearer token for a site, refreshed when it expires within 3 minutes.
pub fn access_token(
    cfg: &Config,
    http: &HttpClient,
    site: &Site,
    force_refresh: bool,
) -> Result<String, String> {
    let t = load_tokens(cfg, &site.name).ok_or_else(|| {
        format!(
            "site `{}` is not signed in — click Sign in with Robinhood in the dashboard",
            site.name
        )
    })?;
    if force_refresh || t.expires_at <= now_unix() as u64 + 180 {
        if t.refresh_token.is_some() {
            return match refresh_tokens(cfg, http, &site.name, &t) {
                Ok(n) => Ok(n.access_token),
                Err(e) => Err(format!(
                    "could not refresh the `{}` sign-in ({e}); sign in again",
                    site.name
                )),
            };
        }
        if t.expires_at <= now_unix() as u64 {
            return Err(format!("site `{}` token expired; sign in again", site.name));
        }
    }
    Ok(t.access_token)
}

// ----------------------------------------------------- login (loopback)

#[derive(Clone, Debug, Default, Serialize)]
pub struct LoginState {
    pub status: String, // waiting | done | error
    pub message: String,
    pub auth_url: String,
    pub started_at: String,
}

static LOGINS: Mutex<Option<HashMap<String, LoginState>>> = Mutex::new(None);

fn set_login(name: &str, st: LoginState) {
    let mut g = LOGINS.lock().unwrap_or_else(|e| e.into_inner());
    g.get_or_insert_with(HashMap::new)
        .insert(name.to_string(), st);
}

pub fn login_state(name: &str) -> Option<LoginState> {
    let g = LOGINS.lock().unwrap_or_else(|e| e.into_inner());
    g.as_ref().and_then(|m| m.get(name).cloned())
}

pub fn clear_login_state(name: &str) {
    let mut g = LOGINS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(m) = g.as_mut() {
        m.remove(name);
    }
}

/// Start an OAuth sign-in: discover, register (or use a fixed client id),
/// open a loopback listener, and return the URL the user must open. A
/// background thread waits (5 min) for the browser callback, exchanges the
/// code, stores the tokens and refreshes the tool list.
pub fn begin_login(
    cfg: &Config,
    http: &HttpClient,
    name: &str,
) -> Result<(String, JoinHandle<Result<String, String>>), String> {
    let site = if name == ROBINHOOD_SITE {
        ensure_robinhood(cfg)?
    } else {
        get_site(cfg, name).ok_or_else(|| format!("unknown site `{name}`"))?
    };
    if site.auth != "oauth" {
        return Err(format!("site `{name}` uses auth={}", site.auth));
    }
    let d = discover(http, &site.url)?;
    let listener = TcpListener::bind("127.0.0.1:0")
        .map_err(|e| format!("cannot open the local sign-in callback: {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let redirect = format!("http://127.0.0.1:{port}/callback");
    let client_id = if !site.client_id.trim().is_empty() {
        site.client_id.trim().to_string()
    } else if let Some(reg) = &d.registration_endpoint {
        register_client(http, reg, &redirect, &d.scopes)?
    } else {
        return Err(format!(
            "`{name}` offers no dynamic client registration; a fixed client id is required"
        ));
    };
    let (verifier, challenge) = pkce_pair();
    let state = b64url(&rand_bytes(16));
    let sep = if d.authorization_endpoint.contains('?') {
        '&'
    } else {
        '?'
    };
    let mut auth_url = format!(
        "{}{sep}response_type=code&client_id={}&redirect_uri={}&state={}&code_challenge={}&code_challenge_method=S256&resource={}",
        d.authorization_endpoint,
        urlencode(&client_id),
        urlencode(&redirect),
        urlencode(&state),
        urlencode(&challenge),
        urlencode(&site.url)
    );
    if !d.scopes.is_empty() {
        auth_url.push_str(&format!("&scope={}", urlencode(&d.scopes)));
    }
    set_login(
        name,
        LoginState {
            status: "waiting".into(),
            message: "Waiting for you to approve in the browser…".into(),
            auth_url: auth_url.clone(),
            started_at: crate::util::now_iso(),
        },
    );
    let cfg2 = cfg.clone();
    let name_s = name.to_string();
    let token_ep = d.token_endpoint.clone();
    let resource = site.url.clone();
    let url_for_state = auth_url.clone();
    let handle = std::thread::spawn(move || {
        let http = HttpClient::new(cfg2.http_timeout_secs);
        let res = wait_for_callback(&listener, &state).and_then(|code| {
            let mut t = post_token(
                &http,
                &token_ep,
                &[
                    ("grant_type", "authorization_code"),
                    ("code", &code),
                    ("redirect_uri", &redirect),
                    ("client_id", &client_id),
                    ("code_verifier", &verifier),
                    ("resource", &resource),
                ],
            )?;
            t.client_id = client_id.clone();
            t.resource = resource.clone();
            save_tokens(&cfg2, &name_s, &t)?;
            let tools = refresh_tools(&cfg2, &http, &name_s)
                .map(|n| format!("{n} tool(s) available"))
                .unwrap_or_else(|e| format!("signed in, but listing tools failed: {e}"));
            Ok(format!("Signed in to Robinhood. {tools}."))
        });
        set_login(
            &name_s,
            LoginState {
                status: if res.is_ok() { "done" } else { "error" }.into(),
                message: match &res {
                    Ok(m) => m.clone(),
                    Err(e) => e.clone(),
                },
                auth_url: url_for_state,
                started_at: crate::util::now_iso(),
            },
        );
        res
    });
    Ok((auth_url, handle))
}

fn wait_for_callback(listener: &TcpListener, state: &str) -> Result<String, String> {
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let deadline = std::time::Instant::now() + Duration::from_secs(LOGIN_TIMEOUT_SECS);
    loop {
        let (mut stream, _) = match listener.accept() {
            Ok(pair) => pair,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if std::time::Instant::now() > deadline {
                    return Err(
                        "sign-in timed out after 5 minutes waiting for the browser".to_string()
                    );
                }
                std::thread::sleep(Duration::from_millis(80));
                continue;
            }
            Err(e) => return Err(format!("sign-in callback failed: {e}")),
        };
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
        let mut reader = BufReader::new(stream.try_clone().map_err(|e| e.to_string())?);
        let mut first = String::new();
        let _ = reader.read_line(&mut first);
        // Read the remaining headers: closing with unread input resets the
        // connection, and the browser shows an error instead of our page.
        let mut header = String::new();
        while reader.read_line(&mut header).is_ok_and(|n| n > 2) {
            header.clear();
        }
        let target = first.split_whitespace().nth(1).unwrap_or("");
        if !target.starts_with("/callback") {
            let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n");
            continue;
        }
        let query = target.split_once('?').map(|(_, q)| q).unwrap_or("");
        let mut code = String::new();
        let mut got_state = String::new();
        let mut err = String::new();
        for pair in query.split('&') {
            if let Some((k, v)) = pair.split_once('=') {
                match k {
                    "code" => code = url_decode(v),
                    "state" => got_state = url_decode(v),
                    "error" => err = url_decode(v),
                    _ => {}
                }
            }
        }
        let ok = err.is_empty() && got_state == state && !code.is_empty();
        let page = if ok {
            "Signed in to Robinhood. You can close this tab and return to investor-mcp at http://127.0.0.1:8787/."
        } else {
            "Sign-in did not complete. Return to investor-mcp and try again."
        };
        let _ = stream.write_all(
            format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
                page.len()
            )
            .as_bytes(),
        );
        if !err.is_empty() {
            return Err(format!("Robinhood refused sign-in: {err}"));
        }
        if got_state != state {
            return Err("sign-in stopped: state mismatch in the callback".to_string());
        }
        if code.is_empty() {
            return Err("sign-in callback had no code".to_string());
        }
        return Ok(code);
    }
}

/// Open a URL in the user's browser unless `INVESTOR_NO_BROWSER` is set.
pub fn open_in_browser(url: &str) -> bool {
    if std::env::var("INVESTOR_NO_BROWSER")
        .map(|v| !v.trim().is_empty() && v.trim() != "0")
        .unwrap_or(false)
    {
        return false;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open").arg(url).spawn().is_ok()
    }
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(url)
            .spawn()
            .is_ok()
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = url;
        false
    }
}

/// Remove stored OAuth tokens for a site. Returns true if tokens existed.
pub fn sign_out(cfg: &Config, name: &str) -> Result<bool, String> {
    clear_login_state(name);
    let mut map = load_token_file(cfg);
    let removed = map.remove(name).is_some();
    save_token_file(cfg, &map)?;
    Ok(removed)
}

// ------------------------------------------------------ MCP over HTTP

pub struct Session<'a> {
    cfg: &'a Config,
    http: &'a HttpClient,
    site: Site,
    token: String,
    session_id: Option<String>,
    next_id: u64,
}

fn parse_body(body: &str, id: u64) -> Result<Value, String> {
    let pick = |v: &Value| -> Result<Value, String> {
        if let Some(err) = v.get("error") {
            return Err(format!("MCP error: {err}"));
        }
        Ok(v.get("result").cloned().unwrap_or(Value::Null))
    };
    if let Ok(v) = serde_json::from_str::<Value>(body.trim()) {
        return pick(&v);
    }
    let mut fallback = None;
    for line in body.lines() {
        let Some(data) = line.strip_prefix("data:") else {
            continue;
        };
        let Ok(v) = serde_json::from_str::<Value>(data.trim()) else {
            continue;
        };
        if v.get("id").and_then(|x| x.as_u64()) == Some(id) {
            return pick(&v);
        }
        if v.get("result").is_some() || v.get("error").is_some() {
            fallback = Some(v);
        }
    }
    match fallback {
        Some(v) => pick(&v),
        None => Err(format!(
            "cannot parse MCP reply: {}",
            truncate_chars(body.trim(), 200)
        )),
    }
}

fn result_text(r: &Value) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(arr) = r.get("content").and_then(|c| c.as_array()) {
        for c in arr {
            if let Some(t) = c.get("text").and_then(|t| t.as_str()) {
                parts.push(t.to_string());
            }
        }
    }
    if let Some(sc) = r.get("structuredContent").filter(|v| !v.is_null()) {
        if parts.is_empty() {
            parts.push(serde_json::to_string_pretty(sc).unwrap_or_else(|_| sc.to_string()));
        }
    }
    if parts.is_empty() {
        return serde_json::to_string_pretty(r).unwrap_or_else(|_| r.to_string());
    }
    parts.join("\n")
}

impl<'a> Session<'a> {
    pub fn connect(cfg: &'a Config, http: &'a HttpClient, site: &Site) -> Result<Self, String> {
        check_url(&site.url)?;
        let token = access_token(cfg, http, site, false)?;
        let mut s = Session {
            cfg,
            http,
            site: site.clone(),
            token,
            session_id: None,
            next_id: 1,
        };
        s.request(
            "initialize",
            json!({
                "protocolVersion": MCP_PROTOCOL,
                "capabilities": {},
                "clientInfo": {"name": "investor-mcp", "version": env!("CARGO_PKG_VERSION")}
            }),
        )?;
        s.notify("notifications/initialized")?;
        Ok(s)
    }

    fn headers(&self) -> Vec<(String, String)> {
        let mut h = vec![
            (
                "Accept".into(),
                "application/json, text/event-stream".into(),
            ),
            ("Content-Type".into(), "application/json".into()),
            ("MCP-Protocol-Version".into(), MCP_PROTOCOL.into()),
        ];
        if !self.token.is_empty() {
            h.push(("Authorization".into(), format!("Bearer {}", self.token)));
        }
        if let Some(sid) = &self.session_id {
            h.push(("Mcp-Session-Id".into(), sid.clone()));
        }
        h
    }

    fn post(&mut self, payload: &Value) -> Result<HttpResponse, String> {
        let r = self.http.request_with_headers(
            "POST",
            &self.site.url,
            &self.headers(),
            Some(&payload.to_string()),
        )?;
        if let Some(sid) = r.headers.get("mcp-session-id") {
            self.session_id = Some(sid.clone());
        }
        Ok(r)
    }

    fn notify(&mut self, method: &str) -> Result<(), String> {
        let r = self.post(&json!({"jsonrpc":"2.0","method":method,"params":{}}))?;
        if r.status >= 400 && r.status != 405 {
            return Err(format!("{method}: HTTP {}", r.status));
        }
        Ok(())
    }

    pub fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next_id;
        self.next_id += 1;
        let payload = json!({"jsonrpc":"2.0","id":id,"method":method,"params":params});
        let mut r = self.post(&payload)?;
        if r.status == 401 && self.site.auth == "oauth" {
            self.token = access_token(self.cfg, self.http, &self.site, true)?;
            r = self.post(&payload)?;
        }
        if r.status == 401 || r.status == 403 {
            return Err(format!(
                "Robinhood sign-in expired or was refused (HTTP {}). Sign in again in the dashboard.",
                r.status
            ));
        }
        if r.status >= 400 {
            return Err(format!(
                "`{}` {method}: HTTP {} {}",
                self.site.name,
                r.status,
                truncate_chars(r.body.trim(), 300)
            ));
        }
        parse_body(&r.body, id)
    }

    pub fn list_tools(&mut self) -> Result<Vec<SiteTool>, String> {
        let mut out = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..50 {
            let params = match &cursor {
                Some(c) => json!({"cursor": c}),
                None => json!({}),
            };
            let r = self.request("tools/list", params)?;
            if let Some(arr) = r.get("tools").and_then(|t| t.as_array()) {
                for t in arr {
                    let Some(name) = t.get("name").and_then(|n| n.as_str()) else {
                        continue;
                    };
                    out.push(SiteTool {
                        name: name.to_string(),
                        description: truncate_chars(
                            t.get("description").and_then(|d| d.as_str()).unwrap_or(""),
                            600,
                        ),
                        input_schema: t
                            .get("inputSchema")
                            .cloned()
                            .unwrap_or_else(|| json!({"type": "object"})),
                        read_only: t
                            .get("annotations")
                            .and_then(|a| a.get("readOnlyHint"))
                            .and_then(|b| b.as_bool())
                            .unwrap_or(false),
                    });
                }
            }
            match r.get("nextCursor").and_then(|c| c.as_str()) {
                Some(c) if !c.is_empty() => cursor = Some(c.to_string()),
                _ => break,
            }
        }
        Ok(out)
    }

    pub fn call_tool(&mut self, tool: &str, args: &Value) -> Result<String, String> {
        let r = self.request("tools/call", json!({"name": tool, "arguments": args}))?;
        let text = result_text(&r);
        if r.get("isError").and_then(|v| v.as_bool()) == Some(true) {
            return Err(format!("tool error: {}", truncate_chars(&text, 2000)));
        }
        Ok(truncate_chars(&text, 12_000))
    }
}

/// Connect, list tools, and cache them on the site. Returns the count.
pub fn refresh_tools(cfg: &Config, http: &HttpClient, name: &str) -> Result<usize, String> {
    let site = if name == ROBINHOOD_SITE {
        ensure_robinhood(cfg)?
    } else {
        get_site(cfg, name).ok_or_else(|| format!("unknown site `{name}`"))?
    };
    let mut s = Session::connect(cfg, http, &site)?;
    let tools = s.list_tools()?;
    let n = tools.len();
    update_site(cfg, name, |st| {
        st.tools = tools;
        st.tools_fetched_at = crate::util::now_iso();
    })?;
    Ok(n)
}

/// Call a **read-only** tool on the site. Order / account-modifying tools are
/// refused here by design: real orders must be approved by the human in
/// Robinhood's own flow through an MCP client.
pub fn call_read_only_tool(
    cfg: &Config,
    http: &HttpClient,
    name: &str,
    tool: &str,
    args: &Value,
) -> Result<String, String> {
    let site = if name == ROBINHOOD_SITE {
        ensure_robinhood(cfg)?
    } else {
        get_site(cfg, name).ok_or_else(|| format!("unknown site `{name}`"))?
    };
    let mut tools = site.tools.clone();
    if tools.is_empty() {
        let mut s = Session::connect(cfg, http, &site)?;
        tools = s.list_tools()?;
        let _ = update_site(cfg, name, |st| {
            st.tools = tools.clone();
            st.tools_fetched_at = crate::util::now_iso();
        });
    }
    let Some(meta) = tools.iter().find(|t| t.name == tool) else {
        return Err(format!(
            "unknown tool `{tool}` on `{name}`; refresh tools to see the catalog"
        ));
    };
    if !meta.read_only {
        return Err(format!(
            "`{tool}` is not marked read-only. Use the approval-gated AI Stock Manager panel for equity orders; other trading/account-changing tools are refused."
        ));
    }
    let mut s = Session::connect(cfg, http, &site)?;
    s.call_tool(tool, args)
}

/// Call one of the allowlisted equity order tools on Robinhood's official
/// Trading MCP (`review_equity_order` is a simulation; `place_equity_order`
/// and `cancel_equity_order` are real writes). The dashboard's trading layer
/// enforces the master switch, explicit approval and Robinhood's human approval
/// setting before allowing placement or cancellation. Other write tools are
/// refused here.
pub fn call_order_tool(
    cfg: &Config,
    http: &HttpClient,
    tool: &str,
    args: &Value,
) -> Result<String, String> {
    if !matches!(
        tool,
        "review_equity_order" | "place_equity_order" | "cancel_equity_order"
    ) {
        return Err(format!("`{tool}` is not an enabled equity order tool"));
    }
    let site = ensure_robinhood(cfg)?;
    let mut s = Session::connect(cfg, http, &site)?;
    s.call_tool(tool, args)
}

/// Safe public view of the Robinhood site connection for the dashboard and
/// API. Never includes tokens or token file contents.
pub fn robinhood_view(cfg: &Config) -> Value {
    let site = robinhood_site_view(cfg);
    let tokens = load_tokens(cfg, &site.name);
    let tools: Vec<Value> = site
        .tools
        .iter()
        .map(|t| {
            json!({
                "name": t.name,
                "description": t.description,
                "read_only": t.read_only,
                "input_schema": t.input_schema
            })
        })
        .collect();
    json!({
        "name": site.name,
        "url": site.url,
        "preset": site.preset,
        "auth": site.auth,
        "notes": site.notes,
        "signed_in": signed_in(cfg, &site),
        "auth_status": auth_status(cfg, &site),
        "token_expires_at": tokens.as_ref().map(|t| t.expires_at),
        "tools_count": tools.len(),
        "read_only_tools_count": site.tools.iter().filter(|t| t.read_only).count(),
        "tools_fetched_at": site.tools_fetched_at,
        "tools": tools,
        "login": login_state(&site.name).map(|l| json!({
            "status": l.status,
            "message": l.message,
            "auth_url": l.auth_url,
            "started_at": l.started_at
        })),
        "tokens_file": tokens_path(cfg).display().to_string(),
        "read_only_only": true
    })
}

// ------------------------------------------------- Robinhood overview

fn tool_json(cfg: &Config, http: &HttpClient, tool: &str, args: Value) -> Result<Value, String> {
    let text = call_read_only_tool(cfg, http, ROBINHOOD_SITE, tool, &args)?;
    serde_json::from_str::<Value>(&text)
        .map_err(|e| format!("{tool} returned non-JSON output: {e}"))
}

fn mask_account(num: &str) -> String {
    let last4: String = num
        .chars()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    if last4.len() == 4 {
        format!("••••{last4}")
    } else {
        "••••".into()
    }
}

fn num_at(v: &Value, path: &[&str]) -> Option<f64> {
    let mut cur = v;
    for k in path {
        cur = cur.get(*k)?;
    }
    crate::util::as_f64(cur)
}

fn str_at<'a>(v: &'a Value, path: &[&str]) -> &'a str {
    let mut cur = v;
    for k in path {
        match cur.get(*k) {
            Some(x) => cur = x,
            None => return "",
        }
    }
    cur.as_str().unwrap_or("")
}

/// Group the discovered Robinhood MCP tools into human-facing coverage
/// categories. Read-only tools are runnable in-app; write/trading tools are
/// listed only and never called by investor-mcp (equity review/place/cancel are
/// reachable only through the approval-gated trading panel).
fn categorize_tool(name: &str, read_only: bool) -> (&'static str, &'static str, &'static str) {
    if !read_only {
        return match name {
            "add_option_to_watchlist"
            | "add_to_watchlist"
            | "create_watchlist"
            | "follow_watchlist"
            | "remove_from_watchlist"
            | "remove_option_from_watchlist"
            | "unfollow_watchlist"
            | "update_watchlist" => ("watchlists_write", "Watchlists — changes", "write"),
            "create_alert" | "delete_alert" | "mark_alerts_read" | "update_alert" => {
                ("alerts_write", "Price alerts — changes", "write")
            }
            "create_scan" | "update_scan_config" | "update_scan_filters" => {
                ("scans_write", "Saved scans — changes", "write")
            }
            n if n.starts_with("place_")
                || n.starts_with("cancel_")
                || n.starts_with("review_")
                || n == "exercise_option"
                || n == "decline_trade_approval"
                || n == "preview_crypto_order" =>
            {
                (
                    "trading",
                    "Order entry, review, cancellation & approvals",
                    "write",
                )
            }
            _ => ("other_write", "Other account changes", "write"),
        };
    }
    if name.contains("bank") || name.contains("credit_") {
        return ("banking", "Banking & credit card", "read_only");
    }
    match name {
        "get_accounts"
        | "get_portfolio"
        | "get_realized_pnl"
        | "get_pnl_trade_history"
        | "get_limited_margin_upgrade_info"
        | "get_option_level_upgrade_info"
        | "get_crypto_account_onboarding_info" => {
            ("accounts", "Accounts, portfolio & PnL", "read_only")
        }
        "get_equity_positions"
        | "get_option_positions"
        | "get_crypto_positions"
        | "get_equity_tax_lots"
        | "get_crypto_tax_lots"
        | "get_equity_orders"
        | "get_option_orders"
        | "get_crypto_orders"
        | "get_advanced_orders" => (
            "positions_orders",
            "Positions, tax lots & order history",
            "read_only",
        ),
        "get_trade_approval_setting" | "get_trade_approvals" => {
            ("approvals", "Trade approvals", "read_only")
        }
        n if n.contains("watchlist") => ("watchlists", "Watchlists", "read_only"),
        n if n.contains("alert") => ("alerts", "Price alerts", "read_only"),
        "get_scans"
        | "preview_scan"
        | "run_scan"
        | "get_scanner_datapoints"
        | "get_scanner_filter_specs" => ("scans", "Saved scans & screeners", "read_only"),
        "get_equity_quotes"
        | "get_crypto_quotes"
        | "get_option_quotes"
        | "get_index_quotes"
        | "get_indexes"
        | "get_equity_price_book"
        | "get_equity_historicals"
        | "get_option_historicals"
        | "get_index_historicals"
        | "get_equity_technical_indicators" => (
            "market_data",
            "Quotes, historicals & technical indicators",
            "read_only",
        ),
        "get_equity_fundamentals"
        | "get_financials"
        | "get_earnings_calendar"
        | "get_earnings_results"
        | "get_equity_analyst_ratings"
        | "get_sec_filing"
        | "get_sec_filing_facts"
        | "get_sec_filing_facts_catalog"
        | "get_sec_filing_index"
        | "get_politician_trades" => (
            "research",
            "Fundamentals, earnings, SEC filings & analyst data",
            "read_only",
        ),
        "get_option_chains"
        | "get_option_instruments"
        | "get_equity_tradability"
        | "get_currency_pairs"
        | "search" => (
            "instruments",
            "Instruments, option chains & search",
            "read_only",
        ),
        _ => ("other_read", "Other read-only tools", "read_only"),
    }
}

pub fn coverage_view(tools: &[SiteTool]) -> Value {
    let order = [
        "accounts",
        "positions_orders",
        "approvals",
        "banking",
        "market_data",
        "research",
        "instruments",
        "watchlists",
        "alerts",
        "scans",
        "trading",
        "watchlists_write",
        "alerts_write",
        "scans_write",
        "other_read",
        "other_write",
    ];
    let mut buckets: HashMap<&'static str, (&'static str, &'static str, Vec<&SiteTool>)> =
        HashMap::new();
    for t in tools {
        let (id, title, mode) = categorize_tool(&t.name, t.read_only);
        buckets
            .entry(id)
            .or_insert_with(|| (title, mode, Vec::new()))
            .2
            .push(t);
    }
    let mut categories: Vec<Value> = Vec::new();
    for id in order {
        let Some((title, mode, list)) = buckets.get(id) else {
            continue;
        };
        let mut sorted = list.clone();
        sorted.sort_by(|a, b| a.name.cmp(&b.name));
        let read_only_count = sorted.iter().filter(|t| t.read_only).count();
        let write_count = sorted.len() - read_only_count;
        categories.push(json!({
            "id": id,
            "name": title,
            "mode": mode,
            "runnable_in_app": *mode == "read_only",
            "count": sorted.len(),
            "read_only_count": read_only_count,
            "write_count": write_count,
            "tools": sorted.iter().map(|t| json!({
                "name": t.name,
                "description": truncate_chars(&t.description, 180),
                "read_only": t.read_only
            })).collect::<Vec<_>>()
        }));
    }
    let read_only = tools.iter().filter(|t| t.read_only).count();
    json!({
        "total_tools": tools.len(),
        "read_only_tools": read_only,
        "write_tools": tools.len() - read_only,
        "categories": categories
    })
}

pub fn not_managed_view() -> Value {
    json!([
        {
            "area": "Daily strategies — 7 Plays, Daily Mover & Ride & Sell",
            "by": "investor-mcp (local)",
            "detail": "Scans public Robinhood data, computes entry/stop/targets and hard exit rules using local heuristics. It does not use your Robinhood account or the Robinhood MCP.",
            "route": "/"
        },
        {
            "area": "Shadow performance & trade ledger",
            "by": "investor-mcp (local simulation)",
            "detail": "Every generated play is shadow-tracked on daily bars at a hypothetical 1% risk per play. These are simulated plan outcomes, not your Robinhood fills.",
            "route": "/summary"
        },
        {
            "area": "Paper trading book",
            "by": "investor-mcp (local paper.json)",
            "detail": "Paper buys/sells use public quotes and write only to a local simulated ledger. The Robinhood MCP has no view of it and it never touches your brokerage account."
        },
        {
            "area": "AI research models (Muse, xAI, Perplexity)",
            "by": "investor-mcp with local provider keys",
            "detail": "Optional AI research and strategy proposals call your configured model providers directly; they are separate from the Robinhood MCP connection."
        },
        {
            "area": "Autonomous or unattended trading",
            "by": "Not done while the AI Stock Manager switch is OFF",
            "detail": "The app never trades by itself while the AI Stock Manager switch is OFF. Equity order preview/place/cancel is available only through the approval-gated trading panel: manager ON + your explicit approval click, and while Require my approval is ON Robinhood human trade approval must also be ON so orders wait for you in the Robinhood app. Turning Require my approval OFF is a separate, explicit opt-in to autonomous operation. Options/crypto orders, watchlist/alert/scan edits and all other write MCP tools remain refused."
        },
        {
            "area": "Changing trade-approval settings",
            "by": "Robinhood app only",
            "detail": "The MCP can read whether human approval is required (trade-approval tools), but it cannot change the setting — change it in the Robinhood app. investor-mcp never changes it either."
        },
        {
            "area": "Deposits, withdrawals, transfers, statements & tax documents",
            "by": "Robinhood app / not in the MCP tool catalog",
            "detail": "The discovered Robinhood MCP tools do not include money movement or tax-document actions. Use the Robinhood app for these."
        },
        {
            "area": "Public market data used by the strategies",
            "by": "Public Robinhood endpoints (no OAuth)",
            "detail": "Quotes, daily bars, movers and earnings dates come from unauthenticated public endpoints even when you are signed out. Signing in to the MCP does not change how the strategy screens are built."
        }
    ])
}

/// Everything the `/robinhood` investing screen needs beyond the raw site
/// view: connected accounts (masked), portfolios, equity positions with quotes,
/// approval status, and the managed / not-managed coverage map. Read-only
/// Robinhood tools only. Tokens are never included.
pub fn robinhood_overview(cfg: &Config, http: &HttpClient) -> Value {
    let site = robinhood_site_view(cfg);
    let connected = signed_in(cfg, &site);
    let mut view = robinhood_view(cfg);
    if connected && site.tools.is_empty() {
        let _ = refresh_tools(cfg, http, ROBINHOOD_SITE);
        view = robinhood_view(cfg);
    }
    let tools: Vec<SiteTool> = get_site(cfg, ROBINHOOD_SITE)
        .map(|s| s.tools)
        .unwrap_or_default();
    let coverage = coverage_view(&tools);
    let not_managed = not_managed_view();
    let base = json!({
        "ok": true,
        "connected": connected,
        "generated_at": crate::util::now_iso(),
        "generated_at_et": crate::util::format_eastern(now_unix()),
        "connection": view,
        "coverage": coverage,
        "not_managed": not_managed,
        "accounts": [],
        "positions": [],
        "warnings": []
    });
    if !connected {
        return base;
    }
    let mut warnings: Vec<String> = Vec::new();
    let accounts_val = match tool_json(cfg, http, "get_accounts", json!({})) {
        Ok(v) => v,
        Err(e) => {
            let mut out = base;
            out["accounts"] = json!([]);
            out["accounts_error"] = json!(e);
            return out;
        }
    };
    let accounts_raw = accounts_val
        .pointer("/data/accounts")
        .and_then(|a| a.as_array())
        .cloned()
        .unwrap_or_default();
    let mut accounts: Vec<Value> = Vec::new();
    let mut all_symbols: Vec<String> = Vec::new();
    for a in &accounts_raw {
        let number = str_at(a, &["account_number"]).to_string();
        let mut item = json!({
            "account_number": number,
            "account_mask": mask_account(&number),
            "nickname": str_at(a, &["nickname"]),
            "type": str_at(a, &["type"]),
            "brokerage_account_type": str_at(a, &["brokerage_account_type"]),
            "is_default": a.get("is_default").and_then(|x| x.as_bool()).unwrap_or(false),
            "agentic_allowed": a.get("agentic_allowed").and_then(|x| x.as_bool()).unwrap_or(false),
            "state": str_at(a, &["state"]),
            "option_level": str_at(a, &["option_level"]),
            "warnings": []
        });
        if number.is_empty() {
            warnings.push("an account had no account_number".into());
            continue;
        }
        let mut acct_warnings: Vec<String> = Vec::new();
        // Portfolio / balances.
        match tool_json(
            cfg,
            http,
            "get_portfolio",
            json!({"account_number": number}),
        ) {
            Ok(p) => {
                let d = p.get("data").unwrap_or(&p);
                item["portfolio"] = json!({
                    "total_value": num_at(d, &["total_value"]),
                    "cash": num_at(d, &["cash"]),
                    "equity_value": num_at(d, &["equity_value"]),
                    "options_value": num_at(d, &["options_value"]),
                    "crypto_value": num_at(d, &["crypto_value"]),
                    "buying_power": num_at(d, &["buying_power", "buying_power"]),
                    "currency": if str_at(d, &["currency"]).is_empty() { "USD".to_string() } else { str_at(d, &["currency"]).to_string() }
                });
            }
            Err(e) => acct_warnings.push(format!("portfolio unavailable: {e}")),
        }
        // Equity positions.
        let mut positions: Vec<Value> = Vec::new();
        match tool_json(
            cfg,
            http,
            "get_equity_positions",
            json!({"account_number": number, "nonzero": true}),
        ) {
            Ok(p) => {
                let arr = p
                    .pointer("/data/positions")
                    .and_then(|x| x.as_array())
                    .cloned()
                    .unwrap_or_default();
                for pos in arr {
                    let sym = str_at(&pos, &["symbol"]).to_ascii_uppercase();
                    let qty = num_at(&pos, &["quantity"]).unwrap_or(0.0);
                    if sym.is_empty() || qty == 0.0 {
                        continue;
                    }
                    if !all_symbols.contains(&sym) {
                        all_symbols.push(sym.clone());
                    }
                    positions.push(json!({
                        "symbol": sym,
                        "quantity": qty,
                        "average_buy_price": num_at(&pos, &["average_buy_price"]),
                        "shares_available_for_sells": num_at(&pos, &["shares_available_for_sells"]),
                        "account_mask": mask_account(&number),
                        "account_label": account_label(a, &number),
                    }));
                }
            }
            Err(e) => acct_warnings.push(format!("equity positions unavailable: {e}")),
        }
        item["positions"] = json!(positions);
        // Approval setting + pending approvals (agentic-enabled accounts only;
        // Robinhood rejects these calls for ordinary accounts).
        let agentic = a
            .get("agentic_allowed")
            .and_then(|x| x.as_bool())
            .unwrap_or(false);
        if agentic {
            match tool_json(
                cfg,
                http,
                "get_trade_approval_setting",
                json!({"account_number": number}),
            ) {
                Ok(v) => {
                    let human = v
                        .pointer("/data/setting/human_must_approve_trades")
                        .and_then(|x| x.as_bool());
                    item["human_must_approve_trades"] = json!(human);
                }
                Err(e) => {
                    acct_warnings.push(format!("approval setting unavailable: {e}"));
                    item["human_must_approve_trades"] = Value::Null;
                }
            }
            match tool_json(
                cfg,
                http,
                "get_trade_approvals",
                json!({"account_number": number}),
            ) {
                Ok(v) => {
                    let arr = v
                        .pointer("/data/approvals")
                        .and_then(|x| x.as_array())
                        .cloned()
                        .unwrap_or_default();
                    let titles: Vec<String> = arr
                        .iter()
                        .take(5)
                        .map(|x| {
                            let t = str_at(x, &["title"]);
                            if t.is_empty() {
                                "Pending approval".to_string()
                            } else {
                                t.to_string()
                            }
                        })
                        .collect();
                    item["pending_approvals_count"] = json!(arr.len());
                    item["pending_approval_titles"] = json!(titles);
                }
                Err(e) => {
                    acct_warnings.push(format!("pending approvals unavailable: {e}"));
                    item["pending_approvals_count"] = Value::Null;
                    item["pending_approval_titles"] = json!([]);
                }
            }
        } else {
            item["human_must_approve_trades"] = Value::Null;
            item["pending_approvals_count"] = Value::Null;
            item["pending_approval_titles"] = json!([]);
        }
        if !acct_warnings.is_empty() {
            item["warnings"] = json!(acct_warnings);
            warnings.extend(acct_warnings.iter().cloned());
        }
        accounts.push(item);
    }

    // Live quotes for held equity symbols (best effort).
    let mut quote_map: HashMap<String, f64> = HashMap::new();
    if !all_symbols.is_empty() {
        match tool_json(
            cfg,
            http,
            "get_equity_quotes",
            json!({"symbols": all_symbols}),
        ) {
            Ok(q) => {
                if let Some(results) = q.pointer("/data/results").and_then(|x| x.as_array()) {
                    for r in results {
                        let sym = str_at(r, &["symbol"]).to_ascii_uppercase();
                        let price = num_at(r, &["quote", "last_trade_price"])
                            .or_else(|| num_at(r, &["close", "price"]));
                        if let (false, Some(p)) = (sym.is_empty(), price) {
                            quote_map.insert(sym, p);
                        }
                    }
                }
            }
            Err(e) => warnings.push(format!("equity quotes unavailable: {e}")),
        }
    }
    // Enrich positions and build the combined positions table.
    let mut flat_positions: Vec<Value> = Vec::new();
    for acct in &mut accounts {
        let mask = str_at(acct, &["account_mask"]).to_string();
        let label = str_at(acct, &["nickname"]);
        let acct_label = if label.is_empty() {
            mask.clone()
        } else {
            format!("{label} · {mask}")
        };
        if let Some(arr) = acct.get("positions").and_then(|p| p.as_array()).cloned() {
            let mut enriched: Vec<Value> = Vec::new();
            for mut pos in arr {
                let sym = str_at(&pos, &["symbol"]).to_string();
                let qty = num_at(&pos, &["quantity"]).unwrap_or(0.0);
                let avg = num_at(&pos, &["average_buy_price"]);
                let price = quote_map.get(&sym).copied();
                let market_value = price.map(|p| p * qty);
                let cost = avg.map(|a| a * qty);
                let unrealized = match (market_value, cost) {
                    (Some(m), Some(c)) => Some(m - c),
                    _ => None,
                };
                let unrealized_pct = match (unrealized, cost) {
                    (Some(u), Some(c)) if c > 0.0 => Some(u / c * 100.0),
                    _ => None,
                };
                pos["account_label"] = json!(acct_label);
                pos["last_price"] = json!(price);
                pos["market_value"] = json!(market_value.map(|x| crate::util::round_to(x, 2)));
                pos["unrealized_pnl"] = json!(unrealized.map(|x| crate::util::round_to(x, 2)));
                pos["unrealized_pnl_pct"] =
                    json!(unrealized_pct.map(|x| crate::util::round_to(x, 2)));
                enriched.push(pos.clone());
                flat_positions.push(pos);
            }
            acct["positions"] = json!(enriched);
        }
    }
    let mut out = base;
    out["accounts"] = json!(accounts);
    out["positions"] = json!(flat_positions);
    out["warnings"] = json!(warnings);
    out
}

/// Best-effort size of the agentic Robinhood MCP account for position
/// sizing: reads the read-only account list + portfolio when the user is
/// signed in. Returns None when signed out or unavailable (never an error).
pub fn robinhood_account_size(cfg: &Config, http: &HttpClient) -> Option<f64> {
    let site = robinhood_site_view(cfg);
    if !signed_in(cfg, &site) {
        return None;
    }
    let accts = tool_json(cfg, http, "get_accounts", json!({})).ok()?;
    let arr = accts.pointer("/data/accounts")?.as_array()?;
    let chosen = arr
        .iter()
        .find(|a| a.get("agentic_allowed").and_then(|x| x.as_bool()) == Some(true))
        .or_else(|| {
            arr.iter()
                .find(|a| a.get("is_default").and_then(|x| x.as_bool()) == Some(true))
        })
        .or_else(|| arr.first())?;
    let number = chosen.get("account_number")?.as_str()?;
    if number.is_empty() {
        return None;
    }
    let p = tool_json(
        cfg,
        http,
        "get_portfolio",
        json!({"account_number": number}),
    )
    .ok()?;
    let d = p.get("data").unwrap_or(&p);
    let vals = [
        num_at(d, &["total_value"]),
        num_at(d, &["cash"]),
        num_at(d, &["buying_power", "buying_power"]),
    ];
    vals.into_iter()
        .flatten()
        .find(|v| v.is_finite() && *v >= 1.0)
}

fn account_label(a: &Value, number: &str) -> String {
    let nick = str_at(a, &["nickname"]);
    let mask = mask_account(number);
    if nick.is_empty() {
        mask
    } else {
        format!("{nick} · {mask}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn b64url_matches_rfc4648_vectors() {
        assert_eq!(b64url(b""), "");
        assert_eq!(b64url(b"f"), "Zg");
        assert_eq!(b64url(b"fo"), "Zm8");
        assert_eq!(b64url(b"foo"), "Zm9v");
        assert_eq!(b64url(b"foob"), "Zm9vYg");
        assert_eq!(b64url(b"fooba"), "Zm9vYmE");
        assert_eq!(b64url(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn pkce_pair_is_s256_and_url_safe() {
        let (v, c) = pkce_pair();
        assert!(v.len() >= 43 && !v.contains('=') && !v.contains('+') && !v.contains('/'));
        assert_eq!(c, b64url(&Sha256::digest(v.as_bytes())));
        let (v2, _) = pkce_pair();
        assert_ne!(v, v2);
    }

    #[test]
    fn check_url_requires_https_or_localhost() {
        assert!(check_url("https://agent.robinhood.com/mcp/trading").is_ok());
        assert!(check_url("http://127.0.0.1:1234/mcp").is_ok());
        assert!(check_url("http://evil.example/mcp").is_err());
        assert!(check_url("file:///etc/passwd").is_err());
    }

    #[test]
    fn sites_file_tokens_permissions_and_signout() {
        let dir = tempdir().unwrap();
        let cfg = Config {
            home: dir.path().to_path_buf(),
            ..Config::from_env()
        };
        let site = ensure_robinhood(&cfg).unwrap();
        assert_eq!(site.name, "robinhood");
        assert_eq!(site.auth, "oauth");
        assert_eq!(sites_path(&cfg), dir.path().join("sites.json"));
        assert!(sites_path(&cfg).exists());
        assert!(!signed_in(&cfg, &site));
        assert!(auth_status(&cfg, &site).contains("Not signed in"));
        let toks = Tokens {
            access_token: "secret-access-value".into(),
            refresh_token: Some("secret-refresh-value".into()),
            expires_at: now_unix() as u64 + 3600,
            token_endpoint: "https://example.test/token".into(),
            client_id: "cid".into(),
            resource: cfg.robinhood_mcp_url.clone(),
        };
        save_tokens(&cfg, "robinhood", &toks).unwrap();
        assert!(signed_in(&cfg, &site));
        assert!(auth_status(&cfg, &site).contains("auto-refresh"));
        // The view never exposes token values.
        let view = robinhood_view(&cfg).to_string();
        assert!(!view.contains("secret-access-value"));
        assert!(!view.contains("secret-refresh-value"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(tokens_path(&cfg))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }
        assert!(sign_out(&cfg, "robinhood").unwrap());
        assert!(!signed_in(&cfg, &site));
        assert!(!tokens_path(&cfg).exists());
    }
}
