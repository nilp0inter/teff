use axum::http::header::COOKIE;
use axum::http::{HeaderMap, HeaderValue};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use cookie::{Cookie, SameSite};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::config::{Config, KEY_LEN};
use crate::error::ApiError;

pub const MAX_COOKIE_VALUE_BYTES: usize = 3800;
pub const COOKIE_VERSION: u8 = 1;
pub const NONCE_LEN: usize = 24;
pub const SESSION_LIFETIME_SECS: i64 = 7 * 24 * 60 * 60;
pub const OAUTH_LIFETIME_SECS: i64 = 10 * 60;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthCookiePayload {
    pub v: u8,
    pub user_id: String,
    pub user_node_id: String,
    pub login: String,
    pub access_token: String,
    pub refresh_token: String,
    pub access_expires_at: i64,
    pub refresh_expires_at: i64,
    pub session_expires_at: i64,
    pub csrf_token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OAuthCookiePayload {
    pub v: u8,
    pub state: String,
    pub pkce_verifier: String,
    pub expires_at: i64,
}

#[derive(Debug, Clone, Copy)]
pub enum CookieKind {
    Auth,
    OAuth,
}

impl CookieKind {
    fn aad_label(self) -> &'static str {
        match self {
            Self::Auth => "auth",
            Self::OAuth => "oauth",
        }
    }

    pub fn name(self, is_https: bool) -> &'static str {
        match (self, is_https) {
            (Self::Auth, true) => "__Host-teff_auth",
            (Self::Auth, false) => "teff_auth",
            (Self::OAuth, true) => "__Host-teff_oauth",
            (Self::OAuth, false) => "teff_oauth",
        }
    }

    fn same_site(self) -> SameSite {
        match self {
            Self::Auth => SameSite::Strict,
            Self::OAuth => SameSite::Lax,
        }
    }
}

fn associated_data(config: &Config, kind: CookieKind) -> Vec<u8> {
    let mut aad = Vec::with_capacity(
        kind.aad_label().len() + config.public_url.len() + config.github_client_id.len() + 8,
    );
    aad.extend_from_slice(kind.aad_label().as_bytes());
    aad.push(0);
    aad.push(b'v');
    aad.push(b'0' + COOKIE_VERSION);
    aad.push(0);
    aad.extend_from_slice(config.public_url.as_bytes());
    aad.push(0);
    aad.extend_from_slice(config.github_client_id.as_bytes());
    aad
}

fn cipher(key: &[u8; KEY_LEN]) -> XChaCha20Poly1305 {
    XChaCha20Poly1305::new(key.into())
}

pub fn seal_value<T: Serialize>(
    config: &Config,
    kind: CookieKind,
    payload: &T,
) -> Result<String, ApiError> {
    let plaintext = serde_json::to_vec(payload)
        .map_err(|_| ApiError::invalid_input("failed to serialize cookie payload"))?;
    let mut nonce_bytes = [0u8; NONCE_LEN];
    getrandom::fill(&mut nonce_bytes)
        .map_err(|_| ApiError::github_unavailable("random source unavailable"))?;
    let nonce = XNonce::from(nonce_bytes);
    let aad = associated_data(config, kind);
    let ciphertext = cipher(&config.cookie_key)
        .encrypt(
            &nonce,
            Payload {
                msg: &plaintext,
                aad: &aad,
            },
        )
        .map_err(|_| ApiError::github_unavailable("failed to encrypt cookie payload"))?;
    let mut combined = Vec::with_capacity(NONCE_LEN + ciphertext.len());
    combined.extend_from_slice(&nonce_bytes);
    combined.extend_from_slice(&ciphertext);
    let encoded = URL_SAFE_NO_PAD.encode(combined);
    if encoded.len() > MAX_COOKIE_VALUE_BYTES {
        return Err(ApiError::auth_cookie_too_large());
    }
    Ok(encoded)
}

pub fn open_value<T: DeserializeOwned>(
    config: &Config,
    kind: CookieKind,
    encoded: &str,
) -> Option<T> {
    if encoded.is_empty() || encoded.len() > MAX_COOKIE_VALUE_BYTES {
        return None;
    }
    let combined = URL_SAFE_NO_PAD.decode(encoded).ok()?;
    if combined.len() <= NONCE_LEN {
        return None;
    }
    let (nonce_slice, ciphertext) = combined.split_at(NONCE_LEN);
    let nonce_bytes: [u8; NONCE_LEN] = nonce_slice.try_into().ok()?;
    let nonce = XNonce::from(nonce_bytes);
    let aad = associated_data(config, kind);
    let plaintext = cipher(&config.cookie_key)
        .decrypt(
            &nonce,
            Payload {
                msg: ciphertext,
                aad: &aad,
            },
        )
        .ok()?;
    serde_json::from_slice(&plaintext).ok()
}

pub fn set_cookie_header(
    config: &Config,
    kind: CookieKind,
    value: String,
    max_age_secs: i64,
) -> Result<HeaderValue, ApiError> {
    if value.len() > MAX_COOKIE_VALUE_BYTES {
        return Err(ApiError::auth_cookie_too_large());
    }
    let name = kind.name(config.is_https);
    let mut builder = Cookie::build((name, value))
        .path("/")
        .http_only(true)
        .same_site(kind.same_site())
        .max_age(cookie::time::Duration::seconds(max_age_secs.max(0)));
    if config.is_https {
        builder = builder.secure(true);
    }
    let header_str = builder.build().to_string();
    HeaderValue::from_str(&header_str)
        .map_err(|_| ApiError::invalid_input("failed to format cookie header"))
}

pub fn clear_cookie_header(config: &Config, kind: CookieKind) -> HeaderValue {
    let name = kind.name(config.is_https);
    let mut builder = Cookie::build((name, ""))
        .path("/")
        .http_only(true)
        .same_site(kind.same_site())
        .max_age(cookie::time::Duration::seconds(0));
    if config.is_https {
        builder = builder.secure(true);
    }
    HeaderValue::from_str(&builder.build().to_string())
        .expect("static clear cookie header is valid")
}

pub fn read_raw_cookie(headers: &HeaderMap, config: &Config, kind: CookieKind) -> Option<String> {
    let target = kind.name(config.is_https);
    for header in headers.get_all(COOKIE) {
        let Ok(raw) = header.to_str() else {
            continue;
        };
        for part in Cookie::split_parse(raw) {
            if let Ok(parsed) = part
                && parsed.name() == target
            {
                return Some(parsed.value().to_owned());
            }
        }
    }
    None
}

pub fn read_auth_cookie(headers: &HeaderMap, config: &Config) -> Option<AuthCookiePayload> {
    let raw = read_raw_cookie(headers, config, CookieKind::Auth)?;
    let payload: AuthCookiePayload = open_value(config, CookieKind::Auth, &raw)?;
    if payload.v != COOKIE_VERSION {
        return None;
    }
    Some(payload)
}

pub fn read_oauth_cookie(headers: &HeaderMap, config: &Config) -> Option<OAuthCookiePayload> {
    let raw = read_raw_cookie(headers, config, CookieKind::OAuth)?;
    let payload: OAuthCookiePayload = open_value(config, CookieKind::OAuth, &raw)?;
    if payload.v != COOKIE_VERSION {
        return None;
    }
    Some(payload)
}

pub fn random_token_base64url(len_bytes: usize) -> Result<String, ApiError> {
    let mut buf = vec![0u8; len_bytes];
    getrandom::fill(&mut buf)
        .map_err(|_| ApiError::github_unavailable("random source unavailable"))?;
    Ok(URL_SAFE_NO_PAD.encode(buf))
}

pub fn constant_time_eq(a: &str, b: &str) -> bool {
    let a = a.as_bytes();
    let b = b.as_bytes();
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}
