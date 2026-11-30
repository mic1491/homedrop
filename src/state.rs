//! 共用狀態、錯誤型別、安全的路徑解析（防止 ../ 與符號連結跳出分享資料夾）。

use crate::auth::Ident;
use crate::config::{Config, Share};
use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, RwLock};

pub struct AppState {
    pub cfg: RwLock<Config>,
    /// 每個分享一個 WebDAV handler（內含鎖定表，要跨請求保留）
    pub dav: Mutex<HashMap<String, dav_server::DavHandler>>,
    /// Basic Auth 驗證結果快取：key → (使用者, gen)
    pub basic_cache: Mutex<HashMap<String, (String, u32)>>,
    pub port: u16,
}

impl AppState {
    pub fn new(cfg: Config) -> Self {
        let port = cfg.port;
        AppState {
            cfg: RwLock::new(cfg),
            dav: Mutex::new(HashMap::new()),
            basic_cache: Mutex::new(HashMap::new()),
            port,
        }
    }

    /// 修改設定並存檔；失敗時不套用
    pub fn update<R>(&self, f: impl FnOnce(&mut Config) -> Result<R, ApiErr>) -> Result<R, ApiErr> {
        let mut cfg = self.cfg.write().unwrap();
        let mut next = cfg.clone();
        let r = f(&mut next)?;
        next.save().map_err(|e| ApiErr::internal(format!("無法儲存設定：{e}")))?;
        *cfg = next;
        drop(cfg);
        self.dav.lock().unwrap().clear();
        self.basic_cache.lock().unwrap().clear();
        Ok(r)
    }
}

#[derive(Debug)]
pub struct ApiErr(pub StatusCode, pub String);

impl ApiErr {
    pub fn bad(m: impl Into<String>) -> Self {
        ApiErr(StatusCode::BAD_REQUEST, m.into())
    }
    pub fn forbidden() -> Self {
        ApiErr(StatusCode::FORBIDDEN, "沒有權限".into())
    }
    pub fn unauthorized() -> Self {
        ApiErr(StatusCode::UNAUTHORIZED, "請先登入".into())
    }
    pub fn not_found() -> Self {
        ApiErr(StatusCode::NOT_FOUND, "找不到".into())
    }
    pub fn internal(m: impl Into<String>) -> Self {
        ApiErr(StatusCode::INTERNAL_SERVER_ERROR, m.into())
    }
}

impl From<std::io::Error> for ApiErr {
    fn from(e: std::io::Error) -> Self {
        use std::io::ErrorKind::*;
        match e.kind() {
            NotFound => ApiErr::not_found(),
            PermissionDenied => ApiErr(StatusCode::FORBIDDEN, "系統拒絕存取（權限不足）".into()),
            AlreadyExists => ApiErr(StatusCode::CONFLICT, "名稱已存在".into()),
            _ => ApiErr::internal(e.to_string()),
        }
    }
}

impl IntoResponse for ApiErr {
    fn into_response(self) -> Response {
        (self.0, Json(serde_json::json!({ "error": self.1 }))).into_response()
    }
}

/// 檢查單一檔名是否安全（不能含路徑分隔、保留字元）
pub fn valid_name(n: &str) -> bool {
    !n.is_empty()
        && n != "."
        && n != ".."
        && n.len() <= 255
        && !n.chars().any(|c| c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        && !n.ends_with(' ')
        && !n.ends_with('.')
}

pub struct Resolved {
    pub share: Share,
    pub path: PathBuf,
    /// 分享內的相對路徑（"" 表示分享根目錄）
    pub rel: Vec<String>,
}

/// 虛擬路徑 "/分享名/子資料夾/檔案" → 實際路徑
pub fn resolve(cfg: &Config, who: &Ident, vpath: &str) -> Result<Resolved, ApiErr> {
    let mut parts = vpath.split('/').filter(|s| !s.is_empty());
    let share_name = parts.next().ok_or_else(|| ApiErr::bad("缺少分享名稱"))?;
    let share = cfg.share(share_name).ok_or_else(ApiErr::not_found)?;
    if !who.can_see(share) {
        return Err(if who.signed_in() { ApiErr::forbidden() } else { ApiErr::unauthorized() });
    }
    let mut rel = Vec::new();
    let mut path = share.path.clone();
    for p in parts {
        if !valid_name(p) {
            return Err(ApiErr::bad(format!("不合法的名稱：{p}")));
        }
        // 再次確認不是特殊元件（例如 Windows 的 C: 前綴）
        if !matches!(Path::new(p).components().next(), Some(Component::Normal(_))) {
            return Err(ApiErr::bad("不合法的路徑"));
        }
        path.push(p);
        rel.push(p.to_string());
    }
    ensure_inside(&share.path, &path)?;
    Ok(Resolved { share: share.clone(), path, rel })
}

/// WebDAV 用：只擋 . / .. 與控制字元（允許 macOS 合法但 Windows 不合法的檔名），
/// 並確認符號連結沒有跳出分享資料夾。rel 是分享內的相對路徑（已解碼）。
pub fn check_dav_path(root: &Path, rel: &str) -> Result<(), ApiErr> {
    let mut p = root.to_path_buf();
    for seg in rel.split('/').filter(|s| !s.is_empty()) {
        if seg == "." || seg == ".." || seg.contains('\\') || seg.chars().any(|c| c.is_control()) {
            return Err(ApiErr::bad("不合法的路徑"));
        }
        p.push(seg);
    }
    ensure_inside(root, &p)
}

/// 符號連結不可指到分享資料夾外面
fn ensure_inside(root: &Path, p: &Path) -> Result<(), ApiErr> {
    let root = std::fs::canonicalize(root).map_err(|_| ApiErr::not_found())?;
    let mut probe = p.to_path_buf();
    loop {
        match std::fs::canonicalize(&probe) {
            Ok(c) => {
                return if c.starts_with(&root) { Ok(()) } else { Err(ApiErr::forbidden()) };
            }
            Err(_) => {
                if !probe.pop() {
                    return Err(ApiErr::not_found());
                }
            }
        }
    }
}

pub fn is_system_file(name: &str) -> bool {
    name == ".DS_Store"
        || name.starts_with("._")
        || name.eq_ignore_ascii_case("Thumbs.db")
        || name.eq_ignore_ascii_case("desktop.ini")
        || name.ends_with(".hdpart")
}
