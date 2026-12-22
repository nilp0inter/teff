use std::fmt;
use std::fs;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::Deserialize;
use sha2::{Digest, Sha256};

pub const DEFAULT_LISTEN_ADDR: &str = "0.0.0.0:8080";
pub const DEFAULT_ASSETS_DIR: &str = "/usr/share/teff/ui";
pub const DEFAULT_MAX_UPSTREAM_REQUESTS: usize = 8;
pub const PROD_GITHUB_WEB_ORIGIN: &str = "https://github.com";
pub const PROD_GITHUB_API_ORIGIN: &str = "https://api.github.com";
pub const KEY_LEN: usize = 32;

pub trait Clock: Send + Sync + fmt::Debug {
    fn now_secs(&self) -> i64;
}

#[derive(Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_secs(&self) -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
    }
}

#[derive(Debug, Clone)]
pub struct EngineManifest {
    pub engine_url: String,
    pub engine_revision: String,
}

#[derive(Deserialize)]
struct RawEngineManifest {
    engine_url: String,
    engine_revision: String,
}

#[derive(Clone)]
pub struct Config {
    pub public_url: String,
    pub is_https: bool,
    pub enable_hsts: bool,
    pub allow_direct_commits: bool,
    pub listen_addr: SocketAddr,
    pub assets_dir: PathBuf,
    pub engine_manifest: EngineManifest,
    pub github_client_id: String,
    pub github_app_slug: String,
    pub github_client_secret: String,
    pub cookie_key: [u8; KEY_LEN],
    pub max_upstream_requests: usize,
    pub instance_id: String,
    pub github_install_url: String,
    pub github_web_origin: String,
    pub github_api_origin: String,
    pub clock: Arc<dyn Clock>,
}

impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("public_url", &self.public_url)
            .field("is_https", &self.is_https)
            .field("enable_hsts", &self.enable_hsts)
            .field("allow_direct_commits", &self.allow_direct_commits)
            .field("listen_addr", &self.listen_addr)
            .field("assets_dir", &self.assets_dir)
            .field("github_client_id", &self.github_client_id)
            .field("github_app_slug", &self.github_app_slug)
            .field("github_client_secret", &"[redacted]")
            .field("cookie_key", &"[redacted]")
            .field("max_upstream_requests", &self.max_upstream_requests)
            .field("instance_id", &self.instance_id)
            .finish()
    }
}

#[derive(Debug)]
pub struct ConfigError(pub String);

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ConfigError {}

impl Config {
    pub fn from_env() -> Result<Self, ConfigError> {
        let public_url_raw = require_env("TEFF_PUBLIC_URL")?;
        let (public_url, is_https) = parse_public_origin(&public_url_raw)?;

        let listen_raw =
            std::env::var("TEFF_LISTEN_ADDR").unwrap_or_else(|_| DEFAULT_LISTEN_ADDR.to_owned());
        let listen_addr: SocketAddr = listen_raw
            .parse()
            .map_err(|_| ConfigError("TEFF_LISTEN_ADDR must be a valid socket address".into()))?;

        let assets_raw =
            std::env::var("TEFF_ASSETS_DIR").unwrap_or_else(|_| DEFAULT_ASSETS_DIR.to_owned());
        let assets_dir = PathBuf::from(assets_raw);
        let engine_manifest = load_and_validate_assets(&assets_dir)?;

        let github_client_id = require_nonempty_env("TEFF_GITHUB_CLIENT_ID")?;
        let github_app_slug = validate_app_slug(&require_nonempty_env("TEFF_GITHUB_APP_SLUG")?)?;

        let secret_file = require_nonempty_env("TEFF_GITHUB_CLIENT_SECRET_FILE")?;
        let github_client_secret =
            read_secret_file(Path::new(&secret_file), "TEFF_GITHUB_CLIENT_SECRET_FILE")?;

        let key_file = require_nonempty_env("TEFF_COOKIE_KEY_FILE")?;
        let cookie_key_raw = read_secret_file(Path::new(&key_file), "TEFF_COOKIE_KEY_FILE")?;
        let cookie_key = decode_cookie_key(&cookie_key_raw)?;

        let max_upstream_requests = match std::env::var("TEFF_MAX_UPSTREAM_REQUESTS") {
            Ok(raw) if !raw.trim().is_empty() => {
                let parsed: usize = raw.trim().parse().map_err(|_| {
                    ConfigError("TEFF_MAX_UPSTREAM_REQUESTS must be a positive integer".into())
                })?;
                if parsed == 0 {
                    return Err(ConfigError(
                        "TEFF_MAX_UPSTREAM_REQUESTS must be greater than zero".into(),
                    ));
                }
                parsed
            }
            _ => DEFAULT_MAX_UPSTREAM_REQUESTS,
        };

        let disable_hsts = parse_optional_bool_env("TEFF_DISABLE_HSTS")?.unwrap_or(false);
        let enable_hsts = is_https && !disable_hsts;
        let allow_direct_commits =
            parse_optional_bool_env("TEFF_ALLOW_DIRECT_COMMITS")?.unwrap_or(false);

        let instance_id = derive_instance_id(&public_url, &github_client_id);
        let github_install_url =
            format!("{PROD_GITHUB_WEB_ORIGIN}/apps/{github_app_slug}/installations/new");

        Ok(Self {
            public_url,
            is_https,
            enable_hsts,
            allow_direct_commits,
            listen_addr,
            assets_dir,
            engine_manifest,
            github_client_id,
            github_app_slug,
            github_client_secret,
            cookie_key,
            max_upstream_requests,
            instance_id,
            github_install_url,
            github_web_origin: PROD_GITHUB_WEB_ORIGIN.to_owned(),
            github_api_origin: PROD_GITHUB_API_ORIGIN.to_owned(),
            clock: Arc::new(SystemClock),
        })
    }

    pub fn callback_url(&self) -> String {
        format!("{}/auth/github/callback", self.public_url)
    }

    pub fn generate_key_base64() -> Result<String, ConfigError> {
        let mut key = [0u8; KEY_LEN];
        getrandom::fill(&mut key)
            .map_err(|_| ConfigError("failed to read cryptographic randomness".into()))?;
        Ok(STANDARD.encode(key))
    }

    /// Constructs a configuration with explicit origins and clock for in-process
    /// integration tests and the `test-fixtures` binary. Production `teff-server`
    /// never exposes provider URL overrides via environment variables, CLI, or HTTP.
    #[doc(hidden)]
    #[allow(clippy::too_many_arguments)]
    pub fn for_testing(
        public_url: &str,
        assets_dir: PathBuf,
        github_client_id: &str,
        github_app_slug: &str,
        github_client_secret: &str,
        cookie_key: [u8; KEY_LEN],
        github_web_origin: &str,
        github_api_origin: &str,
        max_upstream_requests: usize,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, ConfigError> {
        let (canonical, is_https) = parse_public_origin(public_url)?;
        let engine_manifest = load_and_validate_assets(&assets_dir)?;
        let slug = validate_app_slug(github_app_slug)?;
        let instance_id = derive_instance_id(&canonical, github_client_id);
        let github_install_url = format!(
            "{}/apps/{slug}/installations/new",
            github_web_origin.trim_end_matches('/')
        );
        Ok(Self {
            public_url: canonical,
            is_https,
            enable_hsts: is_https,
            allow_direct_commits: false,
            listen_addr: SocketAddr::from(([127, 0, 0, 1], 0)),
            assets_dir,
            engine_manifest,
            github_client_id: github_client_id.to_owned(),
            github_app_slug: slug,
            github_client_secret: github_client_secret.to_owned(),
            cookie_key,
            max_upstream_requests,
            instance_id,
            github_install_url,
            github_web_origin: github_web_origin.trim_end_matches('/').to_owned(),
            github_api_origin: github_api_origin.trim_end_matches('/').to_owned(),
            clock,
        })
    }
}

pub fn derive_instance_id(canonical_origin: &str, client_id: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"teff-instance-v1\0");
    hasher.update(canonical_origin.as_bytes());
    hasher.update(b"\0");
    hasher.update(client_id.as_bytes());
    let digest = hasher.finalize();
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

pub fn parse_public_origin(raw: &str) -> Result<(String, bool), ConfigError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ConfigError("TEFF_PUBLIC_URL must not be empty".into()));
    }
    let parsed = reqwest::Url::parse(trimmed)
        .map_err(|_| ConfigError("TEFF_PUBLIC_URL must be a valid URL".into()))?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(ConfigError(
            "TEFF_PUBLIC_URL must not contain credentials".into(),
        ));
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err(ConfigError(
            "TEFF_PUBLIC_URL must not contain a query or fragment".into(),
        ));
    }
    if parsed.path() != "/" && !parsed.path().is_empty() {
        return Err(ConfigError(
            "TEFF_PUBLIC_URL must not contain a path prefix".into(),
        ));
    }
    let scheme = parsed.scheme();
    let is_https = match scheme {
        "https" => true,
        "http" => {
            if !is_loopback_host(parsed.host_str()) {
                return Err(ConfigError(
                    "TEFF_PUBLIC_URL must use https (http allowed only on loopback)".into(),
                ));
            }
            false
        }
        _ => {
            return Err(ConfigError(
                "TEFF_PUBLIC_URL scheme must be https (or http on loopback)".into(),
            ));
        }
    };
    let host = parsed
        .host_str()
        .ok_or_else(|| ConfigError("TEFF_PUBLIC_URL must include a host".into()))?;
    if host.is_empty() {
        return Err(ConfigError("TEFF_PUBLIC_URL must include a host".into()));
    }
    let canonical = match parsed.port() {
        Some(port) => format!("{scheme}://{host}:{port}"),
        None => format!("{scheme}://{host}"),
    };
    Ok((canonical, is_https))
}

fn is_loopback_host(host: Option<&str>) -> bool {
    let Some(host) = host else {
        return false;
    };
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    let stripped = host
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(host);
    stripped.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

fn validate_app_slug(raw: &str) -> Result<String, ConfigError> {
    if raw.is_empty()
        || !raw
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err(ConfigError(
            "TEFF_GITHUB_APP_SLUG must be a lowercase slug ([a-z0-9-]+)".into(),
        ));
    }
    Ok(raw.to_owned())
}

pub fn parse_optional_bool_env(key: &str) -> Result<Option<bool>, ConfigError> {
    let Ok(raw) = std::env::var(key) else {
        return Ok(None);
    };
    parse_optional_bool_str(&raw, key)
}

pub fn parse_optional_bool_str(raw: &str, key: &str) -> Result<Option<bool>, ConfigError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    match trimmed.to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Ok(Some(true)),
        "0" | "false" | "no" | "off" => Ok(Some(false)),
        _ => Err(ConfigError(format!(
            "{key} must be a boolean (true/false/1/0/yes/no/on/off)"
        ))),
    }
}

fn require_env(key: &str) -> Result<String, ConfigError> {
    std::env::var(key).map_err(|_| ConfigError(format!("{key} is required")))
}

fn require_nonempty_env(key: &str) -> Result<String, ConfigError> {
    let value = require_env(key)?;
    if value.trim().is_empty() {
        return Err(ConfigError(format!("{key} must not be empty")));
    }
    Ok(value.trim().to_owned())
}

fn read_secret_file(path: &Path, key: &str) -> Result<String, ConfigError> {
    let raw = fs::read_to_string(path)
        .map_err(|_| ConfigError(format!("{key} must point to a readable UTF-8 file")))?;
    let trimmed = raw
        .strip_suffix("\r\n")
        .or_else(|| raw.strip_suffix('\n'))
        .unwrap_or(&raw);
    if trimmed.is_empty() {
        return Err(ConfigError(format!("{key} file must not be empty")));
    }
    Ok(trimmed.to_owned())
}

pub fn decode_cookie_key(raw: &str) -> Result<[u8; KEY_LEN], ConfigError> {
    let bytes = STANDARD
        .decode(raw)
        .map_err(|_| ConfigError("TEFF_COOKIE_KEY_FILE must contain valid base64".into()))?;
    if bytes.len() != KEY_LEN {
        return Err(ConfigError(
            "TEFF_COOKIE_KEY_FILE must decode to exactly 32 bytes".into(),
        ));
    }
    let mut key = [0u8; KEY_LEN];
    key.copy_from_slice(&bytes);
    Ok(key)
}

pub fn load_and_validate_assets(dir: &Path) -> Result<EngineManifest, ConfigError> {
    let index_path = dir.join("index.html");
    if !index_path.is_file() {
        return Err(ConfigError(
            "TEFF_ASSETS_DIR must contain index.html".into(),
        ));
    }
    let manifest_path = dir.join("engine-manifest.json");
    let raw = fs::read_to_string(&manifest_path)
        .map_err(|_| ConfigError("TEFF_ASSETS_DIR must contain engine-manifest.json".into()))?;
    let parsed: RawEngineManifest = serde_json::from_str(&raw)
        .map_err(|_| ConfigError("engine-manifest.json is malformed".into()))?;
    if !parsed.engine_url.starts_with("/engine/")
        || parsed.engine_url.contains("..")
        || parsed.engine_url.contains('\\')
        || parsed.engine_url.contains('?')
        || parsed.engine_url.contains('#')
    {
        return Err(ConfigError(
            "engine-manifest.json engine_url must be a same-origin /engine/ path".into(),
        ));
    }
    if parsed.engine_revision.len() != 64
        || !parsed
            .engine_revision
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        return Err(ConfigError(
            "engine-manifest.json engine_revision must be lowercase 64-hex SHA-256".into(),
        ));
    }
    let rel = parsed.engine_url.trim_start_matches('/');
    if !dir.join(rel).is_file() {
        return Err(ConfigError(
            "engine-manifest.json references a missing engine module".into(),
        ));
    }
    Ok(EngineManifest {
        engine_url: parsed.engine_url,
        engine_revision: parsed.engine_revision,
    })
}
