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
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};
use tokio::io::AsyncWriteExt;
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
    let fname = r.rel.last().cloned().unwrap_or_default();
    let mut resp = tower_http::services::ServeFile::new(&r.path)
        .oneshot(req)
        .await
        .unwrap_or_else(|e| match e {})
        .map(Body::new);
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

// ───────── 修改 ─────────

#[derive(Deserialize)]
pub struct UploadQ {
    /// 目標資料夾（虛擬路徑）
    path: String,
    /// 檔名，可含子資料夾（拖拉整個資料夾時）："照片/2024/a.jpg"
    name: String,
    #[serde(default)]
    overwrite: bool,
    /// 原始修改時間（毫秒）
    mtime: Option<u64>,
}

pub async fn upload(State(st): St, Who(w): Who, Query(q): Query<UploadQ>, body: Body) -> R {
    if !w.can_upload() {
        return Err(if w.signed_in() || w.guest { ApiErr::forbidden() } else { ApiErr::unauthorized() });
    }
    let parts: Vec<&str> = q.name.split('/').filter(|s| !s.is_empty()).collect();
    if parts.is_empty() || !parts.iter().all(|p| valid_name(p)) {
        return Err(ApiErr::bad("檔名不合法"));
    }
    let full = format!("{}/{}", q.path.trim_end_matches('/'), parts.join("/"));
    let r = {
        let cfg = st.cfg.read().unwrap();
        resolve(&cfg, &w, &full)?
    };
    if r.rel.is_empty() {
        return Err(ApiErr::bad("不能覆蓋分享根目錄"));
    }
    let parent = r.path.parent().unwrap().to_path_buf();
    tokio::fs::create_dir_all(&parent).await?;

    let mut target = r.path.clone();
    if tokio::fs::try_exists(&target).await.unwrap_or(false) {
        if target.is_dir() {
            return Err(ApiErr(StatusCode::CONFLICT, "已有同名資料夾".into()));
        }
        if !(q.overwrite && w.can_write()) {
            target = unique_name(&target);
        }
    }
    let tmp = parent.join(format!(".{}.{}.hdpart", parts.last().unwrap(), crate::config::random_hex(4)));

    let res = async {
        let file = tokio::fs::File::create(&tmp).await?;
        let mut out = tokio::io::BufWriter::with_capacity(512 * 1024, file);
        let mut stream = body.into_data_stream();
        let mut total: u64 = 0;
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| std::io::Error::other(format!("上傳中斷：{e}")))?;
            total += chunk.len() as u64;
            out.write_all(&chunk).await?;
        }
        out.flush().await?;
        let f = out.into_inner();
        f.sync_all().await?;
        if let Some(ms) = q.mtime {
            let f = f.into_std().await;
            let _ = f.set_modified(UNIX_EPOCH + Duration::from_millis(ms));
        }
        tokio::fs::rename(&tmp, &target).await?;
        Ok::<u64, std::io::Error>(total)
    }
    .await;
    match res {
        Ok(size) => Ok(Json(json!({
            "ok": true,
            "name": target.file_name().unwrap().to_string_lossy(),
            "size": size,
        }))),
        Err(e) => {
            let _ = tokio::fs::remove_file(&tmp).await;
            Err(e.into())
        }
    }
}

/// a.jpg → a (2).jpg → a (3).jpg …
fn unique_name(p: &Path) -> PathBuf {
    let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = p.extension().map(|s| format!(".{}", s.to_string_lossy())).unwrap_or_default();
    for i in 2.. {
        let c = p.with_file_name(format!("{stem} ({i}){ext}"));
        if !c.exists() {
            return c;
        }
    }
    unreachable!()
}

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
    let (name, port) = {
        let c = st.cfg.read().unwrap();
        (c.name.clone(), st.port)
    };
    let ips = crate::net::lan_ips();
    let urls: Vec<String> = ips.iter().map(|ip| format!("http://{ip}:{port}")).collect();
    Ok(Json(json!({
        "name": name,
        "port": port,
        "urls": urls,
        "mdns": format!("http://{}.local:{port}", crate::net::mdns_host(&name)),
        "wifi": crate::net::wifi_name(),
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
