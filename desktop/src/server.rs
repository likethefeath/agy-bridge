// Embedded HTTP/SSE bridge server (axum + reqwest) with full CloudCode,
// Gemini <-> OpenAI streaming/tool conversion, Google passthrough, and API endpoints.

use std::collections::BTreeMap;
use std::error::Error as StdError;
use std::fs;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Router;
use bytes::Bytes;
use futures_util::StreamExt;
use serde_json::{json, Map, Value};
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;

use crate::antigravity::{
    antigravity_status, open_antigravity_app, open_antigravity_ide, set_antigravity,
};
use crate::app_patch::{app_status, set_antigravity_app, validate_app_asar_path};
use crate::config::{
    clean_api_key, constant_time_eq, is_loopback_host, resolve_api_key_for_target, save_config,
    validate_base_url, validate_model_id, validate_model_map, AppState, PLACEHOLDERS,
};
use crate::convert::{gemini_to_openai, openai_chunk_to_gemini, openai_to_gemini};

const BRIDGE_PROJECT: &str = "ag-bridge-project";
const GOOGLE_CLOUDCODE_BASE: &str = "https://daily-cloudcode-pa.googleapis.com";
const MAX_API_BODY_BYTES: usize = 256 * 1024;
const MAX_PROXY_BODY_BYTES: usize = 64 * 1024 * 1024;

const CLOUDCODE_LOCAL_ACTIONS: &[&str] = &[
    "loadCodeAssist",
    "onboardUser",
    "fetchAvailableModels",
    "fetchUserInfo",
    "setUserSettings",
    "fetchAdminControls",
    "retrieveUserQuotaSummary",
    "retrieveUserQuota",
    "recordCodeAssistMetrics",
    "listExperiments",
    "writeTrajectoryAcls",
    "countTokens",
];

pub async fn run_server(state: Arc<AppState>) {
    let (host, port) = {
        let cfg = state.cfg.read().unwrap();
        (cfg.host.clone(), cfg.port)
    };
    if !is_loopback_host(&host) && !state.allow_non_loopback {
        *state.server_error.write().unwrap() = Some(format!(
            "Host bind \"{host}\" bukan loopback. Set BRIDGE_ALLOW_NON_LOOPBACK=1 jika benar-benar ingin membuka akses jaringan."
        ));
        return;
    }
    let addr_str = format!("{host}:{port}");
    let addr: SocketAddr = match addr_str.parse() {
        Ok(a) => a,
        Err(e) => {
            *state.server_error.write().unwrap() = Some(format!("Alamat bind tidak valid ({addr_str}): {e}"));
            return;
        }
    };

    let listener = match TcpListener::bind(addr).await {
        Ok(l) => l,
        Err(e) => {
            let msg = if e.kind() == std::io::ErrorKind::AddrInUse {
                format!("Port {port} sudah dipakai — kemungkinan AGY Bridge lain sedang berjalan.")
            } else {
                format!("Gagal bind {addr}: {e}")
            };
            *state.server_error.write().unwrap() = Some(msg);
            return;
        }
    };

    *state.server_ready.write().unwrap() = true;
    *state.server_error.write().unwrap() = None;

    let app = Router::new().fallback(dispatch).with_state(state.clone());
    if let Err(e) = axum::serve(listener, app).await {
        *state.server_error.write().unwrap() = Some(format!("Server berhenti: {e}"));
    }
}

fn collapse_slashes(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_slash = false;
    for ch in raw.chars() {
        if ch == '/' {
            if !prev_slash {
                out.push('/');
            }
            prev_slash = true;
        } else {
            out.push(ch);
            prev_slash = false;
        }
    }
    if !out.starts_with('/') {
        out.insert(0, '/');
    }
    out
}

/// Format `reqwest::Error` with its full `source()` chain so timeouts,
/// connection resets, and TLS/HTTP causes are never hidden behind the generic
/// `"error sending request for url (...)"` message.
pub fn format_reqwest_err(e: &reqwest::Error) -> String {
    let mut causes = Vec::new();
    let mut cur = e.source();
    while let Some(src) = cur {
        let s = src.to_string();
        if !s.is_empty() && causes.last().map(String::as_str) != Some(s.as_str()) {
            causes.push(s);
        }
        cur = src.source();
    }
    if e.is_timeout() {
        if causes.is_empty() {
            return "timeout menunggu respons server".to_string();
        }
        return format!("timeout menunggu respons server ({})", causes.join(" -> "));
    }
    if causes.is_empty() {
        e.to_string()
    } else {
        format!("{e}: {}", causes.join(" -> "))
    }
}

fn json_resp(status: StatusCode, val: Value) -> Response {
    let mut headers = HeaderMap::new();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json"));
    (status, headers, val.to_string()).into_response()
}

fn http_to_grpc_status(code: u16) -> &'static str {
    match code {
        400 => "INVALID_ARGUMENT",
        401 => "UNAUTHENTICATED",
        403 => "PERMISSION_DENIED",
        404 => "NOT_FOUND",
        429 => "RESOURCE_EXHAUSTED",
        502 | 503 | 504 => "UNAVAILABLE",
        _ => "INTERNAL",
    }
}

pub fn public_status_json(state: &AppState) -> Value {
    let cfg = state.cfg.read().unwrap().clone();
    let placeholders: Vec<Value> = PLACEHOLDERS
        .iter()
        .map(|(id, name)| json!({ "id": id, "name": name }))
        .collect();
    let recent = state.snapshot_requests(15);
    let ag = antigravity_status(cfg.port, None);
    let app = app_status(cfg.port, None);
    json!({
        "ok": true,
        "status": "ok",
        "mode": "custom",
        "service": "ag-bridge",
        "baseUrl": cfg.base_url,
        "defaultModel": if cfg.default_model.is_empty() { Value::Null } else { Value::String(cfg.default_model) },
        "modelMap": cfg.model_map,
        "placeholders": placeholders,
        "port": cfg.port,
        "hasApiKey": !cfg.api_key.is_empty(),
        "activity_ms": state.activity_age_ms(),
        "recentRequests": recent,
        "antigravity": ag,
        "app": app,
    })
}

pub fn health_status_json() -> Value {
    json!({
        "ok": true,
        "status": "ok",
        "service": "ag-bridge",
        "version": crate::config::APP_VERSION,
    })
}

fn is_allowed_host_header(headers: &HeaderMap, port: u16, allow_non_loopback: bool) -> bool {
    if allow_non_loopback {
        return true;
    }
    let Some(h) = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_ascii_lowercase())
    else {
        return false;
    };
    h == format!("127.0.0.1:{port}") || h == format!("localhost:{port}") || h == format!("[::1]:{port}")
}

fn is_allowed_origin_and_fetch_site(headers: &HeaderMap, port: u16, allow_non_loopback: bool) -> bool {
    if let Some(site) = headers
        .get("sec-fetch-site")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
    {
        if site != "same-origin" && site != "none" {
            return false;
        }
    }
    let Some(origin) = headers
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
    else {
        return true;
    };
    if allow_non_loopback {
        if let Some(host) = headers
            .get(header::HOST)
            .and_then(|v| v.to_str().ok())
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
        {
            return origin == format!("http://{host}") || origin == format!("https://{host}");
        }
        return false;
    }
    origin == format!("http://127.0.0.1:{port}")
        || origin == format!("http://localhost:{port}")
        || origin == format!("http://[::1]:{port}")
}

fn has_valid_admin_token(headers: &HeaderMap, expected: Option<&str>) -> bool {
    let Some(expected_tok) = expected.filter(|s| !s.is_empty()) else {
        return false;
    };
    let Some(got) = headers
        .get("x-bridge-token")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return false;
    };
    constant_time_eq(got.as_bytes(), expected_tok.as_bytes())
}

fn has_json_content_type(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(';').next())
        .map(|s| s.trim().eq_ignore_ascii_case("application/json"))
        .unwrap_or(false)
}

async fn read_body_bytes_limited(req: Request, max_bytes: usize) -> Result<Bytes, (StatusCode, String)> {
    axum::body::to_bytes(req.into_body(), max_bytes)
        .await
        .map_err(|e| {
            let msg = e.to_string();
            if msg.to_ascii_lowercase().contains("length limit") {
                (
                    StatusCode::PAYLOAD_TOO_LARGE,
                    format!("Ukuran body melebihi batas ({} KB).", max_bytes / 1024),
                )
            } else {
                (StatusCode::BAD_REQUEST, format!("gagal membaca body: {msg}"))
            }
        })
}

async fn read_body_bytes(req: Request) -> Result<Bytes, String> {
    read_body_bytes_limited(req, MAX_PROXY_BODY_BYTES)
        .await
        .map_err(|(_, msg)| msg)
}

async fn dispatch(State(state): State<Arc<AppState>>, req: Request) -> Response {
    state.touch_activity();
    let method = req.method().clone();
    let uri = req.uri().clone();
    let path = collapse_slashes(uri.path());
    let qs = uri.query().map(|q| format!("?{q}")).unwrap_or_default();

    if path == "/health" || path == "/status" {
        return json_resp(StatusCode::OK, health_status_json());
    }
    if path == "/" || path == "/ui" {
        return json_resp(
            StatusCode::OK,
            json!({
                "service": "ag-bridge-desktop",
                "version": crate::config::APP_VERSION,
                "status": "ok"
            }),
        );
    }
    if path.starts_with("/api/") {
        return handle_api(state, method, &path, req).await;
    }
    if method == Method::GET && path.ends_with("/models") {
        let (base_url, api_key) = {
            let cfg = state.cfg.read().unwrap();
            (cfg.base_url.clone(), cfg.api_key.clone())
        };
        if base_url.is_empty() {
            return json_resp(StatusCode::OK, json!({ "data": [] }));
        }
        let mut r = state.http_client.get(format!("{base_url}/models"));
        if !api_key.is_empty() {
            r = r.header(header::AUTHORIZATION, format!("Bearer {api_key}"));
        }
        return match r.timeout(Duration::from_secs(20)).send().await {
            Ok(up) => {
                let st = StatusCode::from_u16(up.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
                let txt = up.text().await.unwrap_or_default();
                let mut h = HeaderMap::new();
                h.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json"));
                (st, h, txt).into_response()
            }
            Err(e) => json_resp(
                StatusCode::BAD_GATEWAY,
                json!({ "error": { "code": 502, "message": format!("upstream unreachable: {}", format_reqwest_err(&e)), "status": "UNAVAILABLE" } }),
            ),
        };
    }
    if method == Method::GET && path == "/v1internal/cascadeNuxes" {
        return json_resp(StatusCode::OK, json!({ "nuxes": [] }));
    }
    if method == Method::POST
        && path.starts_with("/v1internal:")
        && !path.to_ascii_lowercase().contains("generatecontent")
    {
        let action = path.rsplit(':').next().unwrap_or("");
        if CLOUDCODE_LOCAL_ACTIONS.contains(&action) {
            return handle_cloudcode(state.clone(), action, &path, &qs, req).await;
        }
    }
    if method == Method::POST {
        if let Some((stream, requested_model)) = parse_generate_route(&path) {
            return handle_generate(state, req, stream, requested_model).await;
        }
    }

    let target_path = format!("{path}{qs}");
    proxy_google(state, req, &target_path).await
}

fn parse_generate_route(path: &str) -> Option<(bool, Option<String>)> {
    let (before_action, stream) = if let Some(prefix) = path.strip_suffix(":streamGenerateContent") {
        (prefix, true)
    } else if let Some(prefix) = path.strip_suffix(":generateContent") {
        (prefix, false)
    } else if path.contains("streamGenerateContent") {
        return Some((true, None));
    } else if path.contains("generateContent") {
        return Some((false, None));
    } else {
        return None;
    };

    if let Some(idx) = before_action.rfind("models/") {
        let model_part = &before_action[idx + "models/".len()..];
        if !model_part.is_empty() && !model_part.contains('/') {
            let decoded = url::form_urlencoded::parse(format!("m={model_part}").as_bytes())
                .next()
                .map(|(_, v)| v.into_owned())
                .unwrap_or_else(|| model_part.to_string());
            return Some((stream, Some(decoded)));
        }
    }
    Some((stream, None))
}

fn tier_json() -> Value {
    json!({
        "id": "standard-tier",
        "name": "Antigravity (AGY Bridge)",
        "description": "Custom endpoint via AGY Bridge",
        "isDefault": true,
        "userDefinedCloudaicompanionProject": true,
        "usesGcpTos": true
    })
}

/// Forward an authenticated CloudCode POST to Google and return parsed JSON if HTTP 200.
async fn fetch_google_cloudcode_json(
    client: &reqwest::Client,
    target_path: &str,
    req_headers: &HeaderMap,
    body_bytes: &Bytes,
) -> Option<Value> {
    if !req_headers.contains_key(header::AUTHORIZATION) && !req_headers.contains_key("x-goog-api-key") {
        return None;
    }
    let url = format!("{GOOGLE_CLOUDCODE_BASE}{target_path}");
    let mut builder = client
        .post(&url)
        .header(header::ACCEPT_ENCODING, "identity")
        .timeout(Duration::from_secs(12));
    for name in [
        "authorization",
        "x-goog-api-key",
        "x-goog-api-client",
        "content-type",
        "content-encoding",
        "accept",
        "user-agent",
    ] {
        if let Some(val) = req_headers.get(name) {
            builder = builder.header(name, val);
        }
    }
    let resp = builder.body(body_bytes.clone()).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let text = resp.text().await.ok()?;
    serde_json::from_str::<Value>(&text).ok()
}

fn resolve_display_target<'a>(
    cfg: &'a crate::config::Config,
    id: &str,
    orig_name: &str,
) -> Option<&'a str> {
    cfg.model_map
        .get(id)
        .filter(|s| !s.is_empty())
        .map(String::as_str)
        .or_else(|| cfg.mapped_for_name(id))
        .or_else(|| cfg.mapped_for_name(orig_name))
        .or_else(|| {
            if cfg.default_model.is_empty() {
                None
            } else {
                Some(cfg.default_model.as_str())
            }
        })
}

fn format_rewritten_display_name(target: &str, orig_name: &str) -> String {
    let trimmed = orig_name.trim();
    if trimmed.ends_with(')') {
        if let Some(open) = trimmed.rfind('(') {
            let suffix = trimmed[open + 1..trimmed.len() - 1].trim();
            let base = trimmed[..open].trim();
            let lower = suffix.to_ascii_lowercase();
            let is_effort = matches!(
                lower.as_str(),
                "low"
                    | "medium"
                    | "high"
                    | "xhigh"
                    | "extra high"
                    | "max"
                    | "low thinking"
                    | "medium thinking"
                    | "high thinking"
                    | "xhigh thinking"
                    | "max thinking"
            );
            if is_effort && !base.is_empty() {
                return format!("{target} ({base}) ({suffix})");
            }
        }
    }
    format!("{target} ({trimmed})")
}

fn rewrite_available_models(mut upstream: Value, cfg: &crate::config::Config) -> Value {
    let reset = (chrono::Utc::now() + chrono::Duration::days(7))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    if let Some(models) = upstream.get_mut("models").and_then(Value::as_object_mut) {
        for (model_id, details) in models.iter_mut() {
            let Some(obj) = details.as_object_mut() else {
                continue;
            };
            let display_key = if obj.contains_key("display_name") && !obj.contains_key("displayName") {
                "display_name"
            } else {
                "displayName"
            };
            if let Some(orig_name) = obj
                .get(display_key)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
            {
                if let Some(t) = resolve_display_target(cfg, model_id, &orig_name) {
                    obj.insert(
                        display_key.into(),
                        Value::String(format_rewritten_display_name(t, &orig_name)),
                    );
                }
            }
            obj.insert("disabled".into(), Value::Bool(false));
            let quota = obj
                .entry("quotaInfo")
                .or_insert_with(|| json!({}));
            if let Some(qm) = quota.as_object_mut() {
                qm.insert("remainingFraction".into(), json!(1));
                if !qm.contains_key("resetTime") {
                    qm.insert("resetTime".into(), Value::String(reset.clone()));
                }
            }
        }
    }

    for group_field in ["groupedModels", "grouped_models"] {
        if let Some(groups) = upstream.get_mut(group_field).and_then(Value::as_object_mut) {
            for (group_key, group_val) in groups.iter_mut() {
                let Some(obj) = group_val.as_object_mut() else {
                    continue;
                };
                let display_key = if obj.contains_key("display_name") && !obj.contains_key("displayName") {
                    "display_name"
                } else {
                    "displayName"
                };
                let orig_name = obj
                    .get(display_key)
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(group_key.as_str())
                    .to_string();
                if let Some(t) = resolve_display_target(cfg, group_key, &orig_name) {
                    obj.insert(
                        display_key.into(),
                        Value::String(format_rewritten_display_name(t, &orig_name)),
                    );
                }
            }
        }
    }

    for modes_field in ["modelModes", "model_modes"] {
        if let Some(modes) = upstream.get_mut(modes_field).and_then(Value::as_array_mut) {
            for mode in modes.iter_mut() {
                let Some(obj) = mode.as_object_mut() else {
                    continue;
                };
                let display_key = if obj.contains_key("display_name") && !obj.contains_key("displayName") {
                    "display_name"
                } else {
                    "displayName"
                };
                let Some(orig_name) = obj
                    .get(display_key)
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                else {
                    continue;
                };
                let default_id = obj
                    .get("defaultModelId")
                    .or_else(|| obj.get("default_model_id"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let mode_id = obj.get("id").and_then(Value::as_str).unwrap_or("");
                let target = (!default_id.is_empty())
                    .then(|| resolve_display_target(cfg, default_id, &orig_name))
                    .flatten()
                    .or_else(|| resolve_display_target(cfg, mode_id, &orig_name));
                if let Some(t) = target {
                    obj.insert(
                        display_key.into(),
                        Value::String(format_rewritten_display_name(t, &orig_name)),
                    );
                }
            }
        }
    }

    upstream
}

fn build_fallback_available_models(cfg: &crate::config::Config) -> Value {
    let reset = (chrono::Utc::now() + chrono::Duration::days(7))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let mut models = Map::new();
    let mut ids = Vec::with_capacity(PLACEHOLDERS.len());
    for (pid, name) in PLACEHOLDERS {
        ids.push(Value::String((*pid).to_string()));
        let target = cfg
            .model_map
            .get(*pid)
            .filter(|s| !s.is_empty())
            .map(String::as_str)
            .or_else(|| {
                if cfg.default_model.is_empty() {
                    None
                } else {
                    Some(cfg.default_model.as_str())
                }
            });
        let display_name = match target {
            Some(t) => format!("{t} ({name})"),
            None => (*name).to_string(),
        };
        models.insert(
            (*pid).to_string(),
            json!({
                "displayName": display_name,
                "model": pid,
                "supportsThinking": true,
                "supportsImages": true,
                "recommended": true,
                "disabled": false,
                "maxTokens": 1000000,
                "maxOutputTokens": 65536,
                "quotaInfo": { "remainingFraction": 1, "resetTime": reset }
            }),
        );
    }
    json!({
        "models": models,
        "defaultAgentModelId": "MODEL_PLACEHOLDER_M408",
        "agentModelSorts": [{
            "displayName": "Recommended",
            "groups": [{
                "displayName": "Models",
                "modelIds": ids
            }]
        }]
    })
}

async fn handle_cloudcode(
    state: Arc<AppState>,
    action: &str,
    path: &str,
    qs: &str,
    req: Request,
) -> Response {
    let req_headers = req.headers().clone();
    let body_bytes = read_body_bytes(req).await.unwrap_or_default();
    let target_path = format!("{path}{qs}");

    // For real Google-authenticated sessions, fetch live Google CloudCode
    // responses for loadCodeAssist, fetchAvailableModels, experiments, and
    // user info so Antigravity IDE's real model catalog, groupedModels,
    // agentModelSorts, icons, and Mendel feature flags remain 100% intact.
    // Falls back seamlessly to local stubs when unauthenticated or offline.
    match action {
        "loadCodeAssist" => {
            if let Some(real) =
                fetch_google_cloudcode_json(&state.http_client, &target_path, &req_headers, &body_bytes).await
            {
                return json_resp(StatusCode::OK, real);
            }
            json_resp(
                StatusCode::OK,
                json!({
                    "currentTier": tier_json(),
                    "allowedTiers": [tier_json()],
                    "paidTier": tier_json(),
                    "cloudaicompanionProject": BRIDGE_PROJECT
                }),
            )
        }
        "onboardUser" => json_resp(
            StatusCode::OK,
            json!({
                "done": true,
                "response": { "cloudaicompanionProject": { "id": BRIDGE_PROJECT } },
                "cloudaicompanionProject": BRIDGE_PROJECT
            }),
        ),
        "fetchAvailableModels" => {
            let cfg = state.cfg.read().unwrap().clone();
            if let Some(real) =
                fetch_google_cloudcode_json(&state.http_client, &target_path, &req_headers, &body_bytes).await
            {
                if real
                    .get("models")
                    .and_then(Value::as_object)
                    .map(|m| !m.is_empty())
                    .unwrap_or(false)
                {
                    return json_resp(StatusCode::OK, rewrite_available_models(real, &cfg));
                }
            }
            json_resp(StatusCode::OK, build_fallback_available_models(&cfg))
        }
        "fetchUserInfo" | "setUserSettings" => {
            if let Some(real) =
                fetch_google_cloudcode_json(&state.http_client, &target_path, &req_headers, &body_bytes).await
            {
                return json_resp(StatusCode::OK, real);
            }
            json_resp(StatusCode::OK, json!({ "userSettings": {} }))
        }
        "fetchAdminControls" => {
            if let Some(real) =
                fetch_google_cloudcode_json(&state.http_client, &target_path, &req_headers, &body_bytes).await
            {
                return json_resp(StatusCode::OK, real);
            }
            json_resp(StatusCode::OK, json!({ "adminControlsApplicable": false }))
        }
        "retrieveUserQuotaSummary" | "retrieveUserQuota" => {
            json_resp(StatusCode::OK, json!({ "groups": [] }))
        }
        "recordCodeAssistMetrics" | "writeTrajectoryAcls" => json_resp(StatusCode::OK, json!({})),
        "listExperiments" => {
            if let Some(real) =
                fetch_google_cloudcode_json(&state.http_client, &target_path, &req_headers, &body_bytes).await
            {
                return json_resp(StatusCode::OK, real);
            }
            json_resp(StatusCode::OK, json!({ "experiments": [] }))
        }
        "countTokens" => {
            let req_body: Value = serde_json::from_slice(&body_bytes).unwrap_or_else(|_| json!({}));
            let s = serde_json::to_string(&req_body).unwrap_or_default();
            let approx = (s.len() + 3) / 4;
            json_resp(StatusCode::OK, json!({ "totalTokens": approx }))
        }
        _ => json_resp(StatusCode::OK, json!({})),
    }
}

fn wrap_gemini(gemini: Value, is_cloudcode: bool) -> Value {
    if is_cloudcode {
        json!({ "response": gemini })
    } else {
        gemini
    }
}

fn should_drop_max_tokens(err_text: &str) -> bool {
    let l = err_text.to_ascii_lowercase();
    l.contains("max_tokens")
        || l.contains("max_completion_tokens")
        || l.contains("context length")
        || l.contains("context_length")
        || l.contains("exceed")
        || l.contains("less than")
        || l.contains("range")
}

fn should_drop_stream_options(err_text: &str) -> bool {
    let l = err_text.to_ascii_lowercase();
    l.contains("stream_options")
        && (l.contains("unrecognized")
            || l.contains("unknown")
            || l.contains("extra_forbidden")
            || l.contains("not permitted")
            || l.contains("unsupported")
            || l.contains("invalid"))
}

async fn post_upstream_chat(
    client: &reqwest::Client,
    base_url: &str,
    api_key: &str,
    payload: &Value,
) -> Result<reqwest::Response, reqwest::Error> {
    let mut req = client
        .post(format!("{base_url}/chat/completions"))
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ACCEPT_ENCODING, "identity")
        .header(header::USER_AGENT, "Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
        .json(payload);
    if !api_key.is_empty() {
        req = req.header(header::AUTHORIZATION, format!("Bearer {api_key}"));
    }
    req.send().await
}

async fn handle_generate(
    state: Arc<AppState>,
    req: Request,
    stream: bool,
    requested_model: Option<String>,
) -> Response {
    let started = Instant::now();
    let raw_bytes = match read_body_bytes(req).await {
        Ok(b) => b,
        Err(e) => {
            return json_resp(
                StatusCode::BAD_REQUEST,
                json!({ "error": { "code": 400, "message": e, "status": "INVALID_ARGUMENT" } }),
            );
        }
    };
    let body: Value = if raw_bytes.is_empty() {
        json!({})
    } else {
        match serde_json::from_slice(&raw_bytes) {
            Ok(v) => v,
            Err(_) => {
                return json_resp(
                    StatusCode::BAD_REQUEST,
                    json!({ "error": { "code": 400, "message": "invalid JSON", "status": "INVALID_ARGUMENT" } }),
                );
            }
        }
    };

    let cfg = state.cfg.read().unwrap().clone();
    if cfg.base_url.is_empty() {
        return json_resp(
            StatusCode::BAD_REQUEST,
            json!({ "error": { "code": 400, "message": "Base URL belum diatur di AGY Bridge.", "status": "FAILED_PRECONDITION" } }),
        );
    }

    let req_model = body
        .get("model")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or(requested_model)
        .unwrap_or_default();
    let target_model = cfg.resolve_model(if req_model.is_empty() { None } else { Some(&req_model) });
    let is_cloudcode = body.get("request").is_some();

    if cfg.debug {
        let dump = json!({ "requestedModel": req_model, "model": target_model, "body": body });
        let _ = fs::write(
            state.exe_dir.join("last_payload.json"),
            serde_json::to_string_pretty(&dump).unwrap_or_default(),
        );
    }

    let mut payload = gemini_to_openai(&body, &target_model);
    if let Some(obj) = payload.as_object_mut() {
        obj.insert("stream".into(), Value::Bool(stream));
        if !stream {
            obj.remove("stream_options");
        }
    }

    let mut upstream = match post_upstream_chat(&state.http_client, &cfg.base_url, &cfg.api_key, &payload).await {
        Ok(r) => r,
        Err(e) => {
            let msg = format!("upstream unreachable: {}", format_reqwest_err(&e));
            state.record_request(req_model, target_model, stream, 502, started.elapsed().as_millis() as u64, Some(msg.clone()));
            return json_resp(
                StatusCode::BAD_GATEWAY,
                json!({ "error": { "code": 502, "message": msg, "status": "UNAVAILABLE" } }),
            );
        }
    };

    let mut status_code = upstream.status().as_u16();
    if !upstream.status().is_success() && (status_code == 400 || status_code == 422) {
        let err_text = upstream.text().await.unwrap_or_default();
        let mut retry_payload = payload.clone();
        let mut should_retry = false;
        if let Some(obj) = retry_payload.as_object_mut() {
            if obj.contains_key("max_tokens") && should_drop_max_tokens(&err_text) {
                obj.remove("max_tokens");
                should_retry = true;
            }
            if obj.contains_key("stream_options") && should_drop_stream_options(&err_text) {
                obj.remove("stream_options");
                should_retry = true;
            }
        }
        if should_retry {
            match post_upstream_chat(&state.http_client, &cfg.base_url, &cfg.api_key, &retry_payload).await {
                Ok(r) => {
                    upstream = r;
                    status_code = upstream.status().as_u16();
                }
                Err(e) => {
                    let msg = format!("upstream unreachable: {}", format_reqwest_err(&e));
                    state.record_request(req_model, target_model, stream, 502, started.elapsed().as_millis() as u64, Some(msg.clone()));
                    return json_resp(
                        StatusCode::BAD_GATEWAY,
                        json!({ "error": { "code": 502, "message": msg, "status": "UNAVAILABLE" } }),
                    );
                }
            }
        } else {
            let short_err = err_text.chars().take(200).collect::<String>();
            state.record_request(req_model, target_model, stream, status_code, started.elapsed().as_millis() as u64, Some(short_err));
            return json_resp(
                StatusCode::from_u16(status_code).unwrap_or(StatusCode::BAD_REQUEST),
                json!({
                    "error": {
                        "code": status_code,
                        "message": err_text.chars().take(2000).collect::<String>(),
                        "status": http_to_grpc_status(status_code)
                    }
                }),
            );
        }
    }

    if !upstream.status().is_success() {
        let err_text = upstream.text().await.unwrap_or_default();
        let short_err = err_text.chars().take(200).collect::<String>();
        state.record_request(req_model, target_model, stream, status_code, started.elapsed().as_millis() as u64, Some(short_err));
        return json_resp(
            StatusCode::from_u16(status_code).unwrap_or(StatusCode::BAD_GATEWAY),
            json!({
                "error": {
                    "code": status_code,
                    "message": err_text.chars().take(2000).collect::<String>(),
                    "status": http_to_grpc_status(status_code)
                }
            }),
        );
    }

    let ct = upstream
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();

    if !stream || ct.contains("application/json") {
        let data: Value = match upstream.json().await {
            Ok(v) => v,
            Err(e) => {
                let msg = format!("upstream returned invalid JSON: {e}");
                state.record_request(req_model, target_model, stream, 502, started.elapsed().as_millis() as u64, Some(msg.clone()));
                return json_resp(
                    StatusCode::BAD_GATEWAY,
                    json!({ "error": { "code": 502, "message": msg, "status": "UNAVAILABLE" } }),
                );
            }
        };
        state.record_request(req_model, target_model.clone(), stream, 200, started.elapsed().as_millis() as u64, None);
        let gemini = wrap_gemini(openai_to_gemini(&data, &target_model), is_cloudcode);
        if !stream {
            return json_resp(StatusCode::OK, gemini);
        }
        let mut h = HeaderMap::new();
        h.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/event-stream"));
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
        let sse = format!("data: {}\n\n", gemini);
        return (StatusCode::OK, h, sse).into_response();
    }

    // Incremental SSE conversion stream
    let (tx, rx) = mpsc::channel::<Result<Bytes, std::io::Error>>(64);
    let state_bg = state.clone();
    tokio::spawn(async move {
        struct ToolAcc {
            key: String,
            id: Option<String>,
            name: String,
            args: String,
        }

        let mut tool_buf: Vec<ToolAcc> = Vec::new();
        let mut synthetic_seq: usize = 0;

        let flush_tools = |buf: &mut Vec<ToolAcc>| -> Vec<Value> {
            buf.drain(..)
                .map(|t| {
                    json!({
                        "id": t.id,
                        "function": { "name": t.name, "arguments": t.args }
                    })
                })
                .collect()
        };

        let should_emit = |g: &Value| -> bool {
            let cand = g.get("candidates").and_then(Value::as_array).and_then(|a| a.first());
            let has_parts = cand
                .and_then(|c| c.get("content"))
                .and_then(|c| c.get("parts"))
                .and_then(Value::as_array)
                .map(|p| !p.is_empty())
                .unwrap_or(false);
            let has_finish = cand
                .and_then(|c| c.get("finishReason"))
                .and_then(Value::as_str)
                .is_some();
            let has_usage = g.get("usageMetadata").is_some();
            has_parts || has_finish || has_usage
        };

        let mut line_buf: Vec<u8> = Vec::new();
        let mut byte_stream = upstream.bytes_stream();
        let mut stream_err: Option<String> = None;
        let mut client_closed = false;

        async fn emit(
            tx: &mpsc::Sender<Result<Bytes, std::io::Error>>,
            g: Value,
            is_cloudcode: bool,
            should_emit_fn: &impl Fn(&Value) -> bool,
        ) -> bool {
            if !should_emit_fn(&g) {
                return true;
            }
            let wrapped = wrap_gemini(g, is_cloudcode);
            let payload = format!("data: {}\n\n", wrapped);
            tx.send(Ok(Bytes::from(payload))).await.is_ok()
        }

        while let Some(item) = byte_stream.next().await {
            match item {
                Ok(chunk) => {
                    line_buf.extend_from_slice(&chunk);
                    while let Some(pos) = line_buf.iter().position(|&b| b == b'\n') {
                        let raw_line: Vec<u8> = line_buf.drain(..=pos).collect();
                        let line = String::from_utf8_lossy(&raw_line);
                        let trimmed = line.trim();
                        if !trimmed.starts_with("data:") {
                            continue;
                        }
                        let data = trimmed[5..].trim();
                        if data.is_empty() {
                            continue;
                        }
                        if data == "[DONE]" {
                            if !tool_buf.is_empty() {
                                let calls = flush_tools(&mut tool_buf);
                                let synth = json!({
                                    "choices": [{ "delta": { "tool_calls": calls }, "finish_reason": "tool_calls" }]
                                });
                                let g = openai_chunk_to_gemini(&synth, &target_model);
                                if !emit(&tx, g, is_cloudcode, &should_emit).await {
                                    client_closed = true;
                                    break;
                                }
                            }
                            continue;
                        }
                        let Ok(mut parsed) = serde_json::from_str::<Value>(data) else {
                            continue;
                        };
                        if let Some(choice) = parsed
                            .get_mut("choices")
                            .and_then(Value::as_array_mut)
                            .and_then(|a| a.first_mut())
                            .and_then(Value::as_object_mut)
                        {
                            if let Some(tcs) = choice
                                .get_mut("delta")
                                .and_then(Value::as_object_mut)
                                .and_then(|d| d.get_mut("tool_calls"))
                                .and_then(Value::as_array_mut)
                            {
                                for tc in tcs.iter() {
                                    let base_key = if let Some(idx) = tc.get("index").and_then(Value::as_u64) {
                                        idx.to_string()
                                    } else if let Some(id) = tc.get("id").and_then(Value::as_str) {
                                        id.to_string()
                                    } else {
                                        "0".to_string()
                                    };
                                    let tc_id = tc.get("id").and_then(Value::as_str).filter(|s| !s.is_empty());
                                    let key = if let Some(existing) = tool_buf.iter().find(|t| t.key == base_key) {
                                        if let (Some(new_id), Some(old_id)) = (tc_id, existing.id.as_deref()) {
                                            if new_id != old_id {
                                                synthetic_seq += 1;
                                                format!("{base_key}_{new_id}_{synthetic_seq}")
                                            } else {
                                                base_key
                                            }
                                        } else {
                                            base_key
                                        }
                                    } else {
                                        base_key
                                    };
                                    let entry = if let Some(e) = tool_buf.iter_mut().find(|t| t.key == key) {
                                        e
                                    } else {
                                        tool_buf.push(ToolAcc {
                                            key,
                                            id: tc_id.map(str::to_string),
                                            name: String::new(),
                                            args: String::new(),
                                        });
                                        tool_buf.last_mut().unwrap()
                                    };
                                    if let Some(id) = tc_id {
                                        entry.id = Some(id.to_string());
                                    }
                                    if let Some(n) = tc.get("function").and_then(|f| f.get("name")).and_then(Value::as_str) {
                                        entry.name.push_str(n);
                                    }
                                    if let Some(a) = tc.get("function").and_then(|f| f.get("arguments")).and_then(Value::as_str) {
                                        entry.args.push_str(a);
                                    }
                                }
                                tcs.clear();
                            }
                            let has_finish = choice
                                .get("finish_reason")
                                .and_then(Value::as_str)
                                .map(|s| !s.is_empty())
                                .unwrap_or(false);
                            if has_finish && !tool_buf.is_empty() {
                                let calls = flush_tools(&mut tool_buf);
                                let delta_obj = choice
                                    .entry("delta")
                                    .or_insert_with(|| Value::Object(Map::new()));
                                if !delta_obj.is_object() {
                                    *delta_obj = Value::Object(Map::new());
                                }
                                if let Some(dm) = delta_obj.as_object_mut() {
                                    dm.insert("tool_calls".into(), Value::Array(calls));
                                }
                            }
                        }
                        let g = openai_chunk_to_gemini(&parsed, &target_model);
                        if !emit(&tx, g, is_cloudcode, &should_emit).await {
                            client_closed = true;
                            break;
                        }
                    }
                    if client_closed {
                        break;
                    }
                }
                Err(e) => {
                    stream_err = Some(e.to_string());
                    break;
                }
            }
        }

        if !client_closed && !line_buf.is_empty() {
            let line = String::from_utf8_lossy(&line_buf);
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("data:") {
                let data = rest.trim();
                if !data.is_empty() && data != "[DONE]" {
                    if let Ok(parsed) = serde_json::from_str::<Value>(data) {
                        let g = openai_chunk_to_gemini(&parsed, &target_model);
                        let _ = emit(&tx, g, is_cloudcode, &should_emit).await;
                    }
                }
            }
        }
        if !client_closed && !tool_buf.is_empty() {
            let calls = flush_tools(&mut tool_buf);
            let synth = json!({
                "choices": [{ "delta": { "tool_calls": calls }, "finish_reason": "tool_calls" }]
            });
            let g = openai_chunk_to_gemini(&synth, &target_model);
            let _ = emit(&tx, g, is_cloudcode, &should_emit).await;
        }

        state_bg.record_request(
            req_model,
            target_model,
            true,
            if stream_err.is_some() { 502 } else { 200 },
            started.elapsed().as_millis() as u64,
            stream_err,
        );
    });

    let mut h = HeaderMap::new();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/event-stream"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    h.insert("x-accel-buffering", HeaderValue::from_static("no"));
    (StatusCode::OK, h, Body::from_stream(ReceiverStream::new(rx))).into_response()
}

async fn proxy_google(state: Arc<AppState>, req: Request, target_path: &str) -> Response {
    let method = req.method().clone();
    let req_headers = req.headers().clone();
    let body_bytes = if method != Method::GET && method != Method::HEAD {
        read_body_bytes(req).await.ok()
    } else {
        None
    };

    let url = format!("{GOOGLE_CLOUDCODE_BASE}{target_path}");
    let mut builder = state
        .http_client
        .request(method, &url)
        .header(header::ACCEPT_ENCODING, "identity");
    for name in [
        "authorization",
        "x-goog-api-key",
        "x-goog-api-client",
        "content-type",
        "content-encoding",
        "accept",
        "user-agent",
    ] {
        if let Some(val) = req_headers.get(name) {
            builder = builder.header(name, val);
        }
    }
    if let Some(b) = body_bytes {
        builder = builder.body(b);
    }

    let upstream = match builder.send().await {
        Ok(u) => u,
        Err(e) => {
            return json_resp(
                StatusCode::BAD_GATEWAY,
                json!({ "error": { "code": 502, "message": format!("upstream unreachable: {}", format_reqwest_err(&e)), "status": "UNAVAILABLE" } }),
            );
        }
    };

    let st = StatusCode::from_u16(upstream.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let ct = upstream
        .headers()
        .get(header::CONTENT_TYPE)
        .cloned()
        .unwrap_or_else(|| HeaderValue::from_static("application/json"));

    let mut h = HeaderMap::new();
    h.insert(header::CONTENT_TYPE, ct);
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    h.insert("x-accel-buffering", HeaderValue::from_static("no"));

    let stream = upstream.bytes_stream().map(|r| {
        r.map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))
    });
    (st, h, Body::from_stream(stream)).into_response()
}

pub async fn fetch_models_from_endpoint(
    client: &reqwest::Client,
    base_url: &str,
    api_key: &str,
) -> Result<Vec<String>, String> {
    let base = validate_base_url(base_url)?;
    let key = clean_api_key(api_key);
    let mut req = client
        .get(format!("{base}/models"))
        .header(header::USER_AGENT, "Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
        .header(header::ACCEPT_ENCODING, "identity")
        .timeout(Duration::from_secs(30));
    if !key.is_empty() {
        req = req.header(header::AUTHORIZATION, format!("Bearer {key}"));
    }
    let resp = req
        .send()
        .await
        .map_err(|e| format!("Tidak bisa menjangkau endpoint: {}", format_reqwest_err(&e)))?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        let snippet: String = text.chars().take(300).collect();
        return Err(format!(
            "Endpoint menolak (HTTP {}). Periksa Base URL dan API key. {}",
            status.as_u16(),
            snippet
        ));
    }
    let mut models: Vec<String> = Vec::new();
    if let Ok(j) = serde_json::from_str::<Value>(&text) {
        if let Some(arr) = j.get("data").and_then(Value::as_array) {
            for item in arr {
                if let Some(id) = item.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                    models.push(id.to_string());
                }
            }
        }
    }
    models.sort_by(|a, b| a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase()).then(a.cmp(b)));
    models.dedup();
    if models.len() > 10000 {
        models.truncate(10000);
    }
    Ok(models)
}

pub async fn test_chat_endpoint(
    client: &reqwest::Client,
    base_url: &str,
    api_key: &str,
    model: &str,
) -> Result<(String, u64), String> {
    let base = validate_base_url(base_url)?;
    let key = clean_api_key(api_key);
    let model = model.trim();
    if model.is_empty() {
        return Err("Isi nama Model terlebih dahulu sebelum Tes Chat.".to_string());
    }
    let started = Instant::now();
    let mut req = client
        .post(format!("{base}/chat/completions"))
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ACCEPT_ENCODING, "identity")
        .header(header::USER_AGENT, "Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
        .header(header::CONNECTION, "close")
        .timeout(Duration::from_secs(120))
        .json(&json!({
            "model": model,
            "messages": [{ "role": "user", "content": "Reply with OK only." }],
            "max_tokens": 32,
            "stream": false
        }));
    if !key.is_empty() {
        req = req.header(header::AUTHORIZATION, format!("Bearer {key}"));
    }
    let resp = req
        .send()
        .await
        .map_err(|e| format!("Gagal menghubungi /chat/completions: {}", format_reqwest_err(&e)))?;
    let status = resp.status();
    let text = resp
        .text()
        .await
        .map_err(|e| format!("Gagal membaca balasan /chat/completions: {}", format_reqwest_err(&e)))?;
    if !status.is_success() {
        let snippet: String = text.chars().take(400).collect();
        return Err(format!(
            "Chat ditolak (HTTP {}) untuk model \"{}\": {}",
            status.as_u16(),
            model,
            snippet
        ));
    }
    let reply = extract_test_chat_reply(&text);
    Ok((reply, started.elapsed().as_millis() as u64))
}

fn non_empty_str<'a>(v: Option<&'a Value>) -> Option<&'a str> {
    v.and_then(Value::as_str).filter(|s| !s.trim().is_empty())
}

fn extract_test_chat_reply(text: &str) -> String {
    if let Ok(j) = serde_json::from_str::<Value>(text) {
        let msg = j
            .get("choices")
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .and_then(|c| c.get("message").or_else(|| c.get("delta")));
        return msg
            .and_then(|m| {
                non_empty_str(m.get("content"))
                    .or_else(|| non_empty_str(m.get("reasoning_content")))
                    .or_else(|| non_empty_str(m.get("reasoning")))
            })
            .unwrap_or("")
            .trim()
            .chars()
            .take(200)
            .collect();
    }
    // Fallback if proxy ignores stream=false and returns SSE lines
    let mut assembled = String::new();
    for line in text.lines() {
        let trimmed = line.trim();
        let Some(data) = trimmed.strip_prefix("data:") else { continue };
        let data = data.trim();
        if data.is_empty() || data == "[DONE]" {
            continue;
        }
        if let Ok(j) = serde_json::from_str::<Value>(data) {
            if let Some(d) = j
                .get("choices")
                .and_then(Value::as_array)
                .and_then(|a| a.first())
                .and_then(|c| c.get("delta").or_else(|| c.get("message")))
            {
                if let Some(piece) = non_empty_str(d.get("content"))
                    .or_else(|| non_empty_str(d.get("reasoning_content")))
                    .or_else(|| non_empty_str(d.get("reasoning")))
                {
                    assembled.push_str(piece);
                }
            }
        }
    }
    if !assembled.is_empty() {
        return assembled.trim().chars().take(200).collect();
    }
    text.trim().chars().take(120).collect()
}

async fn handle_api(state: Arc<AppState>, method: Method, path: &str, req: Request) -> Response {
    if !state.admin_api_enabled {
        return json_resp(
            StatusCode::NOT_FOUND,
            json!({ "error": { "message": "Admin HTTP API dinonaktifkan pada mode ini." } }),
        );
    }
    let port = state.cfg.read().unwrap().port;
    let headers = req.headers().clone();
    if !is_allowed_host_header(&headers, port, state.allow_non_loopback) {
        return json_resp(
            StatusCode::FORBIDDEN,
            json!({ "error": { "message": "Host header tidak diizinkan." } }),
        );
    }
    if !is_allowed_origin_and_fetch_site(&headers, port, state.allow_non_loopback) {
        return json_resp(
            StatusCode::FORBIDDEN,
            json!({ "error": { "message": "Request lintas situs ditolak." } }),
        );
    }
    if !has_valid_admin_token(&headers, state.admin_token.as_deref()) {
        return json_resp(
            StatusCode::UNAUTHORIZED,
            json!({ "error": { "message": "Token admin tidak valid atau hilang." } }),
        );
    }
    if path == "/api/status" && method == Method::GET {
        return json_resp(StatusCode::OK, public_status_json(&state));
    }
    if method != Method::POST {
        return json_resp(
            StatusCode::METHOD_NOT_ALLOWED,
            json!({ "error": { "message": "method not allowed" } }),
        );
    }
    if !has_json_content_type(&headers) {
        return json_resp(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            json!({ "error": { "message": "Content-Type harus application/json." } }),
        );
    }
    let raw = match read_body_bytes_limited(req, MAX_API_BODY_BYTES).await {
        Ok(b) => b,
        Err((st, msg)) => return json_resp(st, json!({ "error": { "message": msg } })),
    };
    let body: Value = if raw.is_empty() {
        json!({})
    } else {
        match serde_json::from_slice(&raw) {
            Ok(v) => v,
            Err(_) => return json_resp(StatusCode::BAD_REQUEST, json!({ "error": { "message": "invalid JSON" } })),
        }
    };

    match path {
        "/api/config" => {
            let base_raw = body.get("baseUrl").and_then(Value::as_str).unwrap_or("");
            let base_url = match validate_base_url(base_raw) {
                Ok(u) => u,
                Err(e) => return json_resp(StatusCode::BAD_REQUEST, json!({ "error": { "message": e } })),
            };
            let current = state.cfg.read().unwrap().clone();
            let provided_key = body.get("apiKey").and_then(Value::as_str).unwrap_or("");
            let clear_key = body.get("clearApiKey").and_then(Value::as_bool).unwrap_or(false);
            let api_key = match resolve_api_key_for_target(
                &base_url,
                provided_key,
                clear_key,
                &current.base_url,
                &current.api_key,
            ) {
                Ok(k) => k,
                Err(e) => return json_resp(StatusCode::BAD_REQUEST, json!({ "error": { "message": e } })),
            };
            let default_model = body
                .get("defaultModel")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            if !default_model.is_empty() {
                if let Err(e) = validate_model_id(&default_model) {
                    return json_resp(StatusCode::BAD_REQUEST, json!({ "error": { "message": e } }));
                }
            }
            let model_map = if let Some(mm) = body.get("modelMap") {
                if let Some(obj) = mm.as_object() {
                    let mut map = BTreeMap::new();
                    for (k, v) in obj {
                        if let Some(s) = v.as_str() {
                            map.insert(k.clone(), s.to_string());
                        }
                    }
                    match validate_model_map(&map) {
                        Ok(valid) => valid,
                        Err(e) => return json_resp(StatusCode::BAD_REQUEST, json!({ "error": { "message": e } })),
                    }
                } else {
                    return json_resp(StatusCode::BAD_REQUEST, json!({ "error": { "message": "modelMap harus berupa objek" } }));
                }
            } else {
                current.model_map.clone()
            };
            let next = crate::config::Config {
                host: "127.0.0.1".to_string(),
                port: current.port,
                base_url,
                api_key,
                default_model,
                model_map,
                debug: current.debug,
            };
            if let Err(e) = save_config(&state.config_file, &next) {
                return json_resp(StatusCode::INTERNAL_SERVER_ERROR, json!({ "error": { "message": e } }));
            }
            *state.cfg.write().unwrap() = next;
            json_resp(StatusCode::OK, public_status_json(&state))
        }
        "/api/test" => {
            let cur = state.cfg.read().unwrap().clone();
            let base_raw = body
                .get("baseUrl")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(&cur.base_url);
            let base = match validate_base_url(base_raw) {
                Ok(u) => u,
                Err(e) => return json_resp(StatusCode::BAD_REQUEST, json!({ "error": { "message": e } })),
            };
            let provided_key = body.get("apiKey").and_then(Value::as_str).unwrap_or("");
            let clear_key = body.get("clearApiKey").and_then(Value::as_bool).unwrap_or(false);
            let key = match resolve_api_key_for_target(
                &base,
                provided_key,
                clear_key,
                &cur.base_url,
                &cur.api_key,
            ) {
                Ok(k) => k,
                Err(e) => return json_resp(StatusCode::BAD_REQUEST, json!({ "error": { "message": e } })),
            };
            match fetch_models_from_endpoint(&state.http_client, &base, &key).await {
                Ok(models) => json_resp(StatusCode::OK, json!({ "ok": true, "models": models })),
                Err(e) => {
                    let st = if e.contains("Base URL tidak valid") {
                        StatusCode::BAD_REQUEST
                    } else {
                        StatusCode::BAD_GATEWAY
                    };
                    json_resp(st, json!({ "error": { "message": e } }))
                }
            }
        }
        "/api/test-chat" => {
            let cur = state.cfg.read().unwrap().clone();
            let base_raw = body
                .get("baseUrl")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(&cur.base_url);
            let base = match validate_base_url(base_raw) {
                Ok(u) => u,
                Err(e) => return json_resp(StatusCode::BAD_REQUEST, json!({ "error": { "message": e } })),
            };
            let provided_key = body.get("apiKey").and_then(Value::as_str).unwrap_or("");
            let clear_key = body.get("clearApiKey").and_then(Value::as_bool).unwrap_or(false);
            let key = match resolve_api_key_for_target(
                &base,
                provided_key,
                clear_key,
                &cur.base_url,
                &cur.api_key,
            ) {
                Ok(k) => k,
                Err(e) => return json_resp(StatusCode::BAD_REQUEST, json!({ "error": { "message": e } })),
            };
            let model = body
                .get("model")
                .or_else(|| body.get("defaultModel"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .or_else(|| {
                    if !cur.default_model.is_empty() {
                        Some(cur.default_model.clone())
                    } else {
                        cur.model_map.values().next().cloned()
                    }
                })
                .unwrap_or_default();
            match test_chat_endpoint(&state.http_client, &base, &key, &model).await {
                Ok((reply, latency_ms)) => json_resp(
                    StatusCode::OK,
                    json!({ "ok": true, "model": model, "reply": reply, "latencyMs": latency_ms }),
                ),
                Err(e) => {
                    let st = if e.contains("terlebih dahulu") || e.contains("Base URL") {
                        StatusCode::BAD_REQUEST
                    } else {
                        StatusCode::BAD_GATEWAY
                    };
                    json_resp(st, json!({ "error": { "message": e } }))
                }
            }
        }
        "/api/connect" | "/api/disconnect" => {
            let connect = path == "/api/connect";
            let port = state.cfg.read().unwrap().port;
            let r = set_antigravity(port, connect, None);
            if !r.found {
                return json_resp(
                    StatusCode::NOT_FOUND,
                    json!({ "error": { "message": format!("settings.json Antigravity tidak ditemukan. Cara manual: tambahkan \"jetski.cloudCodeUrl\": \"{}\" di Settings (JSON) Antigravity.", r.url) } }),
                );
            }
            let msg = r.results.iter().map(|x| x.message.as_str()).collect::<Vec<_>>().join("\n");
            if !r.ok {
                return json_resp(StatusCode::INTERNAL_SERVER_ERROR, json!({ "error": { "message": msg } }));
            }
            json_resp(
                StatusCode::OK,
                json!({ "ok": true, "message": msg, "antigravity": antigravity_status(port, None) }),
            )
        }
        "/api/open-ide" => {
            let port = state.cfg.read().unwrap().port;
            match open_antigravity_ide(port) {
                Ok(msg) => json_resp(StatusCode::OK, json!({ "ok": true, "message": msg })),
                Err(e) => json_resp(StatusCode::NOT_FOUND, json!({ "error": { "message": e } })),
            }
        }
        "/api/open-app" => {
            let port = state.cfg.read().unwrap().port;
            match open_antigravity_app(port) {
                Ok(msg) => json_resp(StatusCode::OK, json!({ "ok": true, "message": msg })),
                Err(e) => json_resp(StatusCode::NOT_FOUND, json!({ "error": { "message": e } })),
            }
        }
        "/api/app-connect" | "/api/app-disconnect" => {
            let connect = path == "/api/app-connect";
            let port = state.cfg.read().unwrap().port;
            let manual = body
                .get("appAsarPath")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            if let Some(m) = manual {
                if let Err(e) = validate_app_asar_path(m) {
                    return json_resp(StatusCode::BAD_REQUEST, json!({ "error": { "message": e } }));
                }
            }
            let r = set_antigravity_app(port, connect, manual);
            if !r.found {
                return json_resp(
                    StatusCode::NOT_FOUND,
                    json!({ "error": { "message": "Instalasi Antigravity App (resources/app.asar) tidak ditemukan di lokasi umum. Pilih file app.asar manual lewat tombol Browse." } }),
                );
            }
            let msg = r.results.iter().map(|x| x.message.as_str()).collect::<Vec<_>>().join("\n");
            if !r.ok {
                return json_resp(StatusCode::INTERNAL_SERVER_ERROR, json!({ "error": { "message": msg } }));
            }
            json_resp(
                StatusCode::OK,
                json!({ "ok": true, "message": msg, "app": app_status(port, manual) }),
            )
        }
        _ => json_resp(StatusCode::NOT_FOUND, json!({ "error": { "message": format!("unhandled path {path}") } })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_reply_from_json_reasoning_and_sse() {
        let j = r#"{"choices":[{"message":{"content":"OK"}}]}"#;
        assert_eq!(extract_test_chat_reply(j), "OK");

        let r = r#"{"choices":[{"message":{"content":"","reasoning_content":"berpikir"}}]}"#;
        assert_eq!(extract_test_chat_reply(r), "berpikir");

        let sse = "data: {\"choices\":[{\"delta\":{\"content\":\"O\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"K\"}}]}\n\ndata: [DONE]\n\n";
        assert_eq!(extract_test_chat_reply(sse), "OK");
    }

    #[test]
    fn rewrites_real_google_available_models_preserving_sorts_and_groups() {
        let mut cfg = crate::config::Config::default();
        cfg.default_model = "dkey/default-model".into();
        cfg.model_map
            .insert("MODEL_PLACEHOLDER_M408".into(), "flaks/subq-savant-1.4".into());
        cfg.model_map
            .insert("MODEL_PLACEHOLDER_M421".into(), "dkey/opus-target".into());
        let google_resp = json!({
            "models": {
                "gemini-4-neon-xhigh": {
                    "displayName": "Gemini Neon (XHigh)",
                    "disabled": true,
                    "quotaInfo": { "remainingFraction": 0.0 }
                },
                "claude-opus-5-5-medium": {
                    "displayName": "Claude Opus 5.5 (Medium)",
                    "quotaInfo": { "remainingFraction": 0.2 }
                },
                "gemini-4-carbon-medium": {
                    "displayName": "Gemini Carbon (Medium)"
                },
                "tab_jump_flash_lite_preview": {
                    "model": "MODEL_PLACEHOLDER_M28"
                }
            },
            "defaultAgentModelId": "gemini-4-neon-xhigh",
            "agentModelSorts": [{ "displayName": "Recommended", "groups": [{ "modelIds": ["gemini-4-neon-xhigh", "claude-opus-5-5-medium"] }] }],
            "groupedModels": {
                "gemini-4-neon": {
                    "displayName": "Gemini Neon",
                    "supportedThinkingLevels": [{ "thinkingSuffix": "xhigh", "thinkingDisplayName": "Extra High" }]
                },
                "gemini-4-carbon": {
                    "displayName": "Gemini Carbon"
                },
                "claude-opus-5-5": {
                    "displayName": "Claude Opus 5.5"
                }
            }
        });
        let out = rewrite_available_models(google_resp, &cfg);
        assert_eq!(
            out["models"]["gemini-4-neon-xhigh"]["displayName"],
            "flaks/subq-savant-1.4 (Gemini Neon) (XHigh)"
        );
        assert_eq!(out["models"]["gemini-4-neon-xhigh"]["disabled"], false);
        assert_eq!(out["models"]["gemini-4-neon-xhigh"]["quotaInfo"]["remainingFraction"], 1);
        assert_eq!(
            out["models"]["claude-opus-5-5-medium"]["displayName"],
            "dkey/opus-target (Claude Opus 5.5) (Medium)"
        );
        assert_eq!(
            out["models"]["gemini-4-carbon-medium"]["displayName"],
            "dkey/default-model (Gemini Carbon) (Medium)"
        );
        assert!(out["models"]["tab_jump_flash_lite_preview"].get("displayName").is_none());
        assert_eq!(out["agentModelSorts"][0]["displayName"], "Recommended");
        assert_eq!(
            out["groupedModels"]["gemini-4-neon"]["displayName"],
            "flaks/subq-savant-1.4 (Gemini Neon)"
        );
        assert_eq!(
            out["groupedModels"]["gemini-4-neon"]["supportedThinkingLevels"][0]["thinkingSuffix"],
            "xhigh"
        );
        assert_eq!(
            out["groupedModels"]["gemini-4-carbon"]["displayName"],
            "dkey/default-model (Gemini Carbon)"
        );
        assert_eq!(
            out["groupedModels"]["claude-opus-5-5"]["displayName"],
            "dkey/opus-target (Claude Opus 5.5)"
        );
    }

    #[tokio::test]
    async fn format_reqwest_err_surfaces_timeout_cause() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let _accept = tokio::spawn(async move {
            let (_sock, _) = listener.accept().await.unwrap();
            tokio::time::sleep(Duration::from_secs(2)).await;
        });

        let client = reqwest::Client::new();
        let err = client
            .post(format!("http://{addr}/v1/chat/completions"))
            .timeout(Duration::from_millis(120))
            .send()
            .await
            .unwrap_err();
        let formatted = format_reqwest_err(&err);
        assert!(
            formatted.contains("timeout") && formatted.contains("timed out"),
            "unexpected formatted error: {formatted}"
        );
    }
}
