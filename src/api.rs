//! 網頁介面用的 JSON API 與檔案下載。

use crate::auth::{self, Ident};
use crate::config::Role;
use crate::state::{ApiErr, AppState, is_system_file, resolve, resolve_rw, valid_name};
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
        if let Some(w) = parts.extensions.get::<Ident>() {
            return Ok(Who(w.clone()));
        }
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

pub fn need_local(w: &Ident) -> Result<(), ApiErr> {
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
        "pro": crate::license::active(&cfg).is_some(),
        "version": env!("CARGO_PKG_VERSION"),
        "developer": crate::DEVELOPER,
    }))
}

#[derive(Deserialize)]
pub struct Login {
    name: String,
    pass: String,
}

pub async fn login(
    State(st): St,
    Who(w): Who,
    tls: Option<axum::Extension<crate::tls::Tls>>,
    Json(b): Json<Login>,
) -> R<Response> {
    let b_name = b.name.clone();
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
            st.monitor.log(&Ident { name: u.name.clone(), ..w.clone() }, "登入", "");
            let mut r = Json(json!({ "ok": true, "name": u.name, "role": u.role })).into_response();
            r.headers_mut().insert(header::SET_COOKIE, HeaderValue::from_str(&auth::session_cookie(&tok, tls.is_some())).unwrap());
            Ok(r)
        }
        None => {
            st.monitor.log(&w, "登入失敗", format!("帳號：{}", b_name));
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
        .map(|s| json!({ "name": s.name, "guest": s.guest, "private": s.private, "ok": s.path.is_dir() }))
        .chain(cfg.isos.iter().filter(|i| w.can_see(&i.share) && i.alive()).map(|i| json!({ "name": i.share.name, "guest": i.share.guest, "private": i.share.private, "ok": true, "iso": true })))
        .collect();
    Ok(Json(json!({ "shares": list })))
}

#[derive(Deserialize)]
pub struct PathQ {
    path: String,
}

pub async fn list(State(st): St, Who(w): Who, Query(q): Query<PathQ>) -> R {
    let (r, hide, iso) = {
        let cfg = st.cfg.read().unwrap();
        let r = resolve(&cfg, &w, &q.path)?;
        let iso = cfg.is_iso(&r.share.name);
        (r, cfg.hide_system_files, iso)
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
        "can_upload": w.can_upload() && !iso,
        "can_write": w.can_write() && !iso,
        "iso": iso,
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
    if as_attachment {
        st.monitor.log(&w, "下載", format!("/{}/{}", r.share.name, r.rel.join("/")));
    }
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
        resolve_rw(&cfg, &w, &format!("{}/{}", b.path, b.name))?
    };
    tokio::fs::create_dir(&r.path).await?;
    st.monitor.log(&w, "新增資料夾", format!("/{}/{}", r.share.name, r.rel.join("/")));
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
        b.paths.iter().map(|p| resolve_rw(&cfg, &w, p)).collect::<Result<Vec<_>, _>>()?
    };
    let mut n = 0;
    for r in targets {
        if r.rel.is_empty() {
            return Err(ApiErr::bad("不能刪除分享根目錄"));
        }
        tokio::fs::symlink_metadata(&r.path).await?;
        let (share, root, rel, path, by) = (r.share.name.clone(), r.share.path.clone(), r.rel.clone(), r.path.clone(), w.name.clone());
        tokio::task::spawn_blocking(move || crate::trash::move_to_trash(&share, &root, &rel, &path, &by))
            .await
            .map_err(|e| ApiErr::internal(e.to_string()))??;
        st.monitor.log(&w, "刪除", format!("/{}/{}（移到垃圾桶）", r.share.name, r.rel.join("/")));
        n += 1;
    }
    crate::photos::invalidate(&st);
    Ok(Json(json!({ "ok": true, "deleted": n, "trash": true })))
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
        resolve_rw(&cfg, &w, &b.path)?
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
    st.monitor.log(&w, "重新命名", format!("/{}/{} → {}", r.share.name, r.rel.join("/"), b.name));
    Ok(Json(json!({ "ok": true })))
}

// ───────── 連線資訊 ─────────

pub async fn info(State(st): St, Who(w): Who) -> R {
    if !w.signed_in() && !w.guest {
        return Err(ApiErr::unauthorized());
    }
    let (name, http_port, prefer_mdns, https, https_port) = {
        let c = st.cfg.read().unwrap();
        (c.name.clone(), st.port, c.prefer_mdns, c.https && st.https_task.lock().unwrap().is_some(), c.https_port())
    };
    let (scheme, port) = if https { ("https", https_port) } else { ("http", http_port) };
    let nics = tokio::task::spawn_blocking(crate::net::lan_nics).await.unwrap_or_default();
    let urls: Vec<String> = nics.iter().map(|n| format!("{scheme}://{}:{port}", n.ip)).collect();
    let mdns = format!("{scheme}://{}.local:{port}", crate::net::mdns_host(&name));
    let ca_url = nics.first().map(|n| format!("http://{}:{http_port}/ca", n.ip));
    // MAC 只給管理員看（設定路由器用）
    let nic_list: Vec<Value> = nics
        .iter()
        .map(|n| {
            json!({
                "name": n.name, "kind": n.kind, "ip": n.ip, "url": format!("{scheme}://{}:{port}", n.ip),
                "default_route": n.default_route,
                "mac": if w.is_admin() { n.mac.clone() } else { None },
                "private_mac": n.private_mac,
            })
        })
        .collect();
    let primary = if prefer_mdns { mdns.clone() } else { urls.first().cloned().unwrap_or_else(|| mdns.clone()) };
    // Tailscale 本身已經加密，所以一律用 http 的連接埠
    let ts = tokio::task::spawn_blocking(crate::net::tailscale).await.unwrap_or_default();
    let tailscale = json!({
        "installed": ts.installed,
        "ip": ts.ip,
        "url": ts.ip.map(|ip| format!("http://{ip}:{http_port}")),
        "dns_url": ts.dns.as_ref().map(|d| format!("http://{d}:{http_port}")),
    });
    Ok(Json(json!({
        "tailscale": tailscale,
        "name": name,
        "port": port,
        "urls": urls,
        "nics": nic_list,
        "mdns": mdns,
        "prefer_mdns": prefer_mdns,
        "primary": primary,
        "https": https,
        "ca_url": ca_url,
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
            "name": s.name, "path": s.path, "guest": s.guest, "private": s.private, "members": s.members, "ok": s.path.is_dir()
        })).collect::<Vec<_>>(),
        "guest": c.guest,
        "local_admin": c.local_admin,
        "hide_system_files": c.hide_system_files,
        "prevent_sleep": c.prevent_sleep,
        "always_awake": c.always_awake,
        "check_updates": c.check_updates,
        "update_mode": c.update_mode,
        "guest_max_devices": c.guest_max_devices,
        "guest_speed_mbps": c.guest_speed_mbps,
        "trash_days": c.trash_days,
        "https": c.https,
        "https_running": st.https_task.lock().unwrap().is_some(),
        "https_port": c.https_port(),
        "blocked": c.blocked,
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
    st.monitor.log(&w, "帳號", format!("新增 / 修改帳號「{}」", b.name));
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
        for s in &mut c.shares { s.members.retain(|n| n != &b.name); }
        if !c.local_admin && !c.users.iter().any(|u| u.role == Role::Admin) {
            return Err(ApiErr::bad("至少要保留一個管理員（或先開啟「本機免登入」）"));
        }
        Ok(())
    })?;
    st.monitor.log(&w, "帳號", format!("刪除帳號「{}」", b.name));
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct ShareB {
    name: String,
    path: PathBuf,
    #[serde(default = "t")]
    guest: bool,
    old_name: Option<String>,
    private: Option<bool>,
    members: Option<Vec<String>>,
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
        if c.shares.iter().any(|s| s.name == b.name && s.name != key) || c.isos.iter().any(|i| i.share.name == b.name) {
            return Err(ApiErr(StatusCode::CONFLICT, "分享名稱重複".into()));
        }
        let old = c.shares.iter().find(|s| s.name == key);
        let private = b.private.unwrap_or_else(|| old.is_some_and(|s|s.private));
        let mut members = b.members.clone().or_else(||old.map(|s|s.members.clone())).unwrap_or_default();
        members.sort(); members.dedup();
        if members.iter().any(|n| !c.users.iter().any(|u| &u.name==n)) {return Err(ApiErr::bad("找不到指定家庭帳號"));}
        let canonical=b.path.canonicalize()?;
        for other in c.shares.iter().filter(|s|s.name!=key && (private||s.private)) {
            // Fail closed when an existing share is unavailable: overlap cannot be verified.
            let target=other.path.canonicalize().map_err(|_|ApiErr::bad("請先確認其他分享磁碟已連接，再設定私人空間"))?;
            if crate::state::paths_overlap(&canonical,&target) {
                return Err(ApiErr::bad("私人空間不能與其他分享使用相同或上下層資料夾"));
            }
        }
        if private {
            if c.backup.share==key || c.backup.share==b.name {return Err(ApiErr::bad("請先將共用手機備份目的地改到公用分享"));}
            c.links.retain(|l| l.share!=key && l.share!=b.name);
            c.sync_keys.retain(|k| k.share!=key && k.share!=b.name);
        }
        let share = crate::config::Share { name: b.name.clone(), path: canonical, guest: !private && b.guest, private, members: if private {members} else {vec![]} };
        if let Some(s) = c.shares.iter_mut().find(|s| s.name == key) {
            *s = share;
            // 小雲朵是記名稱的，改名要跟著改
            for n in c.puff.hidden.iter_mut().chain([&mut c.puff.share]).filter(|n| **n == key) {
                *n = b.name.clone();
            }
        } else {
            c.shares.push(share);
        }
        Ok(())
    })?;
    st.zip_jobs.lock().unwrap().clear();
    st.monitor.log(&w, "分享", format!("設定分享「{}」→ {}", b.name, b.path.display()));
    Ok(Json(json!({ "ok": true })))
}

pub async fn admin_share_delete(State(st): St, Who(w): Who, Json(b): Json<NameB>) -> R {
    need_admin(&w)?;
    st.update(|c| {
        c.shares.retain(|s| s.name != b.name);
        Ok(())
    })?;
    st.zip_jobs.lock().unwrap().clear();
    st.monitor.log(&w, "分享", format!("移除分享「{}」", b.name));
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct SettingsB {
    guest_enabled: Option<bool>,
    guest_upload: Option<bool>,
    local_admin: Option<bool>,
    hide_system_files: Option<bool>,
    prevent_sleep: Option<bool>,
    always_awake: Option<bool>,
    prefer_mdns: Option<bool>,
    check_updates: Option<bool>,
    update_mode: Option<String>,
    guest_max_devices: Option<u32>,
    guest_speed_mbps: Option<f64>,
    trash_days: Option<u32>,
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
        if let Some(v) = b.always_awake {
            c.always_awake = v;
        }
        if let Some(v) = b.prefer_mdns {
            c.prefer_mdns = v;
        }
        if let Some(v) = b.check_updates {
            c.check_updates = v;
        }
        if let Some(v) = b.update_mode {
            if !matches!(v.as_str(), "notify" | "click" | "auto") {
                return Err(ApiErr::bad("更新方式不正確"));
            }
            c.update_mode = v;
        }
        if let Some(v) = b.guest_max_devices {
            c.guest_max_devices = v.min(1000);
        }
        if let Some(v) = b.guest_speed_mbps {
            c.guest_speed_mbps = v.clamp(0.0, 10_000.0);
        }
        if let Some(v) = b.trash_days {
            c.trash_days = v.min(3650);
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
    st.monitor.log(&w, "設定", "修改設定");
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
        let _ = tokio::task::spawn_blocking(crate::iso::eject_all).await;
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

#[derive(Deserialize)]
pub struct DirsQ {
    path: Option<PathBuf>,
}

/// 新增分享時，在 HomeDrop 畫面裡瀏覽這台電腦的資料夾（只限本機管理員，只列出資料夾名稱）
pub async fn browse_dirs(Who(w): Who, Query(q): Query<DirsQ>) -> R {
    need_local(&w)?;
    let v = tokio::task::spawn_blocking(move || match q.path {
        None => Ok(json!({ "path": null, "dirs": crate::desktop::places().into_iter().map(|(n, p)| json!({ "name": n, "path": p })).collect::<Vec<_>>() })),
        Some(p) => {
            if !p.is_absolute() {
                return Err(ApiErr::bad("請用完整路徑"));
            }
            let dirs = crate::desktop::subdirs(&p).map_err(|e| match e.kind() {
                std::io::ErrorKind::PermissionDenied => ApiErr(StatusCode::FORBIDDEN, "系統不允許讀取這個資料夾".into()),
                _ => ApiErr::bad("打不開這個資料夾"),
            })?;
            Ok(json!({ "path": p, "parent": p.parent(), "name": p.file_name().map(|n| n.to_string_lossy().into_owned()), "dirs": dirs.into_iter().map(|(n, p)| json!({ "name": n, "path": p })).collect::<Vec<_>>() }))
        }
    })
    .await
    .map_err(|e| ApiErr::internal(e.to_string()))??;
    Ok(Json(v))
}

pub async fn pick_folder(Who(w): Who) -> R {
    need_local(&w)?;
    let p = tokio::task::spawn_blocking(crate::desktop::pick_folder)
        .await
        .map_err(|e| ApiErr::internal(e.to_string()))?
        .map_err(|e| {
            crate::diag::error(format!("選擇資料夾視窗開不起來：{e}"));
            ApiErr::internal("選擇視窗開不起來，請直接在「位置」輸入資料夾路徑")
        })?;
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
    if r.rel.is_empty() {
        crate::desktop::open_dir(&r.path); // 分享或 ISO 的最上層：直接打開
    } else {
        crate::desktop::reveal(&r.path);
    }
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

// ───────── 連線管理 ─────────

pub async fn admin_devices(State(st): St, Who(w): Who) -> R {
    need_admin(&w)?;
    let mut snap = st.monitor.snapshot();
    let c = st.cfg.read().unwrap();
    snap["blocked"] = json!(c.blocked);
    snap["guest_max_devices"] = json!(c.guest_max_devices);
    snap["guest_speed_mbps"] = json!(c.guest_speed_mbps);
    snap["me"] = json!(w.ip.map(|i| i.to_string()));
    Ok(Json(snap))
}

#[derive(Deserialize)]
pub struct BlockB {
    ip: String,
    block: bool,
    #[serde(default)]
    label: String,
}

pub async fn admin_block(State(st): St, Who(w): Who, Json(b): Json<BlockB>) -> R {
    need_admin(&w)?;
    let ip: std::net::IpAddr = b.ip.parse().map_err(|_| ApiErr::bad("IP 不合法"))?;
    if ip.is_loopback() {
        return Err(ApiErr::bad("不能封鎖本機"));
    }
    if b.block && w.ip == Some(ip) {
        return Err(ApiErr::bad("不能封鎖你自己正在用的裝置"));
    }
    st.update(|c| {
        c.blocked.retain(|x| x.ip != b.ip);
        if b.block {
            c.blocked.push(crate::config::Blocked { ip: b.ip.clone(), label: b.label.clone(), since: crate::monitor::now_secs() });
        }
        Ok(())
    })?;
    if b.block {
        st.monitor.cut_ip(&b.ip); // 立刻中斷它正在進行的傳輸
    }
    st.monitor.log(&w, if b.block { "封鎖裝置" } else { "解除封鎖" }, format!("{} {}", b.ip, b.label));
    Ok(Json(json!({ "ok": true })))
}

/// 讓某個帳號在所有裝置上登出（之後要重新輸入密碼）
pub async fn admin_logout_user(State(st): St, Who(w): Who, Json(b): Json<NameB>) -> R {
    need_admin(&w)?;
    st.update(|c| {
        let u = c.users.iter_mut().find(|u| u.name == b.name).ok_or_else(|| ApiErr::bad("找不到這個帳號"))?;
        u.ver += 1;
        Ok(())
    })?;
    st.monitor.log(&w, "強制登出", format!("帳號「{}」所有裝置", b.name));
    Ok(Json(json!({ "ok": true })))
}

// ───────── 活動紀錄 ─────────

#[derive(Deserialize)]
pub struct ActivityQ {
    #[serde(default)]
    q: String,
    #[serde(default = "default_limit")]
    limit: usize,
}
fn default_limit() -> usize {
    300
}

pub async fn admin_activity(State(st): St, Who(w): Who, Query(q): Query<ActivityQ>) -> R {
    need_admin(&w)?;
    let needle = q.q.to_lowercase();
    let r = st.monitor.recent.lock().unwrap();
    let items: Vec<&crate::monitor::Activity> = r
        .iter()
        .rev()
        .filter(|a| {
            needle.is_empty()
                || format!("{} {} {} {} {}", a.user, a.ip, a.device, a.action, a.detail).to_lowercase().contains(&needle)
        })
        .take(q.limit.min(2000))
        .collect();
    Ok(Json(json!({ "items": items })))
}

// ───────── 垃圾桶 ─────────

pub async fn admin_trash(State(st): St, Who(w): Who) -> R {
    need_admin(&w)?;
    let shares: Vec<(String, PathBuf)> = st.cfg.read().unwrap().shares.iter().map(|s| (s.name.clone(), s.path.clone())).collect();
    let (items, days) = tokio::task::spawn_blocking(move || shares.iter().flat_map(|(_, p)| crate::trash::list(p)).collect::<Vec<_>>())
        .await
        .map(|v| (v, st.cfg.read().unwrap().trash_days))
        .map_err(|e| ApiErr::internal(e.to_string()))?;
    let mut items = items;
    items.sort_by(|a, b| b.deleted_at.cmp(&a.deleted_at));
    Ok(Json(json!({ "items": items, "days": days })))
}

#[derive(Deserialize)]
pub struct TrashB {
    share: String,
    /// 省略 = 這個分享的全部（清空）
    id: Option<String>,
}

fn share_root(st: &AppState, name: &str) -> Result<PathBuf, ApiErr> {
    st.cfg.read().unwrap().share(name).map(|s| s.path.clone()).ok_or_else(ApiErr::not_found)
}

pub async fn admin_trash_restore(State(st): St, Who(w): Who, Json(b): Json<TrashB>) -> R {
    need_admin(&w)?;
    let root = share_root(&st, &b.share)?;
    let id = b.id.clone().ok_or_else(|| ApiErr::bad("缺少 id"))?;
    let rel = tokio::task::spawn_blocking(move || crate::trash::restore(&root, &id))
        .await
        .map_err(|e| ApiErr::internal(e.to_string()))??;
    st.monitor.log(&w, "還原", format!("/{}/{}", b.share, rel));
    Ok(Json(json!({ "ok": true, "path": format!("/{}/{}", b.share, rel) })))
}

pub async fn admin_trash_purge(State(st): St, Who(w): Who, Json(b): Json<TrashB>) -> R {
    need_admin(&w)?;
    let root = share_root(&st, &b.share)?;
    let id = b.id.clone();
    let n = tokio::task::spawn_blocking(move || match id {
        Some(id) => crate::trash::purge(&root, &id).map(|_| 1),
        None => {
            let all = crate::trash::list(&root);
            Ok(all.iter().filter(|m| crate::trash::purge(&root, &m.id).is_ok()).count())
        }
    })
    .await
    .map_err(|e| ApiErr::internal(e.to_string()))??;
    st.monitor.log(&w, "永久刪除", format!("垃圾桶（{}）{} 項", b.share, n));
    Ok(Json(json!({ "ok": true, "purged": n })))
}

/// 每天清一次超過保留天數的垃圾
pub fn spawn_trash_cleanup(st: Arc<AppState>) {
    tokio::spawn(async move {
        loop {
            let (roots, days): (Vec<PathBuf>, u32) = {
                let c = st.cfg.read().unwrap();
                (c.shares.iter().map(|s| s.path.clone()).collect(), c.trash_days)
            };
            let n = tokio::task::spawn_blocking(move || roots.iter().map(|r| crate::trash::purge_older(r, days)).sum::<usize>())
                .await
                .unwrap_or(0);
            if n > 0 {
                let sys = Ident { name: "系統".into(), ..Ident::anonymous() };
                st.monitor.log(&sys, "自動清理", format!("垃圾桶超過 {days} 天的 {n} 項"));
            }
            tokio::time::sleep(Duration::from_secs(24 * 3600)).await;
        }
    });
}

// ───────── 診斷紀錄 ─────────

/// 查這台電腦的外網 IP。會連到外部網站，所以只在管理員按下時才查
pub async fn admin_wan_ip(Who(w): Who) -> R {
    need_admin(&w)?;
    let ip = tokio::task::spawn_blocking(crate::net::wan_ip).await.map_err(|e| ApiErr::internal(e.to_string()))?;
    Ok(Json(json!({ "ip": ip.map_err(|e| ApiErr(StatusCode::BAD_GATEWAY, e))? })))
}

/// 影音解碼狀態。recheck=1：馬上重新找一次
pub async fn admin_ffmpeg(Who(w): Who, uri: axum::http::Uri) -> R {
    need_admin(&w)?;
    let again = uri.query() == Some("recheck=1");
    let f = tokio::task::spawn_blocking(move || crate::ffmpeg::get(again)).await.map_err(|e| ApiErr::internal(e.to_string()))?;
    Ok(Json(json!({ "found": f, "os": std::env::consts::OS })))
}

pub async fn admin_diag(State(_st): St, Who(w): Who) -> R {
    need_admin(&w)?;
    let lines = tokio::task::spawn_blocking(|| crate::diag::tail(600)).await.unwrap_or_default();
    Ok(Json(json!({ "lines": lines, "path": crate::diag::path() })))
}

pub async fn admin_diag_file(Who(w): Who) -> R<Response> {
    need_admin(&w)?;
    let mut text = String::new();
    for p in [crate::diag::path().with_extension("1.log"), crate::diag::path()] {
        text.push_str(&tokio::fs::read_to_string(&p).await.unwrap_or_default());
    }
    let name = format!("HomeDrop-診斷紀錄-{}.txt", chrono::Local::now().format("%Y%m%d-%H%M"));
    let enc = percent_encoding::utf8_percent_encode(&name, percent_encoding::NON_ALPHANUMERIC);
    Ok((
        [
            (header::CONTENT_TYPE, "text/plain; charset=utf-8".to_string()),
            (header::CONTENT_DISPOSITION, format!("attachment; filename*=UTF-8''{enc}")),
        ],
        text,
    )
        .into_response())
}

pub async fn admin_diag_clear(Who(w): Who) -> R {
    need_admin(&w)?;
    tokio::task::spawn_blocking(crate::diag::clear).await.ok();
    crate::diag::info(format!("診斷紀錄已由「{}」清除", w.name));
    Ok(Json(json!({ "ok": true })))
}

pub async fn admin_diag_reveal(Who(w): Who) -> R {
    need_local(&w)?;
    crate::desktop::reveal(&crate::diag::path());
    Ok(Json(json!({ "ok": true })))
}

// ───────── HTTPS ─────────

/// 開 / 關 HTTPS（不用重開 HomeDrop）
pub fn set_https(st: &Arc<AppState>, on: bool) -> Result<(), String> {
    let mut task = st.https_task.lock().unwrap();
    if let Some(t) = task.take() {
        t.abort();
        crate::diag::info("HTTPS 已關閉");
    }
    if on {
        let app = st.app.get().cloned().ok_or("伺服器尚未就緒")?;
        let port = st.cfg.read().unwrap().https_port();
        *task = Some(crate::tls::spawn(st.clone(), app, port)?);
    }
    Ok(())
}

#[derive(Deserialize)]
pub struct HttpsB {
    enabled: bool,
}

pub async fn admin_https(State(st): St, Who(w): Who, Json(b): Json<HttpsB>) -> R {
    need_admin(&w)?;
    let st2 = st.clone();
    tokio::task::spawn_blocking(move || set_https(&st2, b.enabled))
        .await
        .map_err(|e| ApiErr::internal(e.to_string()))?
        .map_err(ApiErr::bad)?;
    st.update(|c| {
        c.https = b.enabled;
        Ok(())
    })?;
    st.monitor.log(&w, "設定", if b.enabled { "開啟 HTTPS" } else { "關閉 HTTPS" });
    Ok(Json(json!({ "ok": true })))
}

pub async fn admin_https_trust_local(Who(w): Who) -> R {
    need_local(&w)?;
    tokio::task::spawn_blocking(crate::tls::trust_on_this_computer)
        .await
        .map_err(|e| ApiErr::internal(e.to_string()))?
        .map_err(ApiErr::bad)?;
    Ok(Json(json!({ "ok": true })))
}

/// 下載 CA（不需登入：裝置要先信任才能用 HTTPS）
pub async fn ca_file(axum::extract::Path(name): axum::extract::Path<String>) -> R<Response> {
    let ca = tokio::task::spawn_blocking(crate::tls::load_or_create_ca)
        .await
        .map_err(|e| ApiErr::internal(e.to_string()))??;
    let (ct, file, body): (&str, &str, Vec<u8>) = match name.as_str() {
        "HomeDrop.mobileconfig" => ("application/x-apple-aspen-config", "HomeDrop.mobileconfig", crate::tls::mobileconfig(&ca).into_bytes()),
        "HomeDrop-CA.crt" => ("application/x-x509-ca-cert", "HomeDrop-CA.crt", ca.der()),
        "HomeDrop-CA.pem" => ("application/x-pem-file", "HomeDrop-CA.pem", ca.pem.into_bytes()),
        _ => return Err(ApiErr::not_found()),
    };
    Ok((
        [(header::CONTENT_TYPE, ct.to_string()), (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{file}\""))],
        body,
    )
        .into_response())
}

/// 安裝引導頁要的資訊（不需登入）
pub async fn ca_info(State(st): St) -> Json<Value> {
    let (on, hp, name) = {
        let c = st.cfg.read().unwrap();
        (c.https && st.https_task.lock().unwrap().is_some(), c.https_port(), c.name.clone())
    };
    let ip = crate::net::lan_ips().first().map(|i| i.to_string()).unwrap_or_else(|| "localhost".into());
    Json(json!({
        "https": on,
        "https_url": format!("https://{ip}:{hp}"),
        "mdns_url": format!("https://{}.local:{hp}", crate::net::mdns_host(&name)),
        "name": name,
    }))
}

/// 開了 HTTPS 時：區網用 http 進來的請求導向 https（本機與安裝憑證用的頁面例外）
pub async fn https_policy(State(st): St, req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let via_tls = req.extensions().get::<crate::tls::Tls>().is_some();
    let peer_local = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .is_some_and(|c| c.0.ip().is_loopback() || crate::net::is_tailscale(&c.0.ip()));
    let (on, hp) = {
        let c = st.cfg.read().unwrap();
        (c.https && st.https_task.lock().unwrap().is_some(), c.https_port())
    };
    if !on || via_tls || peer_local {
        return next.run(req).await;
    }
    let path = req.uri().path();
    let open = path == "/ca"
        || path.starts_with("/ca/")
        || path.starts_with("/s/")
        || path.starts_with("/api/s/")
        || path.starts_with("/r/")
        || path.starts_with("/api/r/")
        || path == "/api/ca-info"
        || path == "/api/ping"
        || path == "/app.css"
        || path.starts_with("/icon")
        || path == "/manifest.json";
    if open {
        return next.run(req).await;
    }
    let host = req.headers().get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or("localhost");
    let host = host.rsplit_once(':').map_or(host, |(h, p)| if p.chars().all(|c| c.is_ascii_digit()) { h } else { host });
    let target = format!("https://{host}:{hp}{}", req.uri().path_and_query().map(|p| p.as_str()).unwrap_or("/"));
    if req.method() == axum::http::Method::GET && req.headers().get(header::ACCEPT).and_then(|v| v.to_str().ok()).is_some_and(|a| a.contains("text/html")) {
        return axum::response::Redirect::temporary(&target).into_response();
    }
    (StatusCode::FORBIDDEN, Json(json!({ "error": format!("已開啟安全連線，請改用 {target}"), "https": target }))).into_response()
}

// ───────── HomeDrop Pro 授權 ─────────

pub async fn license_get(State(st): St, Who(w): Who) -> R {
    need_admin(&w)?;
    let c = st.cfg.read().unwrap();
    let active = crate::license::active(&c);
    let online = c.license.as_deref().and_then(crate::license::gumroad_key).is_some();
    let err = if online {
        active.is_none().then(|| "Gumroad 授權尚未通過本次連網驗證。請確認網路或重新輸入授權碼。".to_string())
    } else { c.license.as_deref().and_then(|k| crate::license::verify(k).err()) };
    Ok(Json(json!({
        "pro": active.is_some(),
        "email": active.as_ref().map(|a| a.e.clone()),
        "expires": active.as_ref().and_then(|a| a.x),
        "id": active.as_ref().map(|a| a.id.clone()),
        "error": err,
        "online": online,
    })))
}

#[derive(Deserialize)]
pub struct LicenseB {
    key: String,
}

pub async fn license_set(State(st): St, Who(w): Who, Json(b): Json<LicenseB>) -> R {
    need_admin(&w)?;
    let key: String = crate::license::gumroad_key(&b.key).unwrap_or_else(|| b.key.chars().filter(|c| !c.is_whitespace()).collect());
    let check = key.clone();
    let claims = tokio::task::spawn_blocking(move || crate::license::verify_activation(&check)).await
        .map_err(|_| ApiErr::internal("授權驗證暫時失敗"))?.map_err(ApiErr::bad)?;
    st.update(|c| {
        c.license = Some(key.clone());
        Ok(())
    })?;
    st.monitor.log(&w, "啟用 Pro", claims.e.clone());
    crate::diag::info(format!("已啟用 HomeDrop Pro（授權 {}）", claims.id));
    Ok(Json(json!({ "ok": true, "email": claims.e, "expires": claims.x })))
}

pub async fn license_remove(State(st): St, Who(w): Who) -> R {
    need_admin(&w)?;
    st.update(|c| {
        c.license = None;
        Ok(())
    })?;
    st.monitor.log(&w, "移除 Pro 授權", "");
    Ok(Json(json!({ "ok": true })))
}
