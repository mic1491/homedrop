//! 附近的 HomeDrop ＋ 多台電腦資料夾同步（Pro）
//!
//! 同步的兩端：
//! - 被同步端（B）：管理員替某個分享產生「同步配對碼」，裡面有網址與一把只能存取該分享的金鑰。
//! - 主動端（A）：貼上配對碼建立同步工作，每分鐘比對一次兩邊的檔案，雙向補齊。
//!
//! 安全設計：
//! - 刪除都先進垃圾桶（兩邊都可以救回來）
//! - 有一邊整個是空的、或這次要刪很多檔案時，先暫停並請使用者確認（例如外接硬碟沒接上）
//! - 兩邊都改過同一個檔案：保留兩份（較舊的改名成「衝突副本」）

use crate::api::{St, Who};
use crate::state::{ApiErr, AppState, valid_name};
use axum::body::Body;
use axum::extract::{Query, Request};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::Json;
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::URL_SAFE_NO_PAD;
const CODE_PREFIX: &str = "HDSYNC1.";
const INTERVAL: Duration = Duration::from_secs(60);
const CHUNK: usize = 8 * 1024 * 1024;

// ───────── 設定 ─────────

/// 被同步端：發出去的同步金鑰
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct SyncKey {
    pub id: String,
    pub label: String,
    pub share: String,
    pub key_hash: String,
    pub created: u64,
    #[serde(default)]
    pub last_seen: u64,
}

/// 主動端：同步工作
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct SyncJob {
    pub id: String,
    /// 本機的分享
    pub share: String,
    pub remote_name: String,
    pub remote_share: String,
    pub urls: Vec<String>,
    #[serde(default)]
    pub ca: Option<String>,
    pub key: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    pub created: u64,
}
fn yes() -> bool {
    true
}

fn key_hash(k: &str) -> String {
    let d = ring::digest::digest(&ring::digest::SHA256, format!("hdsync:{k}").as_bytes());
    d.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

fn now() -> u64 {
    crate::monitor::now_secs()
}

// ───────── 附近的 HomeDrop ─────────

static NEARBY: Mutex<Option<(Instant, Vec<crate::net::Nearby>)>> = Mutex::new(None);

/// GET /api/nearby
pub async fn nearby(axum::extract::State(st): St, Who(w): Who) -> Result<Json<Value>, ApiErr> {
    if !w.signed_in() && !w.guest {
        return Err(ApiErr::unauthorized());
    }
    let me = crate::net::server_id(&st.cfg.read().unwrap().secret);
    let cached = NEARBY.lock().unwrap().as_ref().filter(|(t, _)| t.elapsed() < Duration::from_secs(8)).map(|(_, v)| v.clone());
    let list = match cached {
        Some(v) => v,
        None => {
            let v = tokio::task::spawn_blocking(|| crate::net::browse_nearby(Duration::from_millis(1500))).await.unwrap_or_default();
            *NEARBY.lock().unwrap() = Some((Instant::now(), v.clone()));
            v
        }
    };
    let items: Vec<Value> = list
        .into_iter()
        .filter(|n| n.id != me)
        .map(|n| json!({ "id": n.id, "name": n.name, "url": format!("http://{}:{}", n.ip, n.port), "host": n.host, "version": n.version }))
        .collect();
    Ok(Json(json!({ "items": items })))
}

// ───────── 被同步端：配對碼 ─────────

#[derive(Serialize, Deserialize)]
struct Code {
    /// 依序嘗試的網址
    u: Vec<String>,
    k: String,
    s: String,
    n: String,
    /// HTTPS 時的憑證機構（DER，base64）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ca: Option<String>,
}

#[derive(Deserialize)]
pub struct NewKey {
    share: String,
    #[serde(default)]
    label: String,
}

/// POST /api/admin/sync/key：替一個分享產生同步配對碼
pub async fn admin_key(axum::extract::State(st): St, Who(w): Who, Json(b): Json<NewKey>) -> Result<Json<Value>, ApiErr> {
    if !w.is_admin() {
        return Err(ApiErr::forbidden());
    }
    let key = crate::config::random_hex(24);
    let id = crate::config::random_hex(6);
    let label = if b.label.trim().is_empty() { "另一台電腦".to_string() } else { b.label.trim().chars().take(30).collect() };
    let (name, port, https, hport) = st.update(|c| {
        if c.share(&b.share).is_none_or(|s|s.private) {
            return Err(ApiErr::bad("同步配對只能用公用分享"));
        }
        c.sync_keys.push(SyncKey { id: id.clone(), label: label.clone(), share: b.share.clone(), key_hash: key_hash(&key), created: now(), last_seen: 0 });
        Ok((c.name.clone(), st.port, c.https && st.https_task.lock().unwrap().is_some(), c.https_port()))
    })?;
    let nics = tokio::task::spawn_blocking(crate::net::lan_nics).await.unwrap_or_default();
    let host = format!("{}.local", crate::net::mdns_host(&name));
    let (scheme, p) = if https { ("https", hport) } else { ("http", port) };
    let mut u: Vec<String> = nics.iter().map(|n| format!("{scheme}://{}:{p}", n.ip)).collect();
    u.push(format!("{scheme}://{host}:{p}"));
    let ca = if https { crate::tls::load_or_create_ca().ok().map(|c| base64::engine::general_purpose::STANDARD.encode(c.der())) } else { None };
    let code = Code { u, k: key, s: b.share.clone(), n: name, ca };
    let text = format!("{CODE_PREFIX}{}", B64.encode(serde_json::to_vec(&code).unwrap()));
    st.monitor.log(&w, "設定", format!("產生同步配對碼（{}，給「{label}」）", b.share));
    Ok(Json(json!({ "ok": true, "code": text })))
}

#[derive(Deserialize)]
pub struct IdB {
    id: String,
}

/// POST /api/admin/sync/key/delete
pub async fn admin_key_delete(axum::extract::State(st): St, Who(w): Who, Json(b): Json<IdB>) -> Result<Json<Value>, ApiErr> {
    if !w.is_admin() {
        return Err(ApiErr::forbidden());
    }
    st.update(|c| {
        c.sync_keys.retain(|k| k.id != b.id);
        Ok(())
    })?;
    st.monitor.log(&w, "設定", "移除同步配對".to_string());
    Ok(Json(json!({ "ok": true })))
}

// ───────── 被同步端：同步 API（Authorization: Bearer 金鑰）─────────

fn bearer(h: &HeaderMap) -> Option<String> {
    h.get(header::AUTHORIZATION)?.to_str().ok()?.strip_prefix("Bearer ").map(|s| s.trim().to_string())
}

/// 找出金鑰對應的分享（名稱, 根目錄, 金鑰 id）
fn sync_root(st: &AppState, h: &HeaderMap) -> Result<(String, PathBuf), ApiErr> {
    let key = bearer(h).ok_or_else(|| ApiErr(StatusCode::UNAUTHORIZED, "缺少同步金鑰".into()))?;
    let hh = key_hash(&key);
    let (share, root, id) = {
        let c = st.cfg.read().unwrap();
        let k = c
            .sync_keys
            .iter()
            .find(|k| k.key_hash.len() == hh.len() && k.key_hash.bytes().zip(hh.bytes()).fold(0u8, |a, (x, y)| a | (x ^ y)) == 0)
            .ok_or_else(|| ApiErr(StatusCode::UNAUTHORIZED, "同步配對已被對方移除，請重新配對".into()))?;
        let s = c.share(&k.share).ok_or_else(|| ApiErr(StatusCode::CONFLICT, "對方的分享已被移除".into()))?;
        if s.private {return Err(ApiErr::forbidden());}
        (s.name.clone(), s.path.clone(), k.id.clone())
    };
    // 最後連線時間（每分鐘最多寫一次設定檔）
    let stale = st.cfg.read().unwrap().sync_keys.iter().any(|k| k.id == id && now().saturating_sub(k.last_seen) > 60);
    if stale {
        let _ = st.update(|c| {
            if let Some(k) = c.sync_keys.iter_mut().find(|k| k.id == id) {
                k.last_seen = now();
            }
            Ok(())
        });
    }
    if !root.is_dir() {
        return Err(ApiErr(StatusCode::CONFLICT, "對方的分享資料夾不存在（外接硬碟沒接上？）".into()));
    }
    Ok((share, root))
}

/// 同步用的相對路徑 → 實際路徑（不允許隱藏檔、..、跳出分享）
fn resolve(root: &Path, p: &str) -> Result<(PathBuf, Vec<String>), ApiErr> {
    let parts: Vec<String> = p.split('/').filter(|s| !s.is_empty()).map(String::from).collect();
    if parts.is_empty() || parts.iter().any(|s| !valid_name(s) || s.starts_with('.') || ignored(s)) {
        return Err(ApiErr::bad("路徑不正確"));
    }
    let mut path = root.to_path_buf();
    for s in &parts {
        path.push(s);
    }
    // 不能經由捷徑（symlink）跑出分享
    let canon_root = root.canonicalize()?;
    let mut probe = path.parent().map(Path::to_path_buf).unwrap_or_default();
    while !probe.exists() {
        match probe.parent() {
            Some(pp) => probe = pp.to_path_buf(),
            None => break,
        }
    }
    if !probe.canonicalize().map(|c| c.starts_with(&canon_root)).unwrap_or(false) || path.is_symlink() {
        return Err(ApiErr(StatusCode::FORBIDDEN, "路徑不在分享裡".into()));
    }
    Ok((path, parts))
}

/// 不同步的檔案（系統檔、暫存檔）
pub(crate) fn ignored(name: &str) -> bool {
    let l = name.to_lowercase();
    name.starts_with('.')
        || name.starts_with("~$")
        || l == "thumbs.db"
        || l == "desktop.ini"
        || l.ends_with(".part")
        || l.ends_with(".tmp")
        || l.ends_with(".crdownload")
        || l.ends_with(".download")
        || l == crate::trash::DIR
}

#[derive(Default, Serialize, Deserialize, Clone)]
pub(crate) struct Manifest {
    /// 路徑 → (大小, 修改時間毫秒)
    pub(crate) files: BTreeMap<String, (u64, i64)>,
    pub(crate) dirs: BTreeSet<String>,
}

fn mtime_ms(md: &std::fs::Metadata) -> i64 {
    md.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// 掃描整個資料夾（略過隱藏檔、捷徑、太新還在寫入的檔案）。回傳（清單, 正在寫入中的路徑）
pub(crate) fn scan(root: &Path) -> (Manifest, BTreeSet<String>) {
    let mut m = Manifest::default();
    let mut busy = BTreeSet::new();
    let fresh = (SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as i64) - 3000;
    let mut stack = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, rel)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if ignored(&name) || !valid_name(&name) {
                continue;
            }
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            let r = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
            if ft.is_dir() {
                m.dirs.insert(r.clone());
                stack.push((e.path(), r));
            } else if ft.is_file() {
                let Ok(md) = e.metadata() else { continue };
                let t = mtime_ms(&md);
                if t > fresh {
                    busy.insert(r);
                } else {
                    m.files.insert(r, (md.len(), t));
                }
            }
        }
    }
    (m, busy)
}

/// GET /api/sync/hello
pub async fn api_hello(axum::extract::State(st): St, headers: HeaderMap) -> Result<Json<Value>, ApiErr> {
    let (share, _) = sync_root(&st, &headers)?;
    let c = st.cfg.read().unwrap();
    Ok(Json(json!({ "ok": true, "name": c.name, "share": share, "id": crate::net::server_id(&c.secret), "version": env!("CARGO_PKG_VERSION") })))
}

/// GET /api/sync/manifest
pub async fn api_manifest(axum::extract::State(st): St, headers: HeaderMap) -> Result<Json<Value>, ApiErr> {
    let (_, root) = sync_root(&st, &headers)?;
    let (m, busy) = tokio::task::spawn_blocking(move || scan(&root)).await.map_err(|e| ApiErr::internal(e.to_string()))?;
    Ok(Json(json!({ "files": m.files, "dirs": m.dirs, "busy": busy })))
}

#[derive(Deserialize)]
pub struct PQ {
    p: String,
    #[serde(default)]
    id: String,
    #[serde(default)]
    offset: u64,
    total: Option<u64>,
    mtime: Option<u64>,
}

/// GET /api/sync/file?p=
pub async fn api_get(axum::extract::State(st): St, headers: HeaderMap, Query(q): Query<PQ>) -> Result<Response, ApiErr> {
    let (_, root) = sync_root(&st, &headers)?;
    let (path, _) = resolve(&root, &q.p)?;
    let f = tokio::fs::File::open(&path).await.map_err(|_| ApiErr(StatusCode::NOT_FOUND, "檔案不存在".into()))?;
    let md = f.metadata().await?;
    if !md.is_file() {
        return Err(ApiErr(StatusCode::NOT_FOUND, "不是檔案".into()));
    }
    let active = st.activity();
    let stream = tokio_util::io::ReaderStream::with_capacity(f, 256 * 1024);
    let body = Body::from_stream(futures_util::StreamExt::map(stream, move |c| {
        let _keep = &active;
        c
    }));
    Ok(([(header::CONTENT_LENGTH, md.len().to_string()), ("x-hd-mtime".parse().unwrap(), mtime_ms(&md).to_string())], body).into_response())
}

fn sync_target(root: &Path, q: &PQ) -> Result<(crate::upload::Target, Vec<String>), ApiErr> {
    if !crate::upload::valid_id(&q.id) {
        return Err(ApiErr::bad("id 不正確"));
    }
    let (path, parts) = resolve(root, &q.p)?;
    let stage = root.join(".homedrop-sync");
    Ok((crate::upload::Target { final_path: path, part: stage.join(format!("{}.part", q.id)) }, parts))
}

/// GET /api/sync/file/status?p=&id=
pub async fn api_status(axum::extract::State(st): St, headers: HeaderMap, Query(q): Query<PQ>) -> Result<Json<Value>, ApiErr> {
    let (_, root) = sync_root(&st, &headers)?;
    let (t, _) = sync_target(&root, &q)?;
    Ok(Json(json!({ "offset": crate::upload::part_len(&t.part).await })))
}

/// PUT /api/sync/file?p=&id=&offset=&total=&mtime=
pub async fn api_put(axum::extract::State(st): St, Query(q): Query<PQ>, req: Request) -> Result<Response, ApiErr> {
    let headers = req.headers().clone();
    let (_, root) = sync_root(&st, &headers)?;
    let (t, _) = sync_target(&root, &q)?;
    if q.total.is_none() {
        return Err(ApiErr::bad("缺少檔案大小"));
    }
    if let Some(dir) = t.final_path.parent() {
        tokio::fs::create_dir_all(dir).await?;
    }
    tokio::fs::create_dir_all(t.part.parent().unwrap()).await?;
    let _active = st.activity();
    let opts = crate::upload::Recv { resumable: true, offset: q.offset, total: q.total, mtime: q.mtime, dedup: false, overwrite: true };
    match crate::upload::receive(&st, &t, &opts, &headers, req.into_body()).await? {
        crate::upload::Got::Conflict(cur) => Ok((StatusCode::CONFLICT, Json(json!({ "error": "offset", "offset": cur }))).into_response()),
        crate::upload::Got::Partial(n) => Ok(Json(json!({ "done": false, "offset": n })).into_response()),
        _ => {
            crate::photos::invalidate(&st);
            Ok(Json(json!({ "done": true })).into_response())
        }
    }
}

#[derive(Deserialize)]
pub struct PB {
    p: String,
    #[serde(default)]
    by: String,
}

/// POST /api/sync/delete {p}：移到垃圾桶（資料夾只有空的才刪）
pub async fn api_delete(axum::extract::State(st): St, headers: HeaderMap, Json(b): Json<PB>) -> Result<Json<Value>, ApiErr> {
    let (share, root) = sync_root(&st, &headers)?;
    let (path, parts) = resolve(&root, &b.p)?;
    if !path.exists() {
        return Ok(Json(json!({ "ok": true, "missing": true })));
    }
    if path.is_dir() && std::fs::read_dir(&path).map(|mut d| d.next().is_some()).unwrap_or(true) {
        return Ok(Json(json!({ "ok": false, "not_empty": true })));
    }
    let by = if b.by.is_empty() { "同步".to_string() } else { format!("同步：{}", b.by.chars().take(40).collect::<String>()) };
    let (s2, r2) = (share.clone(), root.clone());
    tokio::task::spawn_blocking(move || crate::trash::move_to_trash(&s2, &r2, &parts, &path, &by)).await.map_err(|e| ApiErr::internal(e.to_string()))??;
    crate::photos::invalidate(&st);
    Ok(Json(json!({ "ok": true })))
}

/// POST /api/sync/mkdir {p}
pub async fn api_mkdir(axum::extract::State(st): St, headers: HeaderMap, Json(b): Json<PB>) -> Result<Json<Value>, ApiErr> {
    let (_, root) = sync_root(&st, &headers)?;
    let (path, _) = resolve(&root, &b.p)?;
    tokio::fs::create_dir_all(&path).await?;
    Ok(Json(json!({ "ok": true })))
}

// ───────── 主動端：同步工作管理 ─────────

#[derive(Serialize, Clone, Default)]
pub struct Status {
    /// idle / running / ok / error / paused
    pub state: String,
    pub message: String,
    pub last_ok: u64,
    pub last_run: u64,
    pub pushed: u64,
    pub pulled: u64,
    pub deleted: u64,
    pub conflicts: u64,
    pub files: u64,
    /// 需要確認才會刪的數量
    pub pending_deletes: u64,
}

static STATUS: Mutex<Option<HashMap<String, Status>>> = Mutex::new(None);
static WAKE: OnceLock<std::sync::mpsc::Sender<(String, bool)>> = OnceLock::new();

fn status_of(id: &str) -> Status {
    STATUS.lock().unwrap().as_ref().and_then(|m| m.get(id).cloned()).unwrap_or_default()
}
fn set_status(id: &str, f: impl FnOnce(&mut Status)) {
    let mut g = STATUS.lock().unwrap();
    let m = g.get_or_insert_with(HashMap::new);
    f(m.entry(id.to_string()).or_default());
}

/// GET /api/admin/sync
pub async fn admin_get(axum::extract::State(st): St, Who(w): Who) -> Result<Json<Value>, ApiErr> {
    if !w.is_admin() {
        return Err(ApiErr::forbidden());
    }
    let c = st.cfg.read().unwrap();
    let jobs: Vec<Value> = c
        .sync_jobs
        .iter()
        .map(|j| json!({ "id": j.id, "share": j.share, "remote_name": j.remote_name, "remote_share": j.remote_share, "enabled": j.enabled, "https": j.ca.is_some(), "status": status_of(&j.id) }))
        .collect();
    let keys: Vec<Value> = c.sync_keys.iter().map(|k| json!({ "id": k.id, "label": k.label, "share": k.share, "created": k.created, "last_seen": k.last_seen })).collect();
    Ok(Json(json!({ "jobs": jobs, "keys": keys, "shares": c.shares.iter().map(|s| &s.name).collect::<Vec<_>>(), "pro": crate::license::active(&c).is_some() })))
}

#[derive(Deserialize)]
pub struct NewJob {
    share: String,
    code: String,
}

fn parse_code(text: &str) -> Result<Code, ApiErr> {
    let t: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    let body = t.strip_prefix(CODE_PREFIX).ok_or_else(|| ApiErr::bad("這不是 HomeDrop 的同步配對碼（應該以 HDSYNC1. 開頭）"))?;
    let raw = B64.decode(body).map_err(|_| ApiErr::bad("配對碼不完整，請重新複製"))?;
    let c: Code = serde_json::from_slice(&raw).map_err(|_| ApiErr::bad("配對碼不完整，請重新複製"))?;
    if c.k.len() < 16 || c.u.is_empty() || c.u.iter().any(|u| !(u.starts_with("http://") || u.starts_with("https://"))) {
        return Err(ApiErr::bad("配對碼內容不正確"));
    }
    Ok(c)
}

/// POST /api/admin/sync/job：貼上配對碼建立同步（Pro）
pub async fn admin_job(axum::extract::State(st): St, Who(w): Who, Json(b): Json<NewJob>) -> Result<Json<Value>, ApiErr> {
    if !w.is_admin() {
        return Err(ApiErr::forbidden());
    }
    if crate::license::active(&st.cfg.read().unwrap()).is_none() {
        return Err(ApiErr(StatusCode::PAYMENT_REQUIRED, "多台電腦資料夾同步是 HomeDrop Pro 的功能".into()));
    }
    let code = parse_code(&b.code)?;
    if st.cfg.read().unwrap().share(&b.share).is_none() {
        return Err(ApiErr::bad("沒有這個分享"));
    }
    // 先試著連線
    let job = SyncJob { id: crate::config::random_hex(6), share: b.share.clone(), remote_name: code.n.clone(), remote_share: code.s.clone(), urls: code.u.clone(), ca: code.ca.clone(), key: code.k.clone(), enabled: true, created: now() };
    let j2 = job.clone();
    let me = crate::net::server_id(&st.cfg.read().unwrap().secret);
    let hello = tokio::task::spawn_blocking(move || Remote::connect(&j2)).await.map_err(|e| ApiErr::internal(e.to_string()))?;
    let remote = hello.map_err(|e| ApiErr(StatusCode::BAD_GATEWAY, e))?;
    if remote.id == me {
        return Err(ApiErr::bad("這是這台電腦自己的配對碼，請到另一台電腦產生"));
    }
    st.update(|c| {
        if c.sync_jobs.iter().any(|x| x.share == job.share && x.key == job.key) {
            return Err(ApiErr(StatusCode::CONFLICT, "已經有這個同步了".into()));
        }
        c.sync_jobs.push(job.clone());
        Ok(())
    })?;
    st.monitor.log(&w, "設定", format!("新增同步：{} ⇄ {}（{}）", job.share, job.remote_name, job.remote_share));
    wake(&job.id, false);
    Ok(Json(json!({ "ok": true, "id": job.id, "remote_name": job.remote_name })))
}

#[derive(Deserialize)]
pub struct JobAct {
    id: String,
    /// run / run_force / pause / resume / delete
    act: String,
}

/// POST /api/admin/sync/job/act
pub async fn admin_job_act(axum::extract::State(st): St, Who(w): Who, Json(b): Json<JobAct>) -> Result<Json<Value>, ApiErr> {
    if !w.is_admin() {
        return Err(ApiErr::forbidden());
    }
    match b.act.as_str() {
        "run" | "run_force" => wake(&b.id, b.act == "run_force"),
        "pause" | "resume" => {
            st.update(|c| {
                if let Some(j) = c.sync_jobs.iter_mut().find(|j| j.id == b.id) {
                    j.enabled = b.act == "resume";
                }
                Ok(())
            })?;
            if b.act == "resume" {
                wake(&b.id, false);
            } else {
                set_status(&b.id, |s| {
                    s.state = "paused".into();
                    s.message = "已暫停".into();
                });
            }
        }
        "delete" => {
            st.update(|c| {
                c.sync_jobs.retain(|j| j.id != b.id);
                Ok(())
            })?;
            let _ = std::fs::remove_file(snapshot_path(&b.id));
            st.monitor.log(&w, "設定", "移除同步".to_string());
        }
        _ => return Err(ApiErr::bad("不明的動作")),
    }
    Ok(Json(json!({ "ok": true })))
}

fn wake(id: &str, force: bool) {
    if let Some(tx) = WAKE.get() {
        let _ = tx.send((id.to_string(), force));
    }
}

// ───────── 主動端：連線 ─────────

struct Remote {
    agent: ureq::Agent,
    base: String,
    key: String,
    id: String,
}

impl Remote {
    fn connect(job: &SyncJob) -> Result<Remote, String> {
        let mut b = ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(4)).timeout_read(Duration::from_secs(120)).timeout_write(Duration::from_secs(120));
        if let Some(ca) = &job.ca {
            let der = base64::engine::general_purpose::STANDARD.decode(ca).map_err(|_| "配對碼裡的憑證不正確".to_string())?;
            let mut roots = rustls::RootCertStore::empty();
            roots.add(rustls::pki_types::CertificateDer::from(der)).map_err(|e| format!("憑證不正確：{e}"))?;
            #[allow(deprecated)]
            let cfg = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
                .with_safe_default_protocol_versions()
                .map_err(|e| e.to_string())?
                .with_root_certificates(roots)
                .with_no_client_auth();
            b = b.tls_config(Arc::new(cfg));
        }
        let agent = b.build();
        let mut last = String::from("連不到對方");
        for base in &job.urls {
            let r = agent.get(&format!("{base}/api/sync/hello")).set("Authorization", &format!("Bearer {}", job.key)).timeout(Duration::from_secs(5)).call();
            match r {
                Ok(resp) => {
                    let v: Value = resp.into_json().map_err(|e| e.to_string())?;
                    return Ok(Remote { agent, base: base.clone(), key: job.key.clone(), id: v["id"].as_str().unwrap_or("").to_string() });
                }
                Err(ureq::Error::Status(code, resp)) => {
                    let msg = resp.into_json::<Value>().ok().and_then(|v| v["error"].as_str().map(String::from)).unwrap_or_else(|| format!("對方回應錯誤 {code}"));
                    if code == 401 || code == 409 {
                        return Err(msg);
                    }
                    last = msg;
                }
                Err(e) => last = format!("連不到「{}」：確認兩台電腦都開著、在同一個網路（{e}）", job.remote_name),
            }
        }
        Err(last)
    }

    fn req(&self, method: &str, path: &str) -> ureq::Request {
        self.agent.request(method, &format!("{}{path}", self.base)).set("Authorization", &format!("Bearer {}", self.key))
    }

    fn err(e: ureq::Error) -> String {
        match e {
            ureq::Error::Status(code, resp) => resp.into_json::<Value>().ok().and_then(|v| v["error"].as_str().map(String::from)).unwrap_or_else(|| format!("對方回應錯誤 {code}")),
            e => format!("連線中斷：{e}"),
        }
    }

    fn manifest(&self) -> Result<(Manifest, BTreeSet<String>), String> {
        let v: Value = self.req("GET", "/api/sync/manifest").call().map_err(Self::err)?.into_json().map_err(|e| e.to_string())?;
        let files: BTreeMap<String, (u64, i64)> = serde_json::from_value(v["files"].clone()).map_err(|e| e.to_string())?;
        let dirs: BTreeSet<String> = serde_json::from_value(v["dirs"].clone()).unwrap_or_default();
        let busy: BTreeSet<String> = serde_json::from_value(v["busy"].clone()).unwrap_or_default();
        Ok((Manifest { files, dirs }, busy))
    }

    fn q(p: &str) -> String {
        percent_encoding::utf8_percent_encode(p, percent_encoding::NON_ALPHANUMERIC).to_string()
    }

    /// 下載到 dest（先寫暫存檔，完成才換上），設定修改時間
    fn pull(&self, rel: &str, dest: &Path, stage: &Path, mtime: i64) -> Result<(), String> {
        std::fs::create_dir_all(stage).map_err(|e| e.to_string())?;
        let tmp = stage.join(format!("{}.part", crate::config::random_hex(8)));
        let res = (|| {
            let resp = self.req("GET", &format!("/api/sync/file?p={}", Self::q(rel))).call().map_err(Self::err)?;
            let mut r = resp.into_reader();
            let mut f = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
            std::io::copy(&mut r, &mut f).map_err(|e| format!("下載中斷：{e}"))?;
            f.sync_all().map_err(|e| e.to_string())?;
            let _ = f.set_modified(UNIX_EPOCH + Duration::from_millis(mtime.max(0) as u64));
            drop(f);
            if let Some(d) = dest.parent() {
                std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
            }
            std::fs::rename(&tmp, dest).map_err(|e| e.to_string())
        })();
        if res.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        res
    }

    /// 分段上傳（中斷了下次會接著傳）
    fn push(&self, rel: &str, src: &Path, size: u64, mtime: i64) -> Result<(), String> {
        let id = {
            let d = ring::digest::digest(&ring::digest::SHA256, format!("{rel}|{size}|{mtime}").as_bytes());
            d.as_ref()[..16].iter().map(|b| format!("{b:02x}")).collect::<String>()
        };
        let qp = Self::q(rel);
        let mut offset: u64 = self
            .req("GET", &format!("/api/sync/file/status?p={qp}&id={id}"))
            .call()
            .ok()
            .and_then(|r| r.into_json::<Value>().ok())
            .and_then(|v| v["offset"].as_u64())
            .unwrap_or(0)
            .min(size);
        let mut f = std::fs::File::open(src).map_err(|e| e.to_string())?;
        let mut buf = vec![0u8; CHUNK];
        loop {
            use std::io::Seek;
            f.seek(std::io::SeekFrom::Start(offset)).map_err(|e| e.to_string())?;
            let want = ((size - offset) as usize).min(CHUNK);
            let mut got = 0;
            while got < want {
                let n = f.read(&mut buf[got..want]).map_err(|e| e.to_string())?;
                if n == 0 {
                    return Err("檔案在上傳時被改動，下次再傳".into());
                }
                got += n;
            }
            let url = format!("/api/sync/file?p={qp}&id={id}&offset={offset}&total={size}&mtime={mtime}");
            match self.req("PUT", &url).set("content-type", "application/octet-stream").send_bytes(&buf[..got]) {
                Ok(resp) => {
                    let v: Value = resp.into_json().map_err(|e| e.to_string())?;
                    if v["done"].as_bool() == Some(true) {
                        return Ok(());
                    }
                    offset = v["offset"].as_u64().ok_or("對方回應不正確")?;
                }
                Err(ureq::Error::Status(409, resp)) => {
                    let v: Value = resp.into_json().unwrap_or_default();
                    offset = v["offset"].as_u64().ok_or("對方忙碌中，下次再傳")?;
                }
                Err(e) => return Err(Self::err(e)),
            }
            if size == 0 {
                return Ok(());
            }
        }
    }

    fn post(&self, path: &str, body: Value) -> Result<Value, String> {
        self.req("POST", path).send_json(body).map_err(Self::err)?.into_json().map_err(|e| e.to_string())
    }
}

// ───────── 主動端：同步引擎 ─────────

fn snapshot_path(id: &str) -> PathBuf {
    crate::config::config_dir().join("sync").join(format!("{id}.json"))
}
fn load_snapshot(id: &str) -> Manifest {
    std::fs::read(snapshot_path(id)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}
fn save_snapshot(id: &str, m: &Manifest) {
    let p = snapshot_path(id);
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let tmp = p.with_extension("tmp");
    if std::fs::write(&tmp, serde_json::to_vec(m).unwrap_or_default()).is_ok() {
        let _ = std::fs::rename(&tmp, &p);
    }
}

/// 同一個檔案嗎（大小相同、修改時間差 2 秒內；FAT 隨身碟只精確到 2 秒）
pub(crate) fn same(a: (u64, i64), b: (u64, i64)) -> bool {
    a.0 == b.0 && (a.1 - b.1).abs() <= 2000
}

fn conflict_name(rel: &str, who: &str) -> String {
    let (dir, file) = rel.rsplit_once('/').map_or(("", rel), |(d, f)| (d, f));
    let (stem, ext) = match file.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, format!(".{e}")),
        _ => (file, String::new()),
    };
    let t = chrono::Local::now().format("%Y-%m-%d %H.%M");
    let who: String = who.chars().filter(|c| !"/\\:*?\"<>|".contains(*c)).take(20).collect();
    let name = format!("{stem}（衝突副本 {who} {t}）{ext}");
    if dir.is_empty() { name } else { format!("{dir}/{name}") }
}

/// 啟動背景同步執行緒
pub fn spawn(st: Arc<AppState>) {
    let (tx, rx) = std::sync::mpsc::channel::<(String, bool)>();
    let _ = WAKE.set(tx);
    std::thread::Builder::new()
        .name("homedrop-sync".into())
        .spawn(move || {
            std::thread::sleep(Duration::from_secs(5));
            let mut next: HashMap<String, Instant> = HashMap::new();
            loop {
                // 等下一個到期的工作，或被「立即同步」叫醒
                let jobs = st.cfg.read().unwrap().sync_jobs.clone();
                let mut forced: Option<(String, bool)> = None;
                let soonest = jobs.iter().filter(|j| j.enabled).map(|j| next.get(&j.id).copied().unwrap_or_else(Instant::now)).min();
                let wait = soonest.map(|t| t.saturating_duration_since(Instant::now())).unwrap_or(Duration::from_secs(3600));
                if let Ok(m) = rx.recv_timeout(wait) {
                    forced = Some(m);
                }
                let jobs = st.cfg.read().unwrap().sync_jobs.clone();
                for j in &jobs {
                    let force = forced.as_ref().filter(|(id, _)| id == &j.id).map(|(_, f)| *f);
                    let due = j.enabled && next.get(&j.id).is_none_or(|t| *t <= Instant::now());
                    if force.is_none() && !due {
                        continue;
                    }
                    if !j.enabled && force.is_none() {
                        continue;
                    }
                    run_job(&st, j, force.unwrap_or(false));
                    next.insert(j.id.clone(), Instant::now() + INTERVAL);
                }
                next.retain(|id, _| jobs.iter().any(|j| &j.id == id));
            }
        })
        .ok();
}

fn run_job(st: &Arc<AppState>, job: &SyncJob, force: bool) {
    let started = now();
    set_status(&job.id, |s| {
        s.state = "running".into();
        s.message = "同步中…".into();
        s.last_run = started;
    });
    let r = sync_once(st, job, force);
    match r {
        Ok(stats) => {
            let changed = stats.pushed + stats.pulled + stats.deleted + stats.conflicts > 0;
            if changed {
                let who = crate::auth::Ident { name: format!("同步：{}", job.remote_name), device: "同步".into(), ..crate::auth::Ident::anonymous() };
                st.monitor.log(&who, "同步", format!("{} ⇄ {}：上傳 {}、下載 {}、刪除 {}{}", job.share, job.remote_name, stats.pushed, stats.pulled, stats.deleted, if stats.conflicts > 0 { format!("、衝突 {}", stats.conflicts) } else { String::new() }));
                crate::photos::invalidate(st);
            }
            set_status(&job.id, |s| {
                *s = Status { state: if stats.errors.is_empty() { "ok".into() } else { "error".into() }, message: stats.errors.first().cloned().unwrap_or_default(), last_ok: if stats.errors.is_empty() { now() } else { s.last_ok }, last_run: started, pending_deletes: 0, ..stats.as_status() };
            });
        }
        Err(SyncErr::NeedConfirm(n)) => set_status(&job.id, |s| {
            s.state = "confirm".into();
            s.message = format!("這次會刪除 {n} 個檔案，為了安全先暫停。如果是你刪的，請按「確認並同步」");
            s.pending_deletes = n;
        }),
        Err(SyncErr::Msg(m)) => set_status(&job.id, |s| {
            s.state = "error".into();
            s.message = m;
        }),
    }
}

enum SyncErr {
    Msg(String),
    NeedConfirm(u64),
}
impl From<String> for SyncErr {
    fn from(s: String) -> Self {
        SyncErr::Msg(s)
    }
}

#[derive(Default)]
struct Stats {
    pushed: u64,
    pulled: u64,
    deleted: u64,
    conflicts: u64,
    files: u64,
    errors: Vec<String>,
}
impl Stats {
    fn as_status(&self) -> Status {
        Status { pushed: self.pushed, pulled: self.pulled, deleted: self.deleted, conflicts: self.conflicts, files: self.files, ..Default::default() }
    }
}

enum Act {
    Push,
    Pull,
    DelLocal,
    DelRemote,
    /// 兩邊都改過：較舊的那份改名保留
    Conflict { remote_newer: bool },
}

fn sync_once(st: &Arc<AppState>, job: &SyncJob, force: bool) -> Result<Stats, SyncErr> {
    let (root, my_name) = {
        let c = st.cfg.read().unwrap();
        if crate::license::active(&c).is_none() {
            return Err(SyncErr::Msg("需要 HomeDrop Pro 才能繼續同步".into()));
        }
        let s = c.share(&job.share).ok_or_else(|| SyncErr::Msg("本機的分享已被移除".into()))?;
        (s.path.clone(), c.name.clone())
    };
    if !root.is_dir() {
        return Err(SyncErr::Msg("本機的分享資料夾不存在（外接硬碟沒接上？）".into()));
    }
    let remote = Remote::connect(job)?;
    let r2 = root.clone();
    let (local, lbusy) = scan(&r2);
    let (rem, rbusy) = remote.manifest()?;
    let base = load_snapshot(&job.id);

    // 安全：之前同步過，但現在有一邊整個是空的 → 多半是硬碟沒接上，不要把另一邊刪光
    if !base.files.is_empty() && (local.files.is_empty() || rem.files.is_empty()) && !force {
        return Err(SyncErr::Msg(if local.files.is_empty() { "本機資料夾是空的，為了安全先暫停同步（外接硬碟沒接上？）".into() } else { format!("「{}」那邊是空的，為了安全先暫停同步", job.remote_name) }));
    }

    // 決定每個檔案要做什麼
    let mut plan: Vec<(String, Act)> = Vec::new();
    let all: BTreeSet<&String> = local.files.keys().chain(rem.files.keys()).chain(base.files.keys()).collect();
    for p in all {
        if lbusy.contains(p) || rbusy.contains(p) {
            continue; // 還在寫入，下次再說
        }
        let (l, r, b) = (local.files.get(p).copied(), rem.files.get(p).copied(), base.files.get(p).copied());
        let act = match (l, r) {
            (Some(l), Some(r)) => {
                if same(l, r) {
                    None
                } else {
                    let lc = b.is_none_or(|b| !same(l, b));
                    let rc = b.is_none_or(|b| !same(r, b));
                    match (lc, rc) {
                        (true, false) => Some(Act::Push),
                        (false, true) => Some(Act::Pull),
                        _ => Some(Act::Conflict { remote_newer: r.1 > l.1 }),
                    }
                }
            }
            (Some(l), None) => match b {
                Some(b) if same(l, b) => Some(Act::DelLocal),
                _ => Some(Act::Push),
            },
            (None, Some(r)) => match b {
                Some(b) if same(r, b) => Some(Act::DelRemote),
                _ => Some(Act::Pull),
            },
            (None, None) => None,
        };
        if let Some(a) = act {
            plan.push((p.clone(), a));
        }
    }
    let dels = plan.iter().filter(|(_, a)| matches!(a, Act::DelLocal | Act::DelRemote)).count() as u64;
    if !force && dels > 20 && dels * 3 > base.files.len() as u64 {
        return Err(SyncErr::NeedConfirm(dels));
    }

    let mut stats = Stats::default();
    let mut new_base = Manifest::default();
    // 沒動到的：兩邊一樣的直接記下
    for (p, l) in &local.files {
        if rem.files.get(p).is_some_and(|r| same(*l, *r)) {
            new_base.files.insert(p.clone(), *l);
        }
    }
    let stage = root.join(".homedrop-sync");
    let by = format!("同步：{}", job.remote_name);
    let local_path = |p: &str| -> PathBuf {
        let mut x = root.clone();
        for s in p.split('/') {
            x.push(s);
        }
        x
    };
    let fail = |stats: &mut Stats, p: &str, e: String| {
        if stats.errors.len() < 5 {
            stats.errors.push(format!("{p}：{e}"));
        }
    };
    for (p, act) in plan {
        match act {
            Act::Push => {
                let (size, mt) = local.files[&p];
                match remote.push(&p, &local_path(&p), size, mt) {
                    Ok(()) => {
                        stats.pushed += 1;
                        new_base.files.insert(p, (size, mt));
                    }
                    Err(e) => fail(&mut stats, &p, e),
                }
            }
            Act::Pull => {
                let (size, mt) = rem.files[&p];
                match remote.pull(&p, &local_path(&p), &stage, mt) {
                    Ok(()) => {
                        stats.pulled += 1;
                        new_base.files.insert(p, (size, mt));
                    }
                    Err(e) => fail(&mut stats, &p, e),
                }
            }
            Act::DelLocal => {
                let path = local_path(&p);
                let parts: Vec<String> = p.split('/').map(String::from).collect();
                match crate::trash::move_to_trash(&job.share, &root, &parts, &path, &by) {
                    Ok(_) => stats.deleted += 1,
                    Err(e) => {
                        fail(&mut stats, &p, e.to_string());
                        if let Some(b) = base.files.get(&p) {
                            new_base.files.insert(p, *b);
                        }
                    }
                }
            }
            Act::DelRemote => match remote.post("/api/sync/delete", json!({ "p": p, "by": my_name })) {
                Ok(_) => stats.deleted += 1,
                Err(e) => {
                    fail(&mut stats, &p, e);
                    if let Some(b) = base.files.get(&p) {
                        new_base.files.insert(p, *b);
                    }
                }
            },
            Act::Conflict { remote_newer } => {
                let (l, r) = (local.files[&p], rem.files[&p]);
                let res: Result<(), String> = (|| {
                    if remote_newer {
                        // 本機的較舊：改名保留，拿對方的版本，再把衝突副本傳過去
                        let cname = conflict_name(&p, &my_name);
                        std::fs::rename(local_path(&p), local_path(&cname)).map_err(|e| e.to_string())?;
                        remote.pull(&p, &local_path(&p), &stage, r.1)?;
                        remote.push(&cname, &local_path(&cname), l.0, l.1)?;
                        new_base.files.insert(p.clone(), r);
                        new_base.files.insert(cname, l);
                    } else {
                        // 對方的較舊：下載成衝突副本，再把本機版本傳過去
                        let cname = conflict_name(&p, &job.remote_name);
                        remote.pull(&p, &local_path(&cname), &stage, r.1)?;
                        remote.push(&cname, &local_path(&cname), r.0, r.1)?;
                        remote.push(&p, &local_path(&p), l.0, l.1)?;
                        new_base.files.insert(p.clone(), l);
                        new_base.files.insert(cname, r);
                    }
                    Ok(())
                })();
                match res {
                    Ok(()) => stats.conflicts += 1,
                    Err(e) => fail(&mut stats, &p, e),
                }
            }
        }
    }

    // 資料夾（含空資料夾）
    let has_files_under = |files: &BTreeMap<String, (u64, i64)>, d: &str| {
        let pre = format!("{d}/");
        files.keys().any(|k| k.starts_with(&pre))
    };
    let dirs: BTreeSet<&String> = local.dirs.iter().chain(rem.dirs.iter()).chain(base.dirs.iter()).collect();
    // 由深到淺處理，刪除時子資料夾先刪
    let mut dirs: Vec<&String> = dirs.into_iter().collect();
    dirs.sort_by_key(|d| std::cmp::Reverse(d.matches('/').count()));
    for d in dirs {
        let (l, r, b) = (local.dirs.contains(d), rem.dirs.contains(d), base.dirs.contains(d));
        match (l, r) {
            (true, true) => {
                new_base.dirs.insert(d.clone());
            }
            (true, false) if b && !has_files_under(&new_base.files, d) => {
                // 對方刪掉了，本機也是空的 → 刪
                let path = local_path(d);
                if std::fs::read_dir(&path).map(|mut x| x.next().is_none()).unwrap_or(false) {
                    let parts: Vec<String> = d.split('/').map(String::from).collect();
                    let _ = crate::trash::move_to_trash(&job.share, &root, &parts, &path, &by);
                }
            }
            (true, false) => {
                if remote.post("/api/sync/mkdir", json!({ "p": d })).is_ok() {
                    new_base.dirs.insert(d.clone());
                }
            }
            (false, true) if b && !has_files_under(&new_base.files, d) => {
                let _ = remote.post("/api/sync/delete", json!({ "p": d, "by": my_name }));
            }
            (false, true) => {
                if std::fs::create_dir_all(local_path(d)).is_ok() {
                    new_base.dirs.insert(d.clone());
                }
            }
            (false, false) => {}
        }
    }
    // 檔案所在的資料夾也算
    for k in new_base.files.keys().cloned().collect::<Vec<_>>() {
        let mut cur = k.as_str();
        while let Some((d, _)) = cur.rsplit_once('/') {
            new_base.dirs.insert(d.to_string());
            cur = d;
        }
    }
    let _ = std::fs::remove_dir(&stage);
    stats.files = new_base.files.len() as u64;
    save_snapshot(&job.id, &new_base);
    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn conflict_names() {
        let n = conflict_name("a/報告.docx", "小明的筆電");
        assert!(n.starts_with("a/報告（衝突副本 小明的筆電 ") && n.ends_with("）.docx"), "{n}");
        assert!(conflict_name("README", "x").starts_with("README（衝突副本 x "));
    }
    #[test]
    fn ignore_rules() {
        assert!(ignored(".DS_Store") && ignored("~$報告.docx") && ignored("a.part") && ignored(crate::trash::DIR));
        assert!(!ignored("報告.docx"));
    }
}
