use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::RwLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use url::Url;

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

pub const PLACEHOLDERS: &[(&str, &str)] = &[
    ("MODEL_PLACEHOLDER_M408", "Gemini Neon Extra High"),
    ("MODEL_PLACEHOLDER_M409", "Gemini Carbon Medium"),
    ("MODEL_PLACEHOLDER_M410", "Gemini Helium Medium"),
    ("MODEL_PLACEHOLDER_M411", "Gemini Hydrogen Medium"),
    ("MODEL_PLACEHOLDER_M420", "Orchestrator Gemini Neon Extra High"),
    ("MODEL_PLACEHOLDER_M421", "Claude Opus 5.5 Medium"),
    ("MODEL_PLACEHOLDER_M429", "Claude Sonnet 5.5 Medium"),
];

pub const MODEL_ALIASES: &[(&str, &str)] = &[
    ("gemini-4-neon-xhigh", "MODEL_PLACEHOLDER_M408"),
    ("gemini-4-neon-high", "MODEL_PLACEHOLDER_M408"),
    ("gemini-4-neon-medium", "MODEL_PLACEHOLDER_M408"),
    ("gemini-4-neon-low", "MODEL_PLACEHOLDER_M408"),
    ("gemini-4-carbon-medium", "MODEL_PLACEHOLDER_M409"),
    ("gemini-4-carbon-high", "MODEL_PLACEHOLDER_M409"),
    ("gemini-4-carbon-low", "MODEL_PLACEHOLDER_M409"),
    ("gemini-helium-medium", "MODEL_PLACEHOLDER_M410"),
    ("gemini-helium-high", "MODEL_PLACEHOLDER_M410"),
    ("gemini-helium-xhigh", "MODEL_PLACEHOLDER_M410"),
    ("gemini-helium-low", "MODEL_PLACEHOLDER_M410"),
    ("gemini-4-hydrogen-medium", "MODEL_PLACEHOLDER_M411"),
    ("gemini-4-hydrogen-high", "MODEL_PLACEHOLDER_M411"),
    ("gemini-4-hydrogen-xhigh", "MODEL_PLACEHOLDER_M411"),
    ("gemini-4-hydrogen-low", "MODEL_PLACEHOLDER_M411"),
    ("gemini-pro-orchestrator-neon", "MODEL_PLACEHOLDER_M420"),
    ("gemini-pro-orchestrator", "MODEL_PLACEHOLDER_M420"),
    ("claude-opus-5-5-medium", "MODEL_PLACEHOLDER_M421"),
    ("claude-opus-5-5-high", "MODEL_PLACEHOLDER_M421"),
    ("claude-opus-5-5-low", "MODEL_PLACEHOLDER_M421"),
    ("claude-sonnet-5-5-medium", "MODEL_PLACEHOLDER_M429"),
    ("claude-sonnet-5-5-high", "MODEL_PLACEHOLDER_M429"),
    ("claude-sonnet-5-5-low", "MODEL_PLACEHOLDER_M429"),
];

pub fn is_known_placeholder(id: &str) -> bool {
    PLACEHOLDERS.iter().any(|(pid, _)| *pid == id)
}

pub fn placeholder_label(id: &str) -> Option<&'static str> {
    PLACEHOLDERS
        .iter()
        .find(|(pid, _)| *pid == id)
        .map(|(_, name)| *name)
}

pub fn alias_to_placeholder(short_id: &str) -> Option<&'static str> {
    MODEL_ALIASES
        .iter()
        .find(|(alias, _)| *alias == short_id)
        .map(|(_, pid)| *pid)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(default = "default_host")]
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(rename = "baseUrl", default)]
    pub base_url: String,
    #[serde(rename = "apiKey", default)]
    pub api_key: String,
    #[serde(rename = "defaultModel", default)]
    pub default_model: String,
    #[serde(rename = "modelMap", default)]
    pub model_map: BTreeMap<String, String>,
    #[serde(default)]
    pub debug: bool,
}

fn default_host() -> String {
    "127.0.0.1".to_string()
}

fn default_port() -> u16 {
    50999
}

impl Default for Config {
    fn default() -> Self {
        Self {
            host: default_host(),
            port: default_port(),
            base_url: String::new(),
            api_key: String::new(),
            default_model: String::new(),
            model_map: BTreeMap::new(),
            debug: false,
        }
    }
}

pub fn clean_base_url(v: &str) -> String {
    let mut s = v.trim().trim_end_matches('/').to_string();
    let suffix = "/chat/completions";
    if s.len() >= suffix.len() && s[s.len() - suffix.len()..].eq_ignore_ascii_case(suffix) {
        s.truncate(s.len() - suffix.len());
        while s.ends_with('/') {
            s.pop();
        }
    }
    s
}

pub fn clean_api_key(v: &str) -> String {
    let s = v.trim();
    if s.len() >= 7 && s[..7].eq_ignore_ascii_case("bearer ") {
        s[7..].trim().to_string()
    } else {
        s.to_string()
    }
}

pub fn validate_base_url(v: &str) -> Result<String, String> {
    let cleaned = clean_base_url(v);
    let parsed = Url::parse(&cleaned)
        .map_err(|_| "Base URL tidak valid. Gunakan URL http:// atau https:// yang valid.".to_string())?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err("Base URL harus http:// atau https://".to_string());
    }
    if parsed.host_str().is_none() {
        return Err("Base URL harus memiliki host yang valid.".to_string());
    }
    Ok(cleaned)
}

pub fn allow_non_loopback() -> bool {
    std::env::var("BRIDGE_ALLOW_NON_LOOPBACK").ok().as_deref() == Some("1")
}

pub fn is_loopback_host(host: &str) -> bool {
    let trimmed = host.trim().trim_start_matches('[').trim_end_matches(']');
    if trimmed.eq_ignore_ascii_case("localhost") {
        return true;
    }
    trimmed
        .parse::<IpAddr>()
        .map(|ip| ip.is_loopback())
        .unwrap_or(false)
}

pub fn url_origin(v: &str) -> Option<String> {
    let cleaned = clean_base_url(v);
    if cleaned.is_empty() {
        return None;
    }
    let parsed = Url::parse(&cleaned).ok()?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return None;
    }
    parsed.host_str()?;
    Some(parsed.origin().ascii_serialization().to_ascii_lowercase())
}

pub fn same_url_origin(a: &str, b: &str) -> bool {
    matches!((url_origin(a), url_origin(b)), (Some(oa), Some(ob)) if oa == ob)
}

pub fn resolve_api_key_for_target(
    target_base_url: &str,
    provided_api_key: &str,
    clear_api_key: bool,
    saved_base_url: &str,
    saved_api_key: &str,
) -> Result<String, String> {
    let provided = clean_api_key(provided_api_key);
    if !provided.is_empty() {
        return Ok(provided);
    }
    if clear_api_key {
        return Ok(String::new());
    }
    if saved_api_key.is_empty() {
        return Ok(String::new());
    }
    if !saved_base_url.is_empty() && same_url_origin(target_base_url, saved_base_url) {
        return Ok(saved_api_key.to_string());
    }
    let old_origin = url_origin(saved_base_url).unwrap_or_else(|| "(belum diatur)".to_string());
    let new_origin = url_origin(target_base_url).unwrap_or_else(|| target_base_url.to_string());
    Err(format!(
        "Host Base URL berubah ({old_origin} -> {new_origin}). Demi keamanan, API key tersimpan tidak akan dikirim ke host berbeda. Masukkan API key baru untuk host ini, atau aktifkan opsi tanpa API key."
    ))
}

pub fn generate_random_token() -> String {
    let mut buf = [0u8; 24];
    getrandom::fill(&mut buf).expect("OS CSPRNG tidak tersedia");
    hex::encode(buf)
}

pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn is_allowed_redirect_target(orig: &Url, next: &Url) -> bool {
    if next.scheme() != "http" && next.scheme() != "https" {
        return false;
    }
    if orig.scheme() == "https" && next.scheme() != "https" {
        return false;
    }
    let orig_host = orig.host_str().map(str::to_ascii_lowercase);
    let next_host = next.host_str().map(str::to_ascii_lowercase);
    if orig_host.is_none() || orig_host != next_host {
        return false;
    }
    if orig.port_or_known_default() == next.port_or_known_default() {
        return true;
    }
    // Allow standard http (80) -> https (443) upgrade on the same host.
    orig.scheme() == "http"
        && next.scheme() == "https"
        && orig.port_or_known_default() == Some(80)
        && next.port_or_known_default() == Some(443)
}

pub fn validate_model_id(m: &str) -> Result<(), String> {
    if m.len() > 256 || m.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(format!("Nama model tidak valid (tanpa spasi): {}", &m[..m.len().min(80)]));
    }
    Ok(())
}

pub fn validate_model_map(input: &BTreeMap<String, String>) -> Result<BTreeMap<String, String>, String> {
    let mut out = BTreeMap::new();
    for (pid, model) in input {
        if !is_known_placeholder(pid) {
            continue;
        }
        let m = model.trim();
        if m.is_empty() {
            continue;
        }
        if let Err(_) = validate_model_id(m) {
            let label = placeholder_label(pid).unwrap_or(pid);
            return Err(format!("Nama model tidak valid untuk {}: {}", label, &m[..m.len().min(80)]));
        }
        out.insert(pid.clone(), m.to_string());
    }
    Ok(out)
}

impl Config {
    pub fn mapped_for_name(&self, id_or_name: &str) -> Option<&str> {
        let lower = id_or_name.to_ascii_lowercase();
        let pid = if lower.contains("orchestrator") {
            Some("MODEL_PLACEHOLDER_M420")
        } else if lower.contains("neon") {
            Some("MODEL_PLACEHOLDER_M408")
        } else if lower.contains("carbon") {
            Some("MODEL_PLACEHOLDER_M409")
        } else if lower.contains("helium") {
            Some("MODEL_PLACEHOLDER_M410")
        } else if lower.contains("hydrogen") {
            Some("MODEL_PLACEHOLDER_M411")
        } else if lower.contains("opus") {
            Some("MODEL_PLACEHOLDER_M421")
        } else if lower.contains("sonnet") {
            Some("MODEL_PLACEHOLDER_M429")
        } else {
            None
        };
        pid.and_then(|p| self.model_map.get(p))
            .map(String::as_str)
            .filter(|s| !s.is_empty())
    }

    pub fn resolve_model(&self, requested: Option<&str>) -> String {
        if let Some(raw_in) = requested {
            let raw = raw_in.trim();
            if !raw.is_empty() {
                if let Some(mapped) = self.model_map.get(raw) {
                    if !mapped.is_empty() {
                        return mapped.clone();
                    }
                }
                if let Some(short_id) = raw.rsplit('/').next() {
                    if let Some(mapped) = self.model_map.get(short_id) {
                        if !mapped.is_empty() {
                            return mapped.clone();
                        }
                    }
                    if let Some(alias_pid) = alias_to_placeholder(short_id) {
                        if let Some(mapped) = self.model_map.get(alias_pid) {
                            if !mapped.is_empty() {
                                return mapped.clone();
                            }
                        }
                    }
                    if let Some(mapped) = self.mapped_for_name(short_id) {
                        return mapped.to_string();
                    }
                }
            }
        }
        if !self.default_model.is_empty() {
            return self.default_model.clone();
        }
        requested
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("default")
            .to_string()
    }
}

pub fn detect_exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
}

pub fn resolve_config_path(exe_dir: &Path) -> PathBuf {
    if let Ok(p) = std::env::var("BRIDGE_CONFIG") {
        if !p.trim().is_empty() {
            return PathBuf::from(p);
        }
    }
    exe_dir.join("config.json")
}

pub fn load_config(config_file: &Path) -> Config {
    let mut cfg = Config::default();
    if config_file.exists() {
        if let Ok(raw) = fs::read_to_string(config_file) {
            let trimmed = raw.trim_start_matches('\u{feff}').trim();
            if !trimmed.is_empty() {
                if let Ok(parsed) = serde_json::from_str::<Config>(trimmed) {
                    cfg = parsed;
                }
            }
        }
    }
    if let Ok(h) = std::env::var("BRIDGE_HOST") {
        if !h.trim().is_empty() {
            cfg.host = h.trim().to_string();
        }
    }
    if let Ok(p) = std::env::var("BRIDGE_PORT") {
        if let Ok(port) = p.trim().parse::<u16>() {
            cfg.port = port;
        }
    }
    if let Ok(u) = std::env::var("BRIDGE_BASE_URL") {
        cfg.base_url = u;
    }
    if let Ok(k) = std::env::var("BRIDGE_API_KEY") {
        cfg.api_key = k;
    }
    if let Ok(m) = std::env::var("BRIDGE_MODEL") {
        cfg.default_model = m;
    }
    if std::env::var("AGY_DEBUG_PAYLOAD").ok().as_deref() == Some("1") {
        cfg.debug = true;
    }
    cfg.base_url = clean_base_url(&cfg.base_url);
    cfg.api_key = clean_api_key(&cfg.api_key);
    cfg.default_model = cfg.default_model.trim().to_string();
    if cfg.host.trim().is_empty() {
        cfg.host = default_host();
    }
    if cfg.port == 0 {
        cfg.port = default_port();
    }
    cfg
}

pub fn save_config(config_file: &Path, cfg: &Config) -> Result<(), String> {
    if let Some(parent) = config_file.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| format!("Gagal membuat folder config: {e}"))?;
        }
    }
    let json = serde_json::to_string_pretty(cfg)
        .map_err(|e| format!("Gagal serialize config: {e}"))?
        + "\n";
    let tmp = config_file.with_extension("json.tmp");
    fs::write(&tmp, &json).map_err(|e| format!("Gagal menulis config sementara: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    }
    if let Err(rename_err) = fs::rename(&tmp, config_file) {
        let _ = fs::remove_file(&tmp);
        fs::write(config_file, &json)
            .map_err(|e| format!("Gagal menyimpan config ({rename_err}): {e}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(config_file, fs::Permissions::from_mode(0o600));
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequestLog {
    pub ts: String,
    #[serde(rename = "requestedModel")]
    pub requested_model: String,
    #[serde(rename = "targetModel")]
    pub target_model: String,
    pub stream: bool,
    pub status: u16,
    #[serde(rename = "latencyMs")]
    pub latency_ms: u64,
    pub error: Option<String>,
}

pub struct AppState {
    pub cfg: RwLock<Config>,
    pub config_file: PathBuf,
    pub exe_dir: PathBuf,
    pub last_activity_ms: AtomicI64,
    pub recent_requests: RwLock<VecDeque<RequestLog>>,
    pub http_client: reqwest::Client,
    pub server_error: RwLock<Option<String>>,
    pub server_ready: RwLock<bool>,
    pub admin_api_enabled: bool,
    pub admin_token: Option<String>,
    pub allow_non_loopback: bool,
}

impl AppState {
    pub fn new(
        exe_dir: PathBuf,
        config_file: PathBuf,
        cfg: Config,
        admin_api_enabled: bool,
        admin_token: Option<String>,
        allow_non_loopback: bool,
    ) -> Self {
        let redirect_policy = reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 3 {
                return attempt.error("terlalu banyak redirect dari upstream");
            }
            if let Some(orig) = attempt.previous().first() {
                if is_allowed_redirect_target(orig, attempt.url()) {
                    return attempt.follow();
                }
                let dest = attempt.url().origin().ascii_serialization();
                return attempt.error(format!(
                    "redirect lintas host ke {dest} diblokir demi keamanan — gunakan URL tujuan langsung di Base URL"
                ));
            }
            attempt.stop()
        });
        let http_client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(20))
            .tcp_keepalive(Duration::from_secs(20))
            .pool_idle_timeout(Duration::from_secs(4))
            .redirect(redirect_policy)
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            cfg: RwLock::new(cfg),
            config_file,
            exe_dir,
            last_activity_ms: AtomicI64::new(0),
            recent_requests: RwLock::new(VecDeque::with_capacity(26)),
            http_client,
            server_error: RwLock::new(None),
            server_ready: RwLock::new(false),
            admin_api_enabled,
            admin_token,
            allow_non_loopback,
        }
    }

    pub fn touch_activity(&self) {
        self.last_activity_ms.store(now_ms(), Ordering::Relaxed);
    }

    pub fn activity_age_ms(&self) -> Option<i64> {
        let last = self.last_activity_ms.load(Ordering::Relaxed);
        if last <= 0 {
            None
        } else {
            Some((now_ms() - last).max(0))
        }
    }

    pub fn record_request(
        &self,
        requested_model: String,
        target_model: String,
        stream: bool,
        status: u16,
        latency_ms: u64,
        error: Option<String>,
    ) {
        self.touch_activity();
        let entry = RequestLog {
            ts: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            requested_model,
            target_model,
            stream,
            status,
            latency_ms,
            error,
        };
        if let Ok(mut guard) = self.recent_requests.write() {
            guard.push_front(entry);
            while guard.len() > 25 {
                guard.pop_back();
            }
        }
    }

    pub fn clear_requests(&self) {
        if let Ok(mut guard) = self.recent_requests.write() {
            guard.clear();
        }
    }

    pub fn snapshot_requests(&self, limit: usize) -> Vec<RequestLog> {
        self.recent_requests
            .read()
            .map(|g| g.iter().take(limit).cloned().collect())
            .unwrap_or_default()
    }
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_urls_and_keys() {
        assert_eq!(
            clean_base_url("https://example.com/v1/chat/completions/"),
            "https://example.com/v1"
        );
        assert_eq!(clean_base_url("  http://127.0.0.1:8080/v1/// "), "http://127.0.0.1:8080/v1");
        assert_eq!(clean_api_key("Bearer sk-test-123"), "sk-test-123");
        assert_eq!(clean_api_key("bearer   sk-abc  "), "sk-abc");
    }

    #[test]
    fn resolves_placeholders_and_aliases() {
        let mut cfg = Config::default();
        cfg.default_model = "fallback-model".into();
        cfg.model_map
            .insert("MODEL_PLACEHOLDER_M408".into(), "neon-target".into());
        assert_eq!(cfg.resolve_model(Some("MODEL_PLACEHOLDER_M408")), "neon-target");
        assert_eq!(cfg.resolve_model(Some("models/MODEL_PLACEHOLDER_M408")), "neon-target");
        assert_eq!(cfg.resolve_model(Some("gemini-4-neon-xhigh")), "neon-target");
        assert_eq!(cfg.resolve_model(Some("MODEL_PLACEHOLDER_M409")), "fallback-model");
    }

    #[test]
    fn blocks_saved_api_key_on_host_change() {
        let same = resolve_api_key_for_target(
            "https://api.example.com/v2",
            "",
            false,
            "https://api.example.com/v1",
            "sk-secret",
        );
        assert_eq!(same.unwrap(), "sk-secret");

        let cross = resolve_api_key_for_target(
            "https://evil.example.net/v1",
            "",
            false,
            "https://api.example.com/v1",
            "sk-secret",
        );
        assert!(cross.is_err());

        let cleared = resolve_api_key_for_target(
            "http://127.0.0.1:11434/v1",
            "",
            true,
            "https://api.example.com/v1",
            "sk-secret",
        );
        assert_eq!(cleared.unwrap(), "");

        let explicit = resolve_api_key_for_target(
            "https://other.example.net/v1",
            "Bearer sk-new",
            false,
            "https://api.example.com/v1",
            "sk-secret",
        );
        assert_eq!(explicit.unwrap(), "sk-new");
    }

    #[test]
    fn validates_loopback_and_redirects() {
        assert!(is_loopback_host("127.0.0.1"));
        assert!(is_loopback_host("localhost"));
        assert!(is_loopback_host("::1"));
        assert!(is_loopback_host("[::1]"));
        assert!(!is_loopback_host("0.0.0.0"));
        assert!(!is_loopback_host("192.168.1.5"));

        let u_http = Url::parse("http://api.example.com/v1/models").unwrap();
        let u_https = Url::parse("https://api.example.com/v1/models").unwrap();
        let u_evil = Url::parse("https://evil.com/v1/models").unwrap();
        assert!(is_allowed_redirect_target(&u_http, &u_https));
        assert!(!is_allowed_redirect_target(&u_https, &u_http));
        assert!(!is_allowed_redirect_target(&u_https, &u_evil));
    }
}
