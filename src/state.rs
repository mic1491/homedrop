//! 共用狀態、錯誤型別、安全的路徑解析（防止 ../ 與符號連結跳出分享資料夾）。

use crate::auth::Ident;
use crate::config::{Config, Share};
use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::SystemTime;
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, RwLock};

pub struct AppState {
    pub cfg: RwLock<Config>,
    pub cloud: Mutex<crate::cloud::Cloud>,
    /// 每個分享一個 WebDAV handler（內含鎖定表，要跨請求保留）
    pub dav: Mutex<HashMap<String, dav_server::DavHandler>>,
    /// Basic Auth 驗證結果快取：key → (使用者, gen)
    pub basic_cache: Mutex<HashMap<String, (String, u32)>>,
    pub port: u16,
    /// 進行中的傳輸數（用來決定要不要防止電腦睡眠）
    pub active: Arc<AtomicUsize>,
    /// 續傳暫存檔 → 最後寫入時間（會存到 uploads.json，重開後仍能清理）
    pub parts: Mutex<HashMap<PathBuf, SystemTime>>,
    /// 正在寫入中的暫存檔
    pub parts_busy: Mutex<HashSet<PathBuf>>,
    /// 批次上傳：批次 id → (建立時間, 原始名稱 → 最終檔名)，讓重送時不重複存檔
    pub batches: Mutex<HashMap<String, (std::time::Instant, HashMap<String, String>)>>,
    /// ZIP 下載工作
    pub zip_jobs: Mutex<HashMap<String, crate::zip::ZipJob>>,
    /// 打包後存到「下載」或上傳 Drive 的工作
    pub sends: Mutex<HashMap<String, Arc<crate::send::SendJob>>>,
    /// HTTPS 伺服器（開著時才有）
    pub https_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
    /// 路由（開啟 HTTPS 時要用同一份）
    pub app: std::sync::OnceLock<axum::Router>,
    /// 照片拍攝日期與雜湊的快取
    pub media: crate::media::Index,
    /// 相簿時間軸快取
    pub timeline: Mutex<HashMap<PathBuf, (std::time::Instant, Arc<Vec<crate::photos::Item>>)>>,
    /// 連線管理與活動紀錄
    pub monitor: crate::monitor::Monitor,
    /// 有視窗時：叫出視窗的函式（由 GUI 設定）
    pub ui: Mutex<Option<Box<dyn Fn() + Send>>>,
    /// 有桌面時：依設定打開或收起小雲朵（由 GUI 設定）
    pub ui_puff: Mutex<Option<Box<dyn Fn() + Send>>>,
}

/// 傳輸進行中的標記；drop 時自動減一
pub struct Activity(Arc<AtomicUsize>);
impl Drop for Activity {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

impl AppState {
    pub fn new(cfg: Config) -> Self {
        let port = cfg.port;
        AppState {
            cfg: RwLock::new(cfg),
            cloud: Mutex::new(crate::cloud::Cloud::default()),
            dav: Mutex::new(HashMap::new()),
            basic_cache: Mutex::new(HashMap::new()),
            port,
            active: Arc::new(AtomicUsize::new(0)),
            parts: Mutex::new(crate::upload::load_registry()),
            parts_busy: Mutex::new(HashSet::new()),
            batches: Mutex::new(HashMap::new()),
            zip_jobs: Mutex::new(HashMap::new()),
            sends: Mutex::new(HashMap::new()),
            ui: Mutex::new(None),
            ui_puff: Mutex::new(None),
            monitor: Default::default(),
            media: crate::media::Index::load(),
            timeline: Mutex::new(HashMap::new()),
            https_task: Mutex::new(None),
            app: std::sync::OnceLock::new(),
        }
    }

    pub fn activity(&self) -> Activity {
        self.active.fetch_add(1, Ordering::Relaxed);
        Activity(self.active.clone())
    }

    pub fn track_part(&self, p: &Path) {
        let mut m = self.parts.lock().unwrap();
        if m.insert(p.to_path_buf(), SystemTime::now()).is_none() {
            crate::upload::save_registry(&m);
        }
    }

    pub fn untrack_part(&self, p: &Path) {
        let mut m = self.parts.lock().unwrap();
        if m.remove(p).is_some() {
            crate::upload::save_registry(&m);
        }
    }

    /// 修改設定並存檔；失敗時不套用
    pub fn update<R>(&self, f: impl FnOnce(&mut Config) -> Result<R, ApiErr>) -> Result<R, ApiErr> {
        let mut cfg = self.cfg.write().unwrap();
        let mut next = cfg.clone();
        let r = f(&mut next)?;
        crate::iso::sync_access(&mut next);
        next.save().map_err(|e| ApiErr::internal(format!("無法儲存設定：{e}")))?;
        *cfg = next;
        drop(cfg);
        self.dav.lock().unwrap().clear();
        self.basic_cache.lock().unwrap().clear();
        Ok(r)
    }
}

/// 電腦拒絕 HomeDrop 讀取時，告訴使用者怎麼修
pub fn permission_hint() -> String {
    if cfg!(target_os = "macos") {
        "電腦拒絕 HomeDrop 讀取這個檔案。請在伺服器那台 Mac 打開「系統設定 → 隱私權與安全性 → 完整磁碟取用權」，把 HomeDrop 打開（分享桌面、文件、下載或外接硬碟的資料夾時需要），再重新開啟 HomeDrop。如果還是不行，檔案本身可能只允許其他帳號讀取：在 Finder 對檔案按「取得資訊」調整權限。"
            .into()
    } else if cfg!(windows) {
        "Windows 拒絕 HomeDrop 讀取這個檔案（權限不足，或檔案正被其他程式鎖住）。請確認檔案沒有被其他程式開啟，或在檔案「內容 → 安全性」給目前的使用者讀取權限。"
            .into()
    } else {
        "系統拒絕 HomeDrop 讀取這個檔案（權限不足）。".into()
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
        // 同時開的檔案 / 連線太多（EMFILE / ENFILE）：請用戶端稍後重試
        #[cfg(unix)]
        if matches!(e.raw_os_error(), Some(libc::EMFILE) | Some(libc::ENFILE)) {
            return ApiErr(StatusCode::SERVICE_UNAVAILABLE, "伺服器忙碌，請稍後再試".into());
        }
        match e.kind() {
            NotFound => ApiErr::not_found(),
            PermissionDenied => ApiErr(StatusCode::FORBIDDEN, permission_hint()),
            ReadOnlyFilesystem => ApiErr(StatusCode::FORBIDDEN, "這裡是唯讀的，不能修改".into()),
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
        if rel.is_empty() && p == crate::trash::DIR {
            return Err(ApiErr::forbidden()); // 垃圾桶只能從管理頁面操作
        }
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

/// 要寫入時用：打開中的 ISO 一律唯讀
pub fn resolve_rw(cfg: &Config, who: &Ident, vpath: &str) -> Result<Resolved, ApiErr> {
    let r = resolve(cfg, who, vpath)?;
    if cfg.is_iso(&r.share.name) {
        return Err(ApiErr(StatusCode::FORBIDDEN, "這裡是唯讀的，不能修改".into()));
    }
    Ok(r)
}

/// WebDAV 用：只擋 . / .. 與控制字元（允許 macOS 合法但 Windows 不合法的檔名），
/// 並確認符號連結沒有跳出分享資料夾。rel 是分享內的相對路徑（已解碼）。
pub fn check_dav_path(root: &Path, rel: &str) -> Result<(), ApiErr> {
    let mut p = root.to_path_buf();
 for seg in rel.split('/').filter(|s| !s.is_empty()) {
        if seg == crate::trash::DIR {
            return Err(ApiErr::forbidden());
        }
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
        || name.starts_with(crate::puff::STAGE)
        || name == crate::trash::DIR
}

/// Canonical paths, plus filesystem identity on Unix for case-insensitive volumes.
pub fn paths_overlap(a:&Path,b:&Path)->bool {
    if a.starts_with(b)||b.starts_with(a){return true;}
    #[cfg(unix)] {
        use std::os::unix::fs::MetadataExt;
        let same=|x:&Path,y:&Path|match (x.metadata(),y.metadata()){
             (Ok(x),Ok(y))=>x.dev()==y.dev()&&x.ino()==y.ino(), _=>false};
        if a.ancestors().any(|p|same(p,b))||b.ancestors().any(|p|same(p,a)){return true;}
    }
    false
}
