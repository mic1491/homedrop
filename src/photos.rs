//! 相簿：時間軸、縮圖、相簿分享連結、手機自動備份。

use crate::api::{St, Who};
use crate::auth::Ident;
use crate::state::{ApiErr, AppState, is_system_file, resolve};
use axum::Json;
use axum::body::Body;
use axum::extract::{Path as AxPath, Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;
use tower::ServiceExt;

type R<T = Json<Value>> = Result<T, ApiErr>;

#[derive(Serialize, Clone)]
pub struct Item {
    /// 相對於查詢資料夾的路徑
    pub p: String,
    /// 拍攝時間（Unix 秒）
    pub t: i64,
    /// 是影片
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub v: bool,
    pub s: u64,
}

/// 遞迴找出資料夾裡所有照片影片，依拍攝時間新到舊
pub fn scan(st: &AppState, root: &Path, hide: bool) -> Vec<Item> {
    let canon_root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let mut out = Vec::new();
    let mut stack = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, prefix)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name == crate::trash::DIR || name.starts_with('.') || (hide && is_system_file(&name)) {
                continue;
            }
            let Ok(ft) = e.file_type() else { continue };
            let path = e.path();
            if ft.is_symlink() && !std::fs::canonicalize(&path).is_ok_and(|c| c.starts_with(&canon_root)) {
                continue;
            }
            let rel = if prefix.is_empty() { name.clone() } else { format!("{prefix}/{name}") };
            let Ok(md) = std::fs::metadata(&path) else { continue };
            if md.is_dir() {
                if !ft.is_symlink() {
                    stack.push((path, rel));
                }
            } else if crate::media::is_media(&name) {
                out.push(Item { t: st.media.taken(&path, &md), v: crate::media::is_video(&name), s: md.len(), p: rel });
            }
        }
    }
    out.sort_by(|a, b| b.t.cmp(&a.t).then_with(|| b.p.cmp(&a.p)));
    out
}

/// 時間軸結果快取 30 秒，切換分頁不用重算
fn scan_cached(st: &Arc<AppState>, root: &Path, hide: bool) -> Arc<Vec<Item>> {
    let key = root.to_path_buf();
    if let Some((t, v)) = st.timeline.lock().unwrap().get(&key) {
        if t.elapsed() < Duration::from_secs(30) {
            return v.clone();
        }
    }
    let v = Arc::new(scan(st, root, hide));
    st.media.save();
    let mut c = st.timeline.lock().unwrap();
    c.retain(|_, (t, _)| t.elapsed() < Duration::from_secs(300));
    c.insert(key, (Instant::now(), v.clone()));
    v
}

pub fn invalidate(st: &AppState) {
    st.timeline.lock().unwrap().clear();
}

#[derive(Deserialize)]
pub struct PhotosQ {
    path: String,
}

/// GET /api/photos?path=/分享[/資料夾]
pub async fn timeline(State(st): St, Who(w): Who, Query(q): Query<PhotosQ>) -> R {
    let (r, hide) = {
        let cfg = st.cfg.read().unwrap();
        (resolve(&cfg, &w, &q.path)?, cfg.hide_system_files)
    };
    if !r.path.is_dir() {
        return Err(ApiErr::not_found());
    }
    let st2 = st.clone();
    let items = tokio::task::spawn_blocking(move || scan_cached(&st2, &r.path, hide))
        .await
        .map_err(|e| ApiErr::internal(e.to_string()))?;
    Ok(Json(json!({ "path": q.path, "items": &*items })))
}


/// GPS values stay local; access is governed by the same share policy as photos.
pub async fn location(State(st):St,Who(w):Who,Query(q):Query<PhotosQ>)->R{
    let r=resolve(&st.cfg.read().unwrap(),&w,&q.path)?;
    if !r.path.is_file()||!crate::media::is_image(r.path.file_name().and_then(|s|s.to_str()).unwrap_or("")){return Err(ApiErr::bad("請選擇照片"))}
    let v=tokio::task::spawn_blocking(move||crate::media::gps(&r.path)).await.map_err(|_|ApiErr::internal("讀取位置失敗"))?;
    Ok(Json(match v{Some((lat,lon))=>json!({"lat":lat,"lon":lon}),None=>json!({"lat":null,"lon":null})}))
}
pub async fn locations(State(st):St,Who(w):Who,Query(q):Query<PhotosQ>)->R{
    let r=resolve(&st.cfg.read().unwrap(),&w,&q.path)?;
    let root=r.path.canonicalize()?;
    if !root.is_dir(){return Err(ApiErr::bad("請選擇相簿"))}
    let result=tokio::task::spawn_blocking(move||{
        let start=Instant::now();let mut dirs=vec![root.clone()];let mut items=vec![];let mut scanned=0;let mut checked=0;let mut partial=false;
        'scan:while let Some(dir)=dirs.pop(){
            if !dir.canonicalize().is_ok_and(|p|p==dir&&p.starts_with(&root)){partial=true;continue}
            let Ok(entries)=std::fs::read_dir(dir)else{partial=true;continue};
            for e in entries {
                scanned+=1;
                if scanned>50000||checked>=3000||items.len()>=500||start.elapsed()>Duration::from_secs(20){partial=true;break 'scan}
                let Ok(e)=e else{partial=true;continue};
                let name=e.file_name();let Some(name)=name.to_str()else{continue};
                if name.starts_with('.')||is_system_file(name)||name==crate::trash::DIR||!crate::state::valid_name(name){continue}
                let Ok(t)=e.file_type()else{partial=true;continue};if t.is_symlink(){continue;}
                if t.is_dir(){dirs.push(e.path());continue;}
                if t.is_file()&&crate::media::is_image(name){
                    checked+=1;
                    let p=e.path();
                    if !p.canonicalize().is_ok_and(|x|x==p&&x.starts_with(&root)){partial=true;continue;}
                    if let Some((lat,lon))=crate::media::gps(&p){
                        if let Ok(rel)=p.strip_prefix(&root){items.push(json!({"p":rel.to_string_lossy().replace(std::path::MAIN_SEPARATOR,"/"),"lat":lat,"lon":lon}));}
                    }
                }
            }
        }
        json!({"items":items,"checked":checked,"partial":partial})
    }).await.map_err(|_|ApiErr::internal("整理位置失敗"))?;
    Ok(Json(result))
}
/// 送出縮圖檔（長時間快取：網址裡的檔案變了，縮圖檔名也會不同）
async fn send_thumb(file: PathBuf) -> R<Response> {
    send_image_preview(file, crate::media::thumbnail).await
}

async fn send_image_preview(file: PathBuf, make: fn(&Path) -> Option<PathBuf>) -> R<Response> {
    let thumb = tokio::task::spawn_blocking(move || make(&file))
        .await
        .map_err(|e| ApiErr::internal(e.to_string()))?
        .ok_or_else(ApiErr::not_found)?;
    let bytes = tokio::fs::read(&thumb).await?;
    let etag = thumb.file_stem().map(|s| format!("\"{}\"", s.to_string_lossy())).unwrap_or_default();
    Ok((
        [
            (header::CONTENT_TYPE, "image/jpeg".to_string()),
            (header::CACHE_CONTROL, "private, max-age=86400".to_string()),
            (header::ETAG, etag),
        ],
        bytes,
    )
        .into_response())
}

/// GET /t/分享/路徑 → 縮圖
pub async fn thumb(State(st): St, Who(w): Who, req: Request) -> R<Response> {
    let raw = req.uri().path().trim_start_matches("/t");
    let vpath = percent_encoding::percent_decode_str(raw).decode_utf8_lossy().into_owned();
    let r = {
        let cfg = st.cfg.read().unwrap();
        resolve(&cfg, &w, &vpath)?
    };
    if !r.path.is_file() {
        return Err(ApiErr::not_found());
    }
    // preview=1：看圖用；preview=2：放大看細節
    let make: fn(&Path) -> Option<PathBuf> = {
        let has = |k: &str| req.uri().query().is_some_and(|q| q.split('&').any(|v| v == k));
        if has("preview=2") { crate::media::detail } else if has("preview=1") { crate::media::preview } else { crate::media::thumbnail }
    };
    send_image_preview(r.path, make).await
}

// ───────── 相簿分享連結 ─────────

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Link {
    pub token: String,
    pub share: String,
    /// 分享內的相對路徑（"" = 整個分享）
    pub rel: String,
    pub label: String,
    pub by: String,
    pub created: u64,
    /// 到期時間（Unix 秒）；None = 不過期
    pub expires: Option<u64>,
    // ── Pro：密碼、下載次數上限、下載通知 ──
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pw_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pw_salt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_downloads: Option<u32>,
    #[serde(default)]
    pub notify: bool,
    // ── 使用統計（免費） ──
    #[serde(default)]
    pub views: u32,
    #[serde(default)]
    pub downloads: u32,
    #[serde(default)]
    pub last_access: u64,
    // ── 收件連結（Pro）：別人用這個連結上傳檔案給你 ──
    /// "" = 相簿分享連結；"request" = 收件連結；"file" = 單一檔案
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kind: String,
    /// 給上傳者看的說明
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub message: String,
    /// 要求上傳者留名字（檔案會依名字分資料夾）
    #[serde(default)]
    pub ask_name: bool,
    /// 單一檔案大小上限（MB）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_file_mb: Option<u64>,
    /// 最多收幾個檔案，收滿自動關閉
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_uploads: Option<u32>,
    #[serde(default)]
    pub uploads: u32,
    #[serde(default)]
    pub upload_bytes: u64,
}

impl Link {
    pub fn locked(&self) -> bool {
        self.pw_hash.is_some()
    }
    pub fn is_request(&self) -> bool {
        self.kind == "request"
    }
    pub fn is_file(&self) -> bool {
        self.kind == "file"
    }
    pub fn used_up(&self) -> bool {
        if self.is_request() {
            self.max_uploads.is_some_and(|m| self.uploads >= m)
        } else {
            self.max_downloads.is_some_and(|m| self.downloads >= m)
        }
    }
    pub fn url(&self, base: &str) -> String {
        format!("{base}/{}/{}", if self.is_request() { "r" } else { "s" }, self.token)
    }
}

/// 解鎖 cookie：密碼對了才發，換密碼後舊的自動失效
fn unlock_cookie_name(token: &str) -> String {
    format!("hds_{}", &token[..token.len().min(12)])
}
fn unlock_value(st: &AppState, l: &Link) -> String {
    let secret = st.cfg.read().unwrap().secret.clone();
    crate::auth::sign(&secret, &format!("share|{}|{}", l.token, l.pw_hash.as_deref().unwrap_or("")))
}
pub fn unlocked(st: &AppState, l: &Link, headers: &HeaderMap) -> bool {
    if !l.locked() {
        return true;
    }
    let want = unlock_value(st, l);
    let name = unlock_cookie_name(&l.token);
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|kv| kv.trim().strip_prefix(&name).and_then(|r| r.strip_prefix('=')))
        .any(|v| v == want)
}

pub fn link_dir(st: &AppState, token: &str) -> Result<(Link, PathBuf), ApiErr> {
    let cfg = st.cfg.read().unwrap();
    let l = cfg.links.iter().find(|l| l.token == token).cloned().ok_or_else(|| ApiErr::bad("分享連結不存在或已被取消"))?;
    if l.expires.is_some_and(|e| e < crate::monitor::now_secs()) {
        return Err(ApiErr(StatusCode::GONE, "這個分享連結已經過期".into()));
    }
    if l.used_up() {
        return Err(ApiErr(StatusCode::GONE, if l.is_request() { "這個收件連結已經收滿了".into() } else { "這個分享連結的下載次數已經用完".into() }));
    }
    let share = cfg.share(&l.share).ok_or_else(|| ApiErr::bad("分享資料夾已被移除"))?;
    if share.private {return Err(ApiErr::forbidden());}
    let mut p = share.path.clone();
    for seg in l.rel.split('/').filter(|s| !s.is_empty()) {
        p.push(seg);
    }
    crate::state::check_dav_path(&share.path,&l.rel)?;
    Ok((l, p))
}

/// 相簿分享頁專用：收件連結不能拿來瀏覽資料夾
fn album_dir(st: &AppState, token: &str) -> Result<(Link, PathBuf), ApiErr> {
    let (l, p) = link_dir(st, token)?;
    if l.is_request() {
        return Err(ApiErr::bad("分享連結不存在或已被取消"));
    }
    Ok((l, p))
}

/// 連結底下的檔案（防 ../ 與符號連結跳出）
fn link_file(root: &Path, rel: &str) -> Result<PathBuf, ApiErr> {
    let mut p = root.to_path_buf();
    for seg in rel.split('/').filter(|s| !s.is_empty()) {
        if seg == ".." || seg == "." || seg.starts_with('.') || seg.contains('\\') {
            return Err(ApiErr::forbidden());
        }
        p.push(seg);
    }
    let croot = std::fs::canonicalize(root).map_err(|_| ApiErr::not_found())?;
    let c = std::fs::canonicalize(&p).map_err(|_| ApiErr::not_found())?;
    if !c.starts_with(&croot) {
        return Err(ApiErr::forbidden());
    }
    Ok(p)
}

#[derive(Deserialize)]
pub struct NewLink {
    path: String,
    /// 幾天後過期（0 = 不過期）
    #[serde(default)]
    days: u32,
    #[serde(default)]
    label: String,
    // ── Pro ──
    #[serde(default)]
    password: String,
    #[serde(default)]
    max_downloads: Option<u32>,
    #[serde(default)]
    notify: bool,
    // ── 收件連結 ──
    #[serde(default)]
    kind: String,
    #[serde(default)]
    message: String,
    #[serde(default)]
    ask_name: bool,
    #[serde(default)]
    max_file_mb: Option<u64>,
    #[serde(default)]
    max_uploads: Option<u32>,
}

/// 這些選項需要 Pro
fn wants_pro(password: &str, max: Option<u32>, notify: bool) -> bool {
    !password.is_empty() || max.is_some_and(|m| m > 0) || notify
}

pub fn need_pro(st: &AppState) -> Result<(), ApiErr> {
    if crate::license::active(&st.cfg.read().unwrap()).is_some() {
        Ok(())
    } else {
        Err(ApiErr(StatusCode::PAYMENT_REQUIRED, "密碼保護、下載次數上限、下載通知是 HomeDrop Pro 的功能".into()))
    }
}

fn hash_link_password(pw: &str) -> (String, String) {
    let salt = crate::config::random_hex(16);
    (crate::auth::hash_password(pw, &salt), salt)
}

pub async fn link_create(State(st): St, Who(w): Who, Json(b): Json<NewLink>) -> R {
    if !w.can_write() {
        return Err(ApiErr::forbidden());
    }
    let r = {
        let cfg = st.cfg.read().unwrap();
        resolve(&cfg, &w, &b.path)?
    };
    if r.share.private {return Err(ApiErr::bad("私人空間不能建立公開連結"));}
    if st.cfg.read().unwrap().is_iso(&r.share.name) {return Err(ApiErr::bad("ISO 裡的檔案不能建立分享連結，請分享整個 ISO 檔"));}
    let (request, single) = match b.kind.as_str() {
        "" | "album" => (false, false),
        "request" => (true, false),
        "file" => (false, true),
        _ => return Err(ApiErr::bad("連結種類不正確")),
    };
    if single {
        // 隱藏檔（含垃圾桶裡的）不能分享
        if !r.path.is_file() || r.rel.iter().any(|s| s.starts_with('.')) {
            return Err(ApiErr::bad("只能分享檔案"));
        }
    } else if !r.path.is_dir() {
        return Err(ApiErr::bad("只能分享資料夾"));
    }
    if request {
        if !w.can_upload() {
            return Err(ApiErr::forbidden());
        }
        if crate::license::active(&st.cfg.read().unwrap()).is_none() {
            return Err(ApiErr(StatusCode::PAYMENT_REQUIRED, "收件連結是 HomeDrop Pro 的功能".into()));
        }
    } else if wants_pro(&b.password, b.max_downloads, b.notify) {
        need_pro(&st)?;
    }
    if !b.password.is_empty() && b.password.chars().count() < 4 {
        return Err(ApiErr::bad("密碼至少 4 個字"));
    }
    // 同一個檔案重複按 QR Code：沿用還有效、沒有特別設定的連結，不要越積越多
    if single && b.password.is_empty() && b.max_downloads.is_none() && !b.notify {
        let rel = r.rel.join("/");
        // 剩不到一半時間就建立新的，免得對方剛拿到就過期
        let min_left = crate::monitor::now_secs() + b.days as u64 * 43200;
        let old = st.cfg.read().unwrap().links.iter().find(|l| {
            l.is_file() && l.share == r.share.name && l.rel == rel && l.by == w.name && !l.locked() && !l.used_up()
                && l.max_downloads.is_none() && l.expires.is_some() == (b.days > 0) && l.expires.is_none_or(|e| e > min_left)
        }).cloned();
        if let Some(l) = old {
            return Ok(Json(json!({ "ok": true, "link": link_json(&l), "url": l.url(&public_base(&st)) })));
        }
    }
    let label = if b.label.trim().is_empty() { r.rel.last().cloned().unwrap_or_else(|| r.share.name.clone()) } else { b.label.trim().chars().take(60).collect() };
    let (pw_hash, pw_salt) = if b.password.is_empty() {
        (None, None)
    } else {
        let pw = b.password.clone();
        let (h, s) = tokio::task::spawn_blocking(move || hash_link_password(&pw)).await.map_err(|e| ApiErr::internal(e.to_string()))?;
        (Some(h), Some(s))
    };
    let link = Link {
        token: crate::config::random_hex(12),
        share: r.share.name.clone(),
        rel: r.rel.join("/"),
        label,
        by: w.name.clone(),
        created: crate::monitor::now_secs(),
        expires: (b.days > 0).then(|| crate::monitor::now_secs() + b.days as u64 * 86400),
        pw_hash,
        pw_salt,
        max_downloads: b.max_downloads.filter(|m| *m > 0),
        notify: b.notify,
        views: 0,
        downloads: 0,
        last_access: 0,
        kind: if request { "request".into() } else if single { "file".into() } else { String::new() },
        message: if request { b.message.trim().chars().take(500).collect() } else { String::new() },
        ask_name: request && b.ask_name,
        max_file_mb: if request { b.max_file_mb.filter(|m| *m > 0) } else { None },
        max_uploads: if request { b.max_uploads.filter(|m| *m > 0) } else { None },
        uploads: 0,
        upload_bytes: 0,
    };

    st.update(|c| {
        c.links.push(link.clone());
        Ok(())
    })?;
    st.monitor.log(&w, if request { "建立收件連結" } else { "建立分享連結" }, format!("{}（{}）", b.path, if b.days > 0 { format!("{} 天後過期", b.days) } else { "不過期".into() }));
    let url = link.url(&public_base(&st));
    Ok(Json(json!({ "ok": true, "link": link_json(&link), "url": url })))
}

/// 給管理頁看的連結資料（不含密碼雜湊）
fn link_json(l: &Link) -> Value {
    let mut v = serde_json::to_value(l).unwrap_or_default();
    if let Some(o) = v.as_object_mut() {
        o.remove("pw_hash");
        o.remove("pw_salt");
        o.insert("locked".into(), json!(l.locked()));
    }
    v
}

#[derive(Deserialize)]
pub struct UpdateLink {
    token: String,
    /// Some("") = 移除密碼；Some(x) = 設定新密碼；None = 不變
    password: Option<String>,
    /// Some(0) = 移除上限
    max_downloads: Option<u32>,
    notify: Option<bool>,
}

/// 修改既有連結的密碼、下載上限、通知（Pro）。移除保護不需要 Pro。
pub async fn link_update(State(st): St, Who(w): Who, Json(b): Json<UpdateLink>) -> R {
    if !w.can_write() {
        return Err(ApiErr::forbidden());
    }
    let adds_pro = b.password.as_deref().is_some_and(|p| !p.is_empty()) || b.max_downloads.is_some_and(|m| m > 0) || b.notify == Some(true);
    if adds_pro {
        need_pro(&st)?;
    }
    if b.password.as_deref().is_some_and(|p| !p.is_empty() && p.chars().count() < 4) {
        return Err(ApiErr::bad("密碼至少 4 個字"));
    }
    let new_pw = match b.password.clone() {
        Some(p) if !p.is_empty() => {
            let r = tokio::task::spawn_blocking(move || hash_link_password(&p)).await.map_err(|e| ApiErr::internal(e.to_string()))?;
            Some(Some(r))
        }
        Some(_) => Some(None),
        None => None,
    };
    st.update(|c| {
        let l = c.links.iter_mut().find(|l| l.token == b.token && (w.is_admin() || l.by == w.name)).ok_or_else(ApiErr::not_found)?;
        if let Some(pw) = new_pw {
            (l.pw_hash, l.pw_salt) = match pw {
                Some((h, s)) => (Some(h), Some(s)),
                None => (None, None),
            };
        }
        if let Some(m) = b.max_downloads {
            l.max_downloads = (m > 0).then_some(m);
        }
        if let Some(n) = b.notify {
            l.notify = n;
        }
        Ok(())
    })?;
    st.monitor.log(&w, "修改分享連結", b.token.chars().take(6).collect::<String>());
    Ok(Json(json!({ "ok": true })))
}

pub async fn link_list(State(st): St, Who(w): Who) -> R {
    if !w.can_write() {
        return Err(ApiErr::forbidden());
    }
    let now = crate::monitor::now_secs();
    let links: Vec<Value> = st
        .cfg
        .read()
        .unwrap()
        .links
        .iter()
        .filter(|l| w.is_admin() || l.by == w.name)
        .map(|l| json!({ "link": link_json(l), "expired": l.expires.is_some_and(|e| e < now) || l.used_up(), "url": l.url(&public_base(&st)) }))
        .collect();
    Ok(Json(json!({ "links": links })))
}

#[derive(Deserialize)]
pub struct TokenB {
    token: String,
}

pub async fn link_delete(State(st): St, Who(w): Who, Json(b): Json<TokenB>) -> R {
    if !w.can_write() {
        return Err(ApiErr::forbidden());
    }
    st.update(|c| {
        let before = c.links.len();
        c.links.retain(|l| !(l.token == b.token && (w.is_admin() || l.by == w.name)));
        if c.links.len() == before {
            return Err(ApiErr::not_found());
        }
        Ok(())
    })?;
    st.monitor.log(&w, "取消分享連結", b.token.chars().take(6).collect::<String>());
    Ok(Json(json!({ "ok": true })))
}

/// 給別人用的網址：區網 IP（分享連結即使開了 HTTPS 也允許 http，對方裝置不用先安裝信任）
pub fn public_base(st: &AppState) -> String {
    let ip = crate::net::lan_ips().first().map(|i| i.to_string()).unwrap_or_else(|| "localhost".into());
    format!("http://{ip}:{}", st.port)
}

pub fn link_visitor(w: &Ident, l: &Link) -> Ident {
    Ident { name: format!("分享連結「{}」", l.label), ..w.clone() }
}

/// 記一次瀏覽 / 下載（下載會算進次數上限）
fn bump(st: &AppState, token: &str, download: bool) {
    let _ = st.update(|c| {
        if let Some(l) = c.links.iter_mut().find(|l| l.token == token) {
            l.last_access = crate::monitor::now_secs();
            if download {
                l.downloads += 1;
            } else {
                l.views += 1;
            }
        }
        Ok(())
    });
}

/// 下載通知（Pro）：同一個連結每分鐘最多通知一次，避免洗版
fn notify_download(st: &AppState, l: &Link, what: &str, who: &Ident) {
    if !l.notify {
        return;
    }
    static LAST: std::sync::Mutex<Option<std::collections::HashMap<String, Instant>>> = std::sync::Mutex::new(None);
    let mut g = LAST.lock().unwrap();
    let m = g.get_or_insert_with(Default::default);
    if m.get(&l.token).is_some_and(|t| t.elapsed() < Duration::from_secs(60)) {
        return;
    }
    m.insert(l.token.clone(), Instant::now());
    let left = l.max_downloads.map(|mx| format!("（還剩 {} 次）", mx.saturating_sub(l.downloads + 1))).unwrap_or_default();
    crate::desktop::notify(
        &format!("「{}」有人下載", l.label),
        &format!("{what}・{} {}{left}", who.device, who.ip.map(|i| i.to_string()).unwrap_or_default()),
    );
    let _ = st;
}

/// 有密碼的連結：沒解鎖就拒絕
fn check_unlocked(st: &AppState, l: &Link, headers: &HeaderMap) -> Result<(), ApiErr> {
    if unlocked(st, l, headers) {
        Ok(())
    } else {
        Err(ApiErr(StatusCode::UNAUTHORIZED, "需要密碼".into()))
    }
}

#[derive(Deserialize)]
pub struct UnlockB {
    password: String,
}

/// POST /api/s/{token}/unlock {password}
pub async fn public_unlock(State(st): St, Who(w): Who, AxPath(token): AxPath<String>, Json(b): Json<UnlockB>) -> R<Response> {
    let (l, _) = link_dir(&st, &token)?;
    let (Some(h), Some(salt)) = (l.pw_hash.clone(), l.pw_salt.clone()) else {
        return Ok(Json(json!({ "ok": true })).into_response());
    };
    // 同一個連結 10 分鐘內錯 10 次就暫停 10 分鐘（防止同時大量猜測）
    static FAILS: std::sync::Mutex<Option<std::collections::HashMap<String, (u32, Instant)>>> = std::sync::Mutex::new(None);
    const WINDOW: Duration = Duration::from_secs(600);
    {
        let mut g = FAILS.lock().unwrap();
        let m = g.get_or_insert_with(Default::default);
        m.retain(|_, (_, t)| t.elapsed() < WINDOW);
        let e = m.entry(token.clone()).or_insert((0, Instant::now()));
        if e.0 >= 10 {
            return Err(ApiErr(StatusCode::TOO_MANY_REQUESTS, "密碼錯太多次，請 10 分鐘後再試".into()));
        }
        // 先算進去再檢查：同時湧入的請求也不會超過 10 次
        e.0 += 1;
    }
    let pw = b.password;
    let ok = tokio::task::spawn_blocking(move || {
        let calc = crate::auth::hash_password(&pw, &salt);
        calc.len() == h.len() && calc.bytes().zip(h.bytes()).fold(0u8, |a, (x, y)| a | (x ^ y)) == 0
    })
    .await
    .unwrap_or(false);
    if !ok {
        if FAILS.lock().unwrap().as_ref().and_then(|m| m.get(&token)).is_some_and(|(n, _)| *n == 10) {
            crate::diag::warn(format!("分享連結「{}」密碼錯太多次，暫停 10 分鐘", l.label));
        }
        st.monitor.log(&link_visitor(&w, &l), "分享連結密碼錯誤", l.label.clone());
        tokio::time::sleep(Duration::from_millis(900)).await; // 降低暴力猜測速度
        return Err(ApiErr(StatusCode::UNAUTHORIZED, "密碼不正確".into()));
    }
    // 密碼對了：清除這個連結的錯誤次數
    if let Some(m) = FAILS.lock().unwrap().as_mut() {
        m.remove(&token);
    }
    let cookie = format!(
        "{}={}; Path=/; HttpOnly; SameSite=Lax; Max-Age=2592000",
        unlock_cookie_name(&l.token),
        unlock_value(&st, &l)
    );
    let mut r = Json(json!({ "ok": true })).into_response();
    if let Ok(v) = HeaderValue::from_str(&cookie) {
        r.headers_mut().insert(header::SET_COOKIE, v);
    }
    Ok(r)
}

/// GET /api/s/{token}：公開相簿頁要的資料
pub async fn public_info(State(st): St, AxPath(token): AxPath<String>, headers: HeaderMap) -> R<Response> {
    let (l, dir) = album_dir(&st, &token)?;
    if !unlocked(&st, &l, &headers) {
        // 只透露名稱，讓頁面顯示密碼輸入框
        return Ok((StatusCode::UNAUTHORIZED, Json(json!({ "locked": true, "label": l.label, "by": l.by }))).into_response());
    }
    if l.is_file() {
        let m = std::fs::metadata(&dir).ok().filter(|m| m.is_file()).ok_or_else(|| ApiErr::bad("這個檔案已經被移走或刪除"))?;
        bump(&st, &token, false);
        let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        return Ok(Json(json!({
            "label": l.label,
            "by": l.by,
            "expires": l.expires,
            "downloads_left": l.max_downloads.map(|m| m.saturating_sub(l.downloads)),
            "file": { "p": name, "s": m.len(), "media": crate::media::is_media(&name), "image": crate::media::is_image(&name) },
        }))
        .into_response());
    }
    bump(&st, &token, false);
    let hide = st.cfg.read().unwrap().hide_system_files;
    let st2 = st.clone();
    let d2 = dir.clone();
    let (items, others) = tokio::task::spawn_blocking(move || {
        let items = scan_cached(&st2, &d2, hide);
        // 其他檔案（文件等），最多 2000 個
        let mut others = Vec::new();
        let mut stack = vec![(d2.clone(), String::new())];
        while let Some((d, prefix)) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&d) else { continue };
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().into_owned();
                if n.starts_with('.') || n == crate::trash::DIR || (hide && is_system_file(&n)) {
                    continue;
                }
                let rel = if prefix.is_empty() { n.clone() } else { format!("{prefix}/{n}") };
                match e.file_type() {
                    Ok(t) if t.is_dir() => stack.push((e.path(), rel)),
                    Ok(t) if t.is_file() && !crate::media::is_media(&n) && others.len() < 2000 => {
                        others.push(json!({ "p": rel, "s": e.metadata().map(|m| m.len()).unwrap_or(0) }))
                    }
                    _ => {}
                }
            }
        }
        (items, others)
    })
    .await
    .map_err(|e| ApiErr::internal(e.to_string()))?;
    Ok(Json(json!({
        "label": l.label,
        "by": l.by,
        "expires": l.expires,
        "downloads_left": l.max_downloads.map(|m| m.saturating_sub(l.downloads)),
        "items": &*items,
        "files": others,
    }))
    .into_response())
}

/// GET /s/{token}/f/... 與 /s/{token}/t/...
pub async fn public_file(State(st): St, Who(w): Who, AxPath((token, kind, rest)): AxPath<(String, String, String)>, req: Request) -> R<Response> {
    let (l, dir) = album_dir(&st, &token)?;
    check_unlocked(&st, &l, req.headers())?;
    let p = if l.is_file() {
        // 單一檔案連結：只認這個檔案，其他路徑一律拒絕
        if dir.file_name().is_none_or(|n| n.to_string_lossy() != rest.as_str()) {
            return Err(ApiErr::not_found());
        }
        dir.clone()
    } else {
        link_file(&dir, &rest)?
    };
    if !p.is_file() {
        return Err(ApiErr::not_found());
    }
    match kind.as_str() {
        "t" => send_thumb(p).await,
        "f" => {
            let dl = req.uri().query().is_some_and(|q| q.split('&').any(|kv| kv == "dl=1"));
            if dl {
                let what = if l.is_file() { format!("/{}/{}", l.share, l.rel) } else { format!("/{}/{}/{}", l.share, l.rel, rest) };
                st.monitor.log(&link_visitor(&w, &l), "下載", what);
                notify_download(&st, &l, &rest, &w);
                bump(&st, &token, true);
            }
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let mut resp = tower_http::services::ServeFile::new(&p).oneshot(req).await.unwrap_or_else(|e| match e {}).map(Body::new);
            let h = resp.headers_mut();
            h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("sandbox"));
            h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
            let enc = percent_encoding::utf8_percent_encode(&name, percent_encoding::NON_ALPHANUMERIC);
            if let Ok(v) = HeaderValue::from_str(&format!("{}; filename*=UTF-8''{enc}", if dl { "attachment" } else { "inline" })) {
                h.insert(header::CONTENT_DISPOSITION, v);
            }
            Ok(resp)
        }
        _ => Err(ApiErr::not_found()),
    }
}

/// POST /s/{token}/zip → 整個相簿打包下載
pub async fn public_zip(State(st): St, Who(w): Who, AxPath(token): AxPath<String>, headers: HeaderMap) -> R {
    let (l, dir) = album_dir(&st, &token)?;
    if l.is_file() {
        return Err(ApiErr::not_found());
    }
    check_unlocked(&st, &l, &headers)?;
    notify_download(&st, &l, "整本打包下載", &w);
    bump(&st, &token, true);
    let root = std::fs::canonicalize(&dir)?;
    let hide = st.cfg.read().unwrap().hide_system_files;
    st.monitor.log(&link_visitor(&w, &l), "打包下載", format!("{}.zip", l.label));
    Ok(Json(json!({ "url": crate::zip::register(&st, vec![(dir, l.label.clone())], root, hide, &l.label) })))
}

// ───────── 手機自動備份 ─────────

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BackupDevice {
    pub name: String,
    /// 金鑰的 SHA-256（金鑰本身只在建立時顯示一次）
    pub key_hash: String,
    pub created: u64,
    #[serde(default)]
    pub last_seen: u64,
    #[serde(default)]
    pub count: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BackupCfg {
    /// 存到哪個分享
    pub share: String,
    /// 分享裡的哪個資料夾
    pub dir: String,
}
impl Default for BackupCfg {
    fn default() -> Self {
        BackupCfg { share: String::new(), dir: "手機備份".into() }
    }
}

fn key_hash(k: &str) -> String {
    use sha2::Digest;
    hex::encode(sha2::Sha256::digest(format!("homedrop-backup|{k}")))
}

fn backup_key(headers: &HeaderMap, query: Option<&str>) -> Option<String> {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(|s| s.trim().to_string())
        .or_else(|| query?.split('&').find_map(|kv| kv.strip_prefix("key=")).map(String::from))
}

/// 找出這把金鑰對應的裝置與備份資料夾
fn backup_target(st: &AppState, key: &str) -> Result<(String, PathBuf), ApiErr> {
    let h = key_hash(key);
    let cfg = st.cfg.read().unwrap();
    let dev = cfg
        .backup_devices
        .iter()
        .find(|d| d.key_hash.len() == h.len() && d.key_hash.bytes().zip(h.bytes()).fold(0u8, |a, (x, y)| a | (x ^ y)) == 0)
        .ok_or_else(|| ApiErr(StatusCode::UNAUTHORIZED, "備份金鑰不正確或已被移除".into()))?;
    let share = cfg.share(&cfg.backup.share).ok_or_else(|| ApiErr::bad("還沒設定備份要存到哪個分享"))?;
    if share.private {return Err(ApiErr::forbidden());}
    let mut root = share.path.join(cfg.backup.dir.trim_matches('/'));
    root.push(&dev.name);
    Ok((dev.name.clone(), root))
}

/// 把收好的檔案依拍攝日期歸檔到 root/年/月/；同一個月裡已有一模一樣的檔案就刪掉它、回報重複。
/// 回傳（相對 root 的路徑, 是否重複）
pub fn file_backup(st: &AppState, root: &Path, tmp: &Path, name_in: Option<&str>, head: &[u8], mtime: Option<u64>) -> std::io::Result<(String, bool)> {
    // 檔名：沒給就用時間＋從內容判斷的副檔名
    let mut name = name_in.map(clean_name).filter(|n| !n.is_empty()).unwrap_or_default();
    let auto_name = name.is_empty(); // 沒給檔名：等知道拍攝時間後用「拍攝時間」命名
    if auto_name || !name.contains('.') {
        let stem = if auto_name { "photo".to_string() } else { name.clone() };
        name = format!("{stem}.{}", crate::media::sniff_ext(head));
    }
    if let Some(ms) = mtime {
        if let Ok(f) = std::fs::OpenOptions::new().write(true).open(tmp) {
            let _ = f.set_modified(std::time::UNIX_EPOCH + Duration::from_millis(ms));
        }
    }
    // 依拍攝日期歸檔（EXIF → 影片檔頭 → 修改時間）
    let probe = tmp.with_file_name(format!(".probe-{}", name));
    let _ = std::fs::rename(tmp, &probe); // 讓副檔名正確，判斷影片 / 照片
    let md = std::fs::metadata(&probe)?;
    let t = st.media.taken(&probe, &md);
    let dt = chrono::DateTime::from_timestamp(t, 0).map(|d| d.with_timezone(&chrono::Local)).unwrap_or_else(chrono::Local::now);
    if auto_name {
        let ext = name.rsplit_once('.').map(|(_, e)| e.to_string()).unwrap_or_else(|| "bin".into());
        name = format!("{}.{ext}", dt.format("%Y%m%d_%H%M%S"));
    }
    let dir = root.join(dt.format("%Y").to_string()).join(dt.format("%m").to_string());
    std::fs::create_dir_all(&dir)?;
    if let Some(dup) = crate::media::find_duplicate(&st.media, &dir, &probe) {
        let _ = std::fs::remove_file(&probe);
        return Ok((dup.file_name().unwrap_or_default().to_string_lossy().into_owned(), true));
    }
    let mut dest = dir.join(&name);
    if dest.exists() {
        dest = crate::upload::unique_name(&dest);
    }
    std::fs::rename(&probe, &dest)?;
    let rel = dest.strip_prefix(root).map(|p| p.to_string_lossy().replace('\\', "/")).unwrap_or(name);
    Ok((rel, false))
}

#[derive(Deserialize)]
pub struct BackupQ {
    name: Option<String>,
    /// 原始修改時間（毫秒），沒有 EXIF 時用
    mtime: Option<u64>,
}

/// 檔名整理：只留最後一段、去掉不合法字元
fn clean_name(n: &str) -> String {
    let base = n.rsplit(['/', '\\']).next().unwrap_or("").trim();
    let s: String = base.chars().map(|c| if c.is_control() || ":*?\"<>|".contains(c) { '_' } else { c }).collect();
    let s = s.trim_matches('.').to_string();
    s.chars().take(180).collect()
}

/// PUT /api/backup?name=IMG_1234.HEIC（Authorization: Bearer 金鑰）
/// 依拍攝日期存到 備份資料夾/裝置/年/月/；內容完全相同的檔案會自動跳過
pub async fn backup_put(State(st): St, Who(w): Who, Query(q): Query<BackupQ>, req: Request) -> R {
    let key = backup_key(req.headers(), req.uri().query()).ok_or_else(|| ApiErr(StatusCode::UNAUTHORIZED, "缺少備份金鑰".into()))?;
    let (device, root) = backup_target(&st, &key)?;
    let _active = st.activity();
    tokio::fs::create_dir_all(&root).await?;
    let tmp = root.join(format!(".hdbackup-{}.part", crate::config::random_hex(6)));

    // 收檔
    let res = async {
        let mut out = tokio::io::BufWriter::with_capacity(512 * 1024, tokio::fs::File::create(&tmp).await?);
        let mut stream = req.into_body().into_data_stream();
        let mut head = Vec::new();
        let mut total = 0u64;
        while let Some(c) = stream.next().await {
            let c = c.map_err(|e| std::io::Error::other(format!("上傳中斷：{e}")))?;
            if head.len() < 32 {
                head.extend_from_slice(&c[..c.len().min(32 - head.len())]);
            }
            total += c.len() as u64;
            out.write_all(&c).await?;
        }
        out.flush().await?;
        out.into_inner().sync_data().await?;
        Ok::<_, std::io::Error>((head, total))
    }
    .await;
    let (head, total) = match res {
        Ok(x) => x,
        Err(e) => {
            let _ = tokio::fs::remove_file(&tmp).await;
            return Err(e.into());
        }
    };
    if total == 0 {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(ApiErr::bad("收到的檔案是空的"));
    }

    let st2 = st.clone();
    let result = tokio::task::spawn_blocking(move || file_backup(&st2, &root, &tmp, q.name.as_deref(), &head, q.mtime))
    .await
    .map_err(|e| ApiErr::internal(e.to_string()))?;

    let (saved, dup) = match result {
        Ok(x) => x,
        Err(e) => return Err(e.into()),
    };
    st.update(|c| {
        if let Some(d) = c.backup_devices.iter_mut().find(|d| d.name == device) {
            d.last_seen = crate::monitor::now_secs();
            if !dup {
                d.count += 1;
            }
        }
        Ok(())
    })
    .ok();
    invalidate(&st);
    if !dup {
        let who = Ident { name: format!("備份：{device}"), ..w.clone() };
        st.monitor.log(&who, "自動備份", format!("{saved}（{}）", crate::upload::human(total)));
    }
    Ok(Json(json!({ "ok": true, "saved": saved, "duplicate": dup })))
}

/// GET /api/backup/check（設定時測試金鑰）
pub async fn backup_check(State(st): St, req: Request) -> R {
    let key = backup_key(req.headers(), req.uri().query()).ok_or_else(|| ApiErr(StatusCode::UNAUTHORIZED, "缺少備份金鑰".into()))?;
    let (device, _) = backup_target(&st, &key)?;
    Ok(Json(json!({ "ok": true, "device": device })))
}

// ── 管理 ──

pub async fn admin_backup_get(State(st): St, Who(w): Who) -> R {
    if !w.is_admin() {
        return Err(ApiErr::forbidden());
    }
    let c = st.cfg.read().unwrap();
    let devices: Vec<Value> = c
        .backup_devices
        .iter()
        .map(|d| json!({ "name": d.name, "created": d.created, "last_seen": d.last_seen, "count": d.count }))
        .collect();
    Ok(Json(json!({ "backup": c.backup, "devices": devices, "shares": c.shares.iter().map(|s| &s.name).collect::<Vec<_>>() })))
}

#[derive(Deserialize)]
pub struct BackupSet {
    share: String,
    dir: String,
}

pub async fn admin_backup_set(State(st): St, Who(w): Who, Json(b): Json<BackupSet>) -> R {
    if !w.is_admin() {
        return Err(ApiErr::forbidden());
    }
    let dir: String = b.dir.split('/').filter(|s| crate::state::valid_name(s)).collect::<Vec<_>>().join("/");
    if dir.is_empty() {
        return Err(ApiErr::bad("資料夾名稱不合法"));
    }
    st.update(|c| {
        if c.share(&b.share).is_none_or(|s|s.private) {
            return Err(ApiErr::bad("請選擇公用分享作為手機備份位置"));
        }
        c.backup = BackupCfg { share: b.share.clone(), dir: dir.clone() };
        Ok(())
    })?;
    st.monitor.log(&w, "設定", format!("手機備份存到 /{}/{}", b.share, dir));
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct DeviceB {
    name: String,
}

pub async fn admin_backup_device(State(st): St, Who(w): Who, Json(b): Json<DeviceB>) -> R {
    if !w.is_admin() {
        return Err(ApiErr::forbidden());
    }
    let name = b.name.trim().to_string();
    if !crate::state::valid_name(&name) || name.chars().count() > 30 {
        return Err(ApiErr::bad("裝置名稱不合法（例：媽媽的 iPhone）"));
    }
    let key = crate::config::random_hex(20);
    st.update(|c| {
        if c.backup.share.is_empty() {
            return Err(ApiErr::bad("請先選擇備份要存到哪個分享"));
        }
        if c.backup_devices.iter().any(|d| d.name == name) {
            return Err(ApiErr(StatusCode::CONFLICT, "已有同名裝置".into()));
        }
        c.backup_devices.push(BackupDevice { name: name.clone(), key_hash: key_hash(&key), created: crate::monitor::now_secs(), last_seen: 0, count: 0 });
        Ok(())
    })?;
    st.monitor.log(&w, "設定", format!("新增備份裝置「{name}」"));
    Ok(Json(json!({ "ok": true, "name": name, "key": key })))
}

pub async fn admin_backup_device_delete(State(st): St, Who(w): Who, Json(b): Json<DeviceB>) -> R {
    if !w.is_admin() {
        return Err(ApiErr::forbidden());
    }
    st.update(|c| {
        c.backup_devices.retain(|d| d.name != b.name);
        Ok(())
    })?;
    st.monitor.log(&w, "設定", format!("移除備份裝置「{}」（已備份的檔案保留）", b.name));
    Ok(Json(json!({ "ok": true })))
}
