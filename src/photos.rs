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

/// 送出縮圖檔（長時間快取：網址裡的檔案變了，縮圖檔名也會不同）
async fn send_thumb(file: PathBuf) -> R<Response> {
    let thumb = tokio::task::spawn_blocking(move || crate::media::thumbnail(&file))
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
    send_thumb(r.path).await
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
}

fn link_dir(st: &AppState, token: &str) -> Result<(Link, PathBuf), ApiErr> {
    let cfg = st.cfg.read().unwrap();
    let l = cfg.links.iter().find(|l| l.token == token).cloned().ok_or_else(|| ApiErr::bad("分享連結不存在或已被取消"))?;
    if l.expires.is_some_and(|e| e < crate::monitor::now_secs()) {
        return Err(ApiErr(StatusCode::GONE, "這個分享連結已經過期".into()));
    }
    let share = cfg.share(&l.share).ok_or_else(|| ApiErr::bad("分享資料夾已被移除"))?;
    let mut p = share.path.clone();
    for seg in l.rel.split('/').filter(|s| !s.is_empty()) {
        p.push(seg);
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
}

pub async fn link_create(State(st): St, Who(w): Who, Json(b): Json<NewLink>) -> R {
    if !w.can_write() {
        return Err(ApiErr::forbidden());
    }
    let r = {
        let cfg = st.cfg.read().unwrap();
        resolve(&cfg, &w, &b.path)?
    };
    if !r.path.is_dir() {
        return Err(ApiErr::bad("只能分享資料夾"));
    }
    let label = if b.label.trim().is_empty() { r.rel.last().cloned().unwrap_or_else(|| r.share.name.clone()) } else { b.label.trim().chars().take(60).collect() };
    let link = Link {
        token: crate::config::random_hex(12),
        share: r.share.name.clone(),
        rel: r.rel.join("/"),
        label,
        by: w.name.clone(),
        created: crate::monitor::now_secs(),
        expires: (b.days > 0).then(|| crate::monitor::now_secs() + b.days as u64 * 86400),
    };
    st.update(|c| {
        c.links.push(link.clone());
        Ok(())
    })?;
    st.monitor.log(&w, "建立分享連結", format!("{}（{}）", b.path, if b.days > 0 { format!("{} 天後過期", b.days) } else { "不過期".into() }));
    let url = format!("{}/s/{}", public_base(&st), link.token);
    Ok(Json(json!({ "ok": true, "link": link, "url": url })))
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
        .map(|l| json!({ "link": l, "expired": l.expires.is_some_and(|e| e < now), "url": format!("{}/s/{}", public_base(&st), l.token) }))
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

fn link_visitor(w: &Ident, l: &Link) -> Ident {
    Ident { name: format!("分享連結「{}」", l.label), ..w.clone() }
}

/// GET /api/s/{token}：公開相簿頁要的資料
pub async fn public_info(State(st): St, AxPath(token): AxPath<String>) -> R {
    let (l, dir) = link_dir(&st, &token)?;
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
        "items": &*items,
        "files": others,
    })))
}

/// GET /s/{token}/f/... 與 /s/{token}/t/...
pub async fn public_file(State(st): St, Who(w): Who, AxPath((token, kind, rest)): AxPath<(String, String, String)>, req: Request) -> R<Response> {
    let (l, dir) = link_dir(&st, &token)?;
    let p = link_file(&dir, &rest)?;
    if !p.is_file() {
        return Err(ApiErr::not_found());
    }
    match kind.as_str() {
        "t" => send_thumb(p).await,
        "f" => {
            let dl = req.uri().query().is_some_and(|q| q.split('&').any(|kv| kv == "dl=1"));
            if dl {
                st.monitor.log(&link_visitor(&w, &l), "下載", format!("/{}/{}/{}", l.share, l.rel, rest));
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
pub async fn public_zip(State(st): St, Who(w): Who, AxPath(token): AxPath<String>) -> R {
    let (l, dir) = link_dir(&st, &token)?;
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
    let mut root = share.path.join(cfg.backup.dir.trim_matches('/'));
    root.push(&dev.name);
    Ok((dev.name.clone(), root))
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
    let device2 = device.clone();
    let result = tokio::task::spawn_blocking(move || -> std::io::Result<(String, bool)> {
        // 檔名：沒給就用時間＋從內容判斷的副檔名
        let mut name = q.name.as_deref().map(clean_name).filter(|n| !n.is_empty()).unwrap_or_default();
        let auto_name = name.is_empty(); // 沒給檔名：等知道拍攝時間後用「拍攝時間」命名
        if auto_name || !name.contains('.') {
            let stem = if auto_name { "photo".to_string() } else { name.clone() };
            name = format!("{stem}.{}", crate::media::sniff_ext(&head));
        }
        if let Some(ms) = q.mtime {
            if let Ok(f) = std::fs::OpenOptions::new().write(true).open(&tmp) {
                let _ = f.set_modified(std::time::UNIX_EPOCH + Duration::from_millis(ms));
            }
        }
        // 依拍攝日期歸檔（EXIF → 影片檔頭 → 修改時間）
        let probe = tmp.with_file_name(format!(".probe-{}", name));
        let _ = std::fs::rename(&tmp, &probe); // 讓副檔名正確，判斷影片 / 照片
        let md = std::fs::metadata(&probe)?;
        let t = st2.media.taken(&probe, &md);
        let dt = chrono::DateTime::from_timestamp(t, 0).map(|d| d.with_timezone(&chrono::Local)).unwrap_or_else(chrono::Local::now);
        if auto_name {
            let ext = name.rsplit_once('.').map(|(_, e)| e.to_string()).unwrap_or_else(|| "bin".into());
            name = format!("{}.{ext}", dt.format("%Y%m%d_%H%M%S"));
        }
        let dir = root.join(dt.format("%Y").to_string()).join(dt.format("%m").to_string());
        std::fs::create_dir_all(&dir)?;
        if let Some(dup) = crate::media::find_duplicate(&st2.media, &dir, &probe) {
            let _ = std::fs::remove_file(&probe);
            return Ok((dup.file_name().unwrap_or_default().to_string_lossy().into_owned(), true));
        }
        let mut dest = dir.join(&name);
        if dest.exists() {
            dest = crate::upload::unique_name(&dest);
        }
        std::fs::rename(&probe, &dest)?;
        let rel = dest.strip_prefix(&root).map(|p| p.to_string_lossy().replace('\\', "/")).unwrap_or(name);
        let _ = &device2;
        Ok((rel, false))
    })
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
        if c.share(&b.share).is_none() {
            return Err(ApiErr::bad("找不到這個分享"));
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
