//! 網頁介面用的 JSON API 與檔案下載。

use crate::auth::{self, Ident};
use crate::config::Role;
use crate::state::{ApiErr, AppState, is_system_file, resolve, valid_name};
use axum::Json;
use axum::body::Body;
use axum::extract::{ConnectInfo, FromRequestParts, Query, Request, State};
use axum::http::{HeaderValue, StatusCode, header, request::Parts};
use axum::response::{IntoResponse, Response};
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};
use tower::ServiceExt;

pub type St = State<Arc<AppState>>;

/// 每個 handler 都能直接拿到「請求者身分」
pub struct Who(pub Ident);

impl FromRequestParts<Arc<AppState>> for Who {
    type Rejection = ApiErr;
    async fn from_request_parts(parts: &mut Parts, state: &Arc<AppState>) -> Result<Self, ApiErr> {
        let peer = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|c| c.0)
            .unwrap_or_else(|| SocketAddr::from(([0, 0, 0, 0], 0)));
        Ok(Who(auth::identify(state, &parts.headers, peer)))
    }
}

type R<T = Json<Value>> = Result<T, ApiErr>;

fn need_admin(w: &Ident) -> Result<(), ApiErr> {
    if w.is_admin() {
        Ok(())
    } else if w.signed_in() {
        Err(ApiErr::forbidden())
    } else {
        Err(ApiErr::unauthorized())
    }
}

fn need_local(w: &Ident) -> Result<(), ApiErr> {
    if w.local && w.is_admin() { Ok(()) } else { Err(ApiErr::forbidden()) }
}

// ───────── 身分 ─────────

pub async fn me(State(st): St, Who(w): Who) -> Json<Value> {
    let cfg = st.cfg.read().unwrap();
    Json(json!({
        "name": w.name,
        "role": w.role,
        "guest": w.guest,
        "signed_in": w.signed_in(),
        "admin": w.is_admin(),
        "local": w.local,
        "can_upload": w.can_upload(),
        "can_write": w.can_write(),
        "has_users": !cfg.users.is_empty(),
        "guest_enabled": cfg.guest.enabled,
        "server_name": cfg.name,
        "os": std::env::consts::OS,
        "version": env!("CARGO_PKG_VERSION"),
        "developer": crate::DEVELOPER,
    }))
}

#[derive(Deserialize)]
pub struct Login {
    name: String,
    pass: String,
}

pub async fn login(State(st): St, Json(b): Json<Login>) -> R<Response> {
    let st2 = st.clone();
    // 雜湊比較耗 CPU，放到 blocking 執行緒
    let res = tokio::task::spawn_blocking(move || {
        let cfg = st2.cfg.read().unwrap();
        let u = cfg.user(&b.name)?;
        auth::verify(u, &b.pass).then(|| (auth::make_token(&cfg, u), u.clone()))
    })
    .await
    .map_err(|e| ApiErr::internal(e.to_string()))?;
    match res {
        Some((tok, u)) => {
            let mut r = Json(json!({ "ok": true, "name": u.name, "role": u.role })).into_response();
            r.headers_mut().insert(header::SET_COOKIE, HeaderValue::from_str(&auth::session_cookie(&tok)).unwrap());
            Ok(r)
        }
        None => {
            tokio::time::sleep(Duration::from_millis(700)).await; // 降低暴力猜測速度
            Err(ApiErr(StatusCode::UNAUTHORIZED, "帳號或密碼錯誤".into()))
        }
    }
}

pub async fn logout() -> Response {
    let mut r = Json(json!({ "ok": true })).into_response();
    r.headers_mut().insert(header::SET_COOKIE, HeaderValue::from_str(&auth::clear_cookie()).unwrap());
    r
}

// ───────── 瀏覽 ─────────

pub async fn shares(State(st): St, Who(w): Who) -> R {
    let cfg = st.cfg.read().unwrap();
    if !w.signed_in() && !w.guest {
        return Err(ApiErr::unauthorized());
    }
    let list: Vec<Value> = cfg
        .shares
        .iter()
        .filter(|s| w.can_see(s))
        .map(|s| json!({ "name": s.name, "guest": s.guest, "ok": s.path.is_dir() }))
        .collect();
    Ok(Json(json!({ "shares": list })))
}

#[derive(Deserialize)]
pub struct PathQ {
    path: String,
}

pub async fn list(State(st): St, Who(w): Who, Query(q): Query<PathQ>) -> R {
    let (r, hide) = {
        let cfg = st.cfg.read().unwrap();
        (resolve(&cfg, &w, &q.path)?, cfg.hide_system_files)
    };
    let dir = r.path.clone();
    let root = std::fs::canonicalize(&r.share.path)?;
    let entries = tokio::task::spawn_blocking(move || -> std::io::Result<Vec<Value>> {
        let mut out = Vec::new();
        for e in std::fs::read_dir(&dir)? {
            let Ok(e) = e else { continue };
            let name = e.file_name().to_string_lossy().into_owned();
            if hide && is_system_file(&name) {
                continue;
            }
            // 跟隨符號連結取得真實資訊；壞掉的、或指到分享外面的連結就略過
            if e.file_type().is_ok_and(|t| t.is_symlink())
                && !std::fs::canonicalize(e.path()).is_ok_and(|c| c.starts_with(&root))
            {
                continue;
            }
            let Ok(md) = std::fs::metadata(e.path()) else { continue };
            let mtime = md
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs());
            out.push(json!({ "name": name, "dir": md.is_dir(), "size": md.len(), "mtime": mtime }));
        }
        Ok(out)
    })
    .await
    .map_err(|e| ApiErr::internal(e.to_string()))??;
    Ok(Json(json!({
        "path": q.path,
        "entries": entries,
        "can_upload": w.can_upload(),
        "can_write": w.can_write(),
    })))
}

/// GET /f/分享/路徑 — 支援 Range（影片可拖時間軸）、快取驗證
pub async fn download(State(st): St, Who(w): Who, req: Request) -> R<Response> {
    let raw = req.uri().path().trim_start_matches("/f");
    let vpath = percent_encoding::percent_decode_str(raw).decode_utf8_lossy().into_owned();
    let as_attachment = req.uri().query().is_some_and(|q| q.split('&').any(|kv| kv == "dl=1"));
    let r = {
        let cfg = st.cfg.read().unwrap();
        resolve(&cfg, &w, &vpath)?
    };
    if !r.path.is_file() {
        return Err(ApiErr::not_found());
    }
    // 先試著打開：讀不到時（權限、macOS 隱私權）明確告訴使用者，而不是回「找不到」
    if let Err(e) = std::fs::File::open(&r.path) {
        return Err(e.into());
    }
    let fname = r.rel.last().cloned().unwrap_or_default();
    let mut resp = tower_http::services::ServeFile::new(&r.path)
        .oneshot(req)
        .await
        .unwrap_or_else(|e| match e {})
        .map(|b| with_activity(Body::new(b), st.activity()));
    let h = resp.headers_mut();
    // 使用者上傳的 HTML 不可在本站以同源身分執行腳本
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("sandbox"));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    let enc = percent_encoding::utf8_percent_encode(&fname, percent_encoding::NON_ALPHANUMERIC);
    let disp = format!(
        "{}; filename*=UTF-8''{enc}",
        if as_attachment { "attachment" } else { "inline" }
    );
    if let Ok(v) = HeaderValue::from_str(&disp) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    Ok(resp)
}

/// 回應本體傳完（或連線中斷）之前都算「傳輸中」
pub fn with_activity(body: Body, guard: crate::state::Activity) -> Body {
    Body::from_stream(body.into_data_stream().map(move |c| {
        let _keep = &guard;
        c
    }))
}

// ───────── 修改 ─────────

#[derive(Deserialize)]
pub struct MkdirB {
    path: String,
    name: String,
}

pub async fn mkdir(State(st): St, Who(w): Who, Json(b): Json<MkdirB>) -> R {
    if !w.can_upload() {
        return Err(ApiErr::forbidden());
    }
    if !valid_name(&b.name) {
        return Err(ApiErr::bad("名稱不合法"));
    }
    let r = {
        let cfg = st.cfg.read().unwrap();
        resolve(&cfg, &w, &format!("{}/{}", b.path, b.name))?
    };
    tokio::fs::create_dir(&r.path).await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct DeleteB {
    paths: Vec<String>,
}

pub async fn delete(State(st): St, Who(w): Who, Json(b): Json<DeleteB>) -> R {
    if !w.can_write() {
        return Err(ApiErr::forbidden());
    }
    let targets = {
        let cfg = st.cfg.read().unwrap();
        b.paths.iter().map(|p| resolve(&cfg, &w, p)).collect::<Result<Vec<_>, _>>()?
    };
    let mut n = 0;
    for r in targets {
        if r.rel.is_empty() {
            return Err(ApiErr::bad("不能刪除分享根目錄"));
        }
        let md = tokio::fs::symlink_metadata(&r.path).await?;
        if md.is_dir() {
            tokio::fs::remove_dir_all(&r.path).await?;
        } else {
            tokio::fs::remove_file(&r.path).await?;
        }
        n += 1;
    }
    Ok(Json(json!({ "ok": true, "deleted": n })))
}

#[derive(Deserialize)]
pub struct RenameB {
    path: String,
    name: String,
}

pub async fn rename(State(st): St, Who(w): Who, Json(b): Json<RenameB>) -> R {
    if !w.can_write() {
        return Err(ApiErr::forbidden());
    }
    if !valid_name(&b.name) {
        return Err(ApiErr::bad("名稱不合法"));
    }
    let r = {
        let cfg = st.cfg.read().unwrap();
        resolve(&cfg, &w, &b.path)?
    };
    if r.rel.is_empty() {
        return Err(ApiErr::bad("分享根目錄請到設定改名"));
    }
    let dest = r.path.with_file_name(&b.name);
    // 只改大小寫時允許（macOS/Windows 不分大小寫）
    let case_only = dest.to_string_lossy().to_lowercase() == r.path.to_string_lossy().to_lowercase();
    if dest.exists() && !case_only {
        return Err(ApiErr(StatusCode::CONFLICT, "已有同名檔案".into()));
    }
    tokio::fs::rename(&r.path, &dest).await?;
    Ok(Json(json!({ "ok": true })))
}

// ───────── 連線資訊 ─────────

pub async fn info(State(st): St, Who(w): Who) -> R {
    if !w.signed_in() && !w.guest {
        return Err(ApiErr::unauthorized());
    }
    let (name, port, prefer_mdns) = {
        let c = st.cfg.read().unwrap();
        (c.name.clone(), st.port, c.prefer_mdns)
    };
    let nics = tokio::task::spawn_blocking(crate::net::lan_nics).await.unwrap_or_default();
    let urls: Vec<String> = nics.iter().map(|n| format!("http://{}:{port}", n.ip)).collect();
    let mdns = format!("http://{}.local:{port}", crate::net::mdns_host(&name));
    // MAC 只給管理員看（設定路由器用）
    let nic_list: Vec<Value> = nics
        .iter()
        .map(|n| {
            json!({
                "name": n.name, "kind": n.kind, "ip": n.ip, "url": format!("http://{}:{port}", n.ip),
                "default_route": n.default_route,
                "mac": if w.is_admin() { n.mac.clone() } else { None },
                "private_mac": n.private_mac,
            })
        })
        .collect();
    let primary = if prefer_mdns { mdns.clone() } else { urls.first().cloned().unwrap_or_else(|| mdns.clone()) };
    Ok(Json(json!({
        "name": name,
        "port": port,
        "urls": urls,
        "nics": nic_list,
        "mdns": mdns,
        "prefer_mdns": prefer_mdns,
        "primary": primary,
        "wifi": crate::net::wifi_name(),
        "os": std::env::consts::OS,
    })))
}

#[derive(Deserialize)]
pub struct QrQ {
    text: String,
}

pub async fn qr(Query(q): Query<QrQ>) -> R<Response> {
    if q.text.len() > 512 {
        return Err(ApiErr::bad("太長"));
    }
    let code = qrcode::QrCode::new(q.text.as_bytes()).map_err(|e| ApiErr::bad(e.to_string()))?;
    let svg = code
        .render::<qrcode::render::svg::Color>()
        .min_dimensions(240, 240)
        .quiet_zone(true)
        .dark_color(qrcode::render::svg::Color("#000"))
        .light_color(qrcode::render::svg::Color("#fff"))
        .build();
    Ok(([(header::CONTENT_TYPE, "image/svg+xml"), (header::CACHE_CONTROL, "max-age=3600")], svg).into_response())
}

/// Windows 預設不允許 http 的 WebDAV 密碼登入、且單檔上限 50MB；這個 .reg 一鍵修正
pub async fn windows_reg() -> Response {
    let reg = "Windows Registry Editor Version 5.00\r\n\r\n\
[HKEY_LOCAL_MACHINE\\SYSTEM\\CurrentControlSet\\Services\\WebClient\\Parameters]\r\n\
\"BasicAuthLevel\"=dword:00000002\r\n\
\"FileSizeLimitInBytes\"=dword:ffffffff\r\n";
    (
        [
            (header::CONTENT_TYPE, "application/octet-stream"),
            (header::CONTENT_DISPOSITION, "attachment; filename=\"HomeDrop-Windows-WebDAV.reg\""),
        ],
        reg,
    )
        .into_response()
}

// ───────── 管理 ─────────

pub async fn admin_get(State(st): St, Who(w): Who) -> R {
    need_admin(&w)?;
    let c = st.cfg.read().unwrap();
    Ok(Json(json!({
        "users": c.users.iter().map(|u| json!({ "name": u.name, "role": u.role })).collect::<Vec<_>>(),
        "shares": c.shares.iter().map(|s| json!({
            "name": s.name, "path": s.path, "guest": s.guest, "ok": s.path.is_dir()
        })).collect::<Vec<_>>(),
        "guest": c.guest,
        "local_admin": c.local_admin,
        "hide_system_files": c.hide_system_files,
        "prevent_sleep": c.prevent_sleep,
        "transferring": crate::awake::is_holding(&st),
        "name": c.name,
        "port": c.port,
        "autostart": crate::autostart::is_enabled(),
        "config_path": crate::config::config_path(),
    })))
}

#[derive(Deserialize)]
pub struct UserB {
    name: String,
    pass: Option<String>,
    role: Role,
}

pub async fn admin_user(State(st): St, Who(w): Who, Json(b): Json<UserB>) -> R {
    need_admin(&w)?;
    if !auth::valid_username(&b.name) {
        return Err(ApiErr::bad("帳號名稱不合法"));
    }
    let pass = b.pass.filter(|p| !p.is_empty());
    if pass.as_ref().is_some_and(|p| p.chars().count() < 4) {
        return Err(ApiErr::bad("密碼至少 4 個字"));
    }
    let new_user = pass.as_ref().map(|p| auth::new_user(&b.name, p, b.role));
    st.update(|c| {
        if let Some(u) = c.users.iter_mut().find(|u| u.name == b.name) {
            u.role = b.role;
            if let Some(nu) = new_user {
                u.hash = nu.hash;
                u.salt = nu.salt;
                u.ver += 1;
            }
        } else {
            let nu = new_user.ok_or_else(|| ApiErr::bad("新帳號需要密碼"))?;
            c.users.push(nu);
        }
        Ok(())
    })?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct NameB {
    name: String,
}

pub async fn admin_user_delete(State(st): St, Who(w): Who, Json(b): Json<NameB>) -> R {
    need_admin(&w)?;
    st.update(|c| {
        c.users.retain(|u| u.name != b.name);
        if !c.local_admin && !c.users.iter().any(|u| u.role == Role::Admin) {
            return Err(ApiErr::bad("至少要保留一個管理員（或先開啟「本機免登入」）"));
        }
        Ok(())
    })?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct ShareB {
    name: String,
    path: PathBuf,
    #[serde(default = "t")]
    guest: bool,
    old_name: Option<String>,
}
fn t() -> bool {
    true
}

pub async fn admin_share(State(st): St, Who(w): Who, Json(b): Json<ShareB>) -> R {
    need_admin(&w)?;
    if !valid_name(&b.name) {
        return Err(ApiErr::bad("分享名稱不合法"));
    }
    if !b.path.is_absolute() || !b.path.is_dir() {
        return Err(ApiErr::bad("資料夾不存在（請用完整路徑）"));
    }
    st.update(|c| {
        let key = b.old_name.clone().unwrap_or_else(|| b.name.clone());
        if c.shares.iter().any(|s| s.name == b.name && s.name != key) {
            return Err(ApiErr(StatusCode::CONFLICT, "分享名稱重複".into()));
        }
        let share = crate::config::Share { name: b.name.clone(), path: b.path.clone(), guest: b.guest };
        if let Some(s) = c.shares.iter_mut().find(|s| s.name == key) {
            *s = share;
        } else {
            c.shares.push(share);
        }
        Ok(())
    })?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn admin_share_delete(State(st): St, Who(w): Who, Json(b): Json<NameB>) -> R {
    need_admin(&w)?;
    st.update(|c| {
        c.shares.retain(|s| s.name != b.name);
        Ok(())
    })?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct SettingsB {
    guest_enabled: Option<bool>,
    guest_upload: Option<bool>,
    local_admin: Option<bool>,
    hide_system_files: Option<bool>,
    prevent_sleep: Option<bool>,
    prefer_mdns: Option<bool>,
    name: Option<String>,
    port: Option<u16>,
}

pub async fn admin_settings(State(st): St, Who(w): Who, Json(b): Json<SettingsB>) -> R {
    need_admin(&w)?;
    // 關掉「本機免登入」前，必須已有可登入的管理員，避免把自己鎖在外面
    if b.local_admin == Some(false) {
        let has_admin = st.cfg.read().unwrap().users.iter().any(|u| u.role == Role::Admin);
        if !has_admin {
            return Err(ApiErr::bad("請先建立一個管理員帳號"));
        }
    }
    st.update(|c| {
        if let Some(v) = b.guest_enabled {
            c.guest.enabled = v;
        }
        if let Some(v) = b.guest_upload {
            c.guest.upload = v;
        }
        if let Some(v) = b.local_admin {
            c.local_admin = v;
        }
        if let Some(v) = b.hide_system_files {
            c.hide_system_files = v;
        }
        if let Some(v) = b.prevent_sleep {
            c.prevent_sleep = v;
        }
        if let Some(v) = b.prefer_mdns {
            c.prefer_mdns = v;
        }
        if let Some(v) = &b.name {
            let v = v.trim();
            if v.is_empty() || v.len() > 40 {
                return Err(ApiErr::bad("名稱不合法"));
            }
            c.name = v.to_string();
        }
        if let Some(p) = b.port {
            if p < 1024 {
                return Err(ApiErr::bad("請用 1024 以上的連接埠"));
            }
            c.port = p;
        }
        Ok(())
    })?;
    Ok(Json(json!({ "ok": true, "restart_needed": b.port.is_some() || b.name.is_some() })))
}

#[derive(Deserialize)]
pub struct EnabledB {
    enabled: bool,
}

pub async fn admin_autostart(Who(w): Who, Json(b): Json<EnabledB>) -> R {
    need_local(&w)?;
    crate::autostart::set(b.enabled).map_err(|e| ApiErr::internal(format!("設定失敗：{e}")))?;
    Ok(Json(json!({ "ok": true, "enabled": crate::autostart::is_enabled() })))
}

// ───────── 只有在伺服器那台電腦上能用 ─────────

/// 視窗按 ⌘Q：結束整個 HomeDrop
pub async fn quit(Who(w): Who) -> R {
    need_local(&w)?;
    tokio::spawn(async {
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        std::process::exit(0);
    });
    Ok(Json(json!({ "ok": true })))
}

/// 再次點開 App 時，叫出已在執行的視窗
pub async fn show_window(State(st): St, Who(w): Who) -> R {
    if !w.local {
        return Err(ApiErr::forbidden());
    }
    let shown = st.ui.lock().unwrap().as_ref().map(|f| f()).is_some();
    Ok(Json(json!({ "shown": shown })))
}

pub async fn pick_folder(Who(w): Who) -> R {
    need_local(&w)?;
    let p = tokio::task::spawn_blocking(crate::desktop::pick_folder)
        .await
        .map_err(|e| ApiErr::internal(e.to_string()))?;
    Ok(Json(json!({ "path": p })))
}

#[derive(Deserialize)]
pub struct PathB {
    path: String,
}

pub async fn reveal(State(st): St, Who(w): Who, Json(b): Json<PathB>) -> R {
    need_local(&w)?;
    let r = {
        let cfg = st.cfg.read().unwrap();
        resolve(&cfg, &w, &b.path)?
    };
    crate::desktop::reveal(&r.path);
    Ok(Json(json!({ "ok": true })))
}

pub async fn airdrop(State(st): St, Who(w): Who, Json(b): Json<DeleteB>) -> R {
    need_local(&w)?;
    let files = {
        let cfg = st.cfg.read().unwrap();
        b.paths.iter().map(|p| resolve(&cfg, &w, p).map(|r| r.path)).collect::<Result<Vec<_>, _>>()?
    };
    crate::desktop::airdrop(&files).map_err(ApiErr::bad)?;
    Ok(Json(json!({ "ok": true })))
}
