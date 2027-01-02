//! 身分驗證：密碼雜湊、登入 cookie（無狀態 HMAC，重開機不會被登出）、
//! WebDAV 的 Basic Auth（含快取，避免每個請求都跑一次慢雜湊）。

use crate::config::{Config, Role, Share, User};
use crate::state::AppState;
use axum::http::{HeaderMap, header};
use base64::Engine;
use hmac::{KeyInit, Mac};
use sha2::{Digest, Sha256};
use std::net::SocketAddr;
use std::time::{SystemTime, UNIX_EPOCH};

const ROUNDS: u32 = 120_000;
pub const COOKIE: &str = "hd_session";
const SESSION_DAYS: u64 = 30;

pub fn hash_password(pass: &str, salt_hex: &str) -> String {
    let salt = hex::decode(salt_hex).unwrap_or_default();
    let mut out = [0u8; 32];
    pbkdf2::pbkdf2_hmac::<Sha256>(pass.as_bytes(), &salt, ROUNDS, &mut out);
    hex::encode(out)
}

pub fn new_user(name: &str, pass: &str, role: Role) -> User {
    let salt = crate::config::random_hex(16);
    User { name: name.into(), hash: hash_password(pass, &salt), salt, role, ver: 0 }
}

pub fn verify(user: &User, pass: &str) -> bool {
    ct_eq(hash_password(pass, &user.salt).as_bytes(), user.hash.as_bytes())
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn sign(secret: &str, payload: &str) -> String {
    let mut mac = hmac::Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("hmac key");
    mac.update(payload.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

pub fn make_token(cfg: &Config, user: &User) -> String {
    let exp = now() + SESSION_DAYS * 86400;
    let payload = format!("{}:{}:{}", user.ver, exp, user.name);
    let b = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&payload);
    format!("{b}.{}", sign(&cfg.secret, &payload))
}

pub fn session_cookie(token: &str, secure: bool) -> String {
    format!(
        "{COOKIE}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={}{}",
        SESSION_DAYS * 86400,
        if secure { "; Secure" } else { "" }
    )
}

pub fn clear_cookie() -> String {
    format!("{COOKIE}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0")
}

fn user_from_token(cfg: &Config, token: &str) -> Option<User> {
    let (b, sig) = token.split_once('.')?;
    let payload = String::from_utf8(
        base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(b).ok()?,
    )
    .ok()?;
    if !ct_eq(sign(&cfg.secret, &payload).as_bytes(), sig.as_bytes()) {
        return None;
    }
    let mut it = payload.splitn(3, ':');
    let ver: u32 = it.next()?.parse().ok()?;
    let exp: u64 = it.next()?.parse().ok()?;
    let name = it.next()?;
    if exp < now() {
        return None;
    }
    let u = cfg.user(name)?;
    (u.ver == ver).then(|| u.clone())
}

fn cookie_value<'a>(headers: &'a HeaderMap, key: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .map(str::trim)
        .find_map(|kv| kv.strip_prefix(key).and_then(|r| r.strip_prefix('=')))
}

/// 目前請求者是誰、能做什麼
#[derive(Clone, Debug)]
pub struct Ident {
    pub name: String,
    pub role: Option<Role>,
    pub guest: bool,
    pub guest_upload: bool,
    pub local: bool,
    pub ip: Option<std::net::IpAddr>,
    /// iPhone / Windows / Mac（Finder）…
    pub device: String,
}

impl Ident {
    pub fn anonymous() -> Ident {
        Ident {
            name: String::new(),
            role: None,
            guest: false,
            guest_upload: false,
            local: false,
            ip: None,
            device: String::new(),
        }
    }
    pub fn is_admin(&self) -> bool {
        self.role == Some(Role::Admin)
    }
    /// 可改名、刪除、覆寫
    pub fn can_write(&self) -> bool {
        self.role.is_some_and(Role::can_write)
    }
    /// 可上傳新檔案
    pub fn can_upload(&self) -> bool {
        self.can_write() || (self.guest && self.guest_upload)
    }
    pub fn can_see(&self, share: &Share) -> bool {
        if share.private { self.is_admin() || (self.signed_in() && share.members.iter().any(|n| n == &self.name)) } else { self.role.is_some() || (self.guest && share.guest) }
    }
    pub fn signed_in(&self) -> bool {
        self.role.is_some()
    }
}

fn ident_for(u: &User, local: bool) -> Ident {
    Ident {
        name: u.name.clone(),
        role: Some(u.role),
        guest: false,
        guest_upload: false,
        local,
        ip: None,
        device: String::new(),
    }
}

/// 解析順序：登入 cookie → Basic Auth → 本機管理員 → 訪客
pub fn identify(state: &AppState, headers: &HeaderMap, peer: SocketAddr) -> Ident {
    let mut w = identify_inner(state, headers, peer);
    w.ip = Some(peer.ip());
    w.device = crate::monitor::device_label(
        headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or(""),
    );
    w
}

fn identify_inner(state: &AppState, headers: &HeaderMap, peer: SocketAddr) -> Ident {
    let local = peer.ip().is_loopback();
    let cfg = state.cfg.read().unwrap();

    if let Some(tok) = cookie_value(headers, COOKIE) {
        if let Some(u) = user_from_token(&cfg, tok) {
            return ident_for(&u, local);
        }
    }

    if let Some(u) = basic_user(state, &cfg, headers) {
        return ident_for(&u, local);
    }

    if local && cfg.local_admin && host_is_local(headers) {
        return Ident {
            name: "本機".into(),
            role: Some(Role::Admin),
            guest: false,
            guest_upload: false,
            local,
            ip: None,
            device: String::new(),
        };
    }

    if cfg.guest.enabled {
        return Ident {
            name: "訪客".into(),
            role: None,
            guest: true,
            guest_upload: cfg.guest.upload,
            local,
            ip: None,
            device: String::new(),
        };
    }
    Ident { local, ..Ident::anonymous() }
}

/// 送了 Basic Auth 但帳密錯誤（用來決定 WebDAV 要不要回 401）
pub fn has_basic(headers: &HeaderMap) -> bool {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("Basic "))
}

fn basic_user(state: &AppState, cfg: &Config, headers: &HeaderMap) -> Option<User> {
    let raw = headers.get(header::AUTHORIZATION)?.to_str().ok()?.strip_prefix("Basic ")?;
    let key = hex::encode(Sha256::digest(format!("{}|{raw}", cfg.secret)));
    {
        let cache = state.basic_cache.lock().unwrap();
        if let Some((name, ver)) = cache.get(&key) {
            let u = cfg.user(name)?;
            return (u.ver == *ver).then(|| u.clone());
        }
    }
    let decoded = String::from_utf8(base64::engine::general_purpose::STANDARD.decode(raw).ok()?).ok()?;
    let (name, pass) = decoded.split_once(':')?;
    // Windows 會送 "電腦名\使用者"
    let name = name.rsplit('\\').next().unwrap_or(name);
    let u = cfg.user(name)?;
    if !verify(u, pass) {
        return None;
    }
    let mut cache = state.basic_cache.lock().unwrap();
    if cache.len() > 256 {
        cache.clear();
    }
    cache.insert(key, (u.name.clone(), u.ver));
    Some(u.clone())
}

/// 防 DNS rebinding：本機免登入只在 Host 是 localhost / 127.0.0.1 / [::1] 時成立
pub fn host_is_local(headers: &HeaderMap) -> bool {
    let Some(h) = headers.get(header::HOST).and_then(|v| v.to_str().ok()) else {
        return true; // HTTP/1.0 沒有 Host
    };
    let host = if h.starts_with('[') {
        h.split(']').next().unwrap_or("").trim_start_matches('[')
    } else {
        h.rsplit_once(':').map_or(h, |(a, _)| a)
    };
    matches!(host, "localhost" | "127.0.0.1" | "::1")
}

pub fn valid_username(n: &str) -> bool {
    !n.is_empty()
        && n.chars().count() <= 32
        && !n.chars().any(|c| c.is_control() || matches!(c, ':' | '\\' | '/' | '"'))
        && n.trim() == n
}
