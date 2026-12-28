//! 可續傳的分段上傳。
//!
//! 用戶端為每個檔案產生固定的上傳 id（由目的地、檔名、大小、修改時間算出），
//! 暫存檔放在目標旁邊：`.檔名.<id>.hdpart`。
//!
//!   GET /api/upload?path=資料夾&name=檔名&id=xxx      → {"offset": 已收到的位元組}
//!   PUT /api/upload?path=…&name=…&id=…&offset=N&total=T  （本體是從 N 開始的一段）
//!       → {"done": false, "offset": 新位置} 或 {"done": true, "name": 最終檔名, "size": T}
//!       offset 對不上時回 409 + {"offset": 伺服器上的位置}，用戶端照著接續。
//!
//! 不帶 id 時是一次傳完的舊式上傳（給 curl 等工具用），失敗不留暫存檔。
//! 網路中斷時已寫入的部分會保留（它一定是檔案正確的開頭），下次從那裡接續。
//! 超過 24 小時沒動的暫存檔會自動清掉。

use crate::api::{St, Who};
use crate::state::{ApiErr, AppState, resolve_rw, valid_name};
use axum::Json;
use axum::body::Body;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::json;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio_util::io::StreamReader;

const STALE: Duration = Duration::from_secs(24 * 3600);
/// 上傳中這麼久沒收到任何資料，就當作斷線（已收到的部分會保留，可續傳）
const BODY_IDLE: Duration = Duration::from_secs(20);

#[derive(Deserialize)]
pub struct UploadQ {
    /// 目標資料夾（虛擬路徑）
    path: String,
    /// 檔名，可含子資料夾（拖拉整個資料夾時）："照片/2024/a.jpg"
    name: String,
    /// 續傳 id（16–64 個十六進位字元）
    id: Option<String>,
    #[serde(default)]
    offset: u64,
    total: Option<u64>,
    #[serde(default)]
    overwrite: bool,
    /// 原始修改時間（毫秒）
    mtime: Option<u64>,
}

pub struct Target {
    pub final_path: PathBuf,
    pub part: PathBuf,
}

pub fn valid_id(id: &str) -> bool {
    (16..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_hexdigit())
}

fn prepare(st: &AppState, w: &crate::auth::Ident, q: &UploadQ) -> Result<Target, ApiErr> {
    if !w.can_upload() {
        return Err(if w.signed_in() || w.guest { ApiErr::forbidden() } else { ApiErr::unauthorized() });
    }
    let parts: Vec<&str> = q.name.split('/').filter(|s| !s.is_empty()).collect();
    if parts.is_empty() || !parts.iter().all(|p| valid_name(p)) {
        return Err(ApiErr::bad("檔名不合法"));
    }
    let id = match &q.id {
        Some(id) if valid_id(id) => id.to_lowercase(),
        Some(_) => return Err(ApiErr::bad("上傳 id 不合法")),
        None => crate::config::random_hex(8),
    };
    let full = format!("{}/{}", q.path.trim_end_matches('/'), parts.join("/"));
    let r = {
        let cfg = st.cfg.read().unwrap();
        resolve_rw(&cfg, w, &full)?
    };
    if r.rel.is_empty() {
        return Err(ApiErr::bad("不能覆蓋分享根目錄"));
    }
    let last_name = parts.last().unwrap().to_string();
    let parent = r.path.parent().unwrap().to_path_buf();
    Ok(Target { part: parent.join(format!(".{last_name}.{id}.hdpart")), final_path: r.path })
}

pub async fn part_len(p: &Path) -> u64 {
    tokio::fs::metadata(p).await.map(|m| m.len()).unwrap_or(0)
}

/// GET：查詢已上傳到哪裡
pub async fn status(State(st): St, Who(w): Who, Query(q): Query<UploadQ>) -> Result<Json<serde_json::Value>, ApiErr> {
    if q.id.is_none() {
        return Err(ApiErr::bad("缺少 id"));
    }
    let t = prepare(&st, &w, &q)?;
    Ok(Json(json!({ "offset": part_len(&t.part).await })))
}

/// 同一個暫存檔同時只能有一個請求在寫
struct PartLock {
    st: Arc<AppState>,
    path: PathBuf,
}
impl Drop for PartLock {
    fn drop(&mut self) {
        self.st.parts_busy.lock().unwrap().remove(&self.path);
    }
}

pub async fn put(
    State(st): St,
    Who(w): Who,
    Query(q): Query<UploadQ>,
    headers: HeaderMap,
    body: Body,
) -> Result<Response, ApiErr> {
    let t = prepare(&st, &w, &q)?;
    let opts = Recv { resumable: q.id.is_some(), offset: q.offset, total: q.total, mtime: q.mtime, dedup: !q.overwrite, overwrite: q.overwrite && w.can_write() };
    match receive(&st, &t, &opts, &headers, body).await? {
        Got::Conflict(cur) => Ok((StatusCode::CONFLICT, Json(json!({ "error": "offset", "offset": cur }))).into_response()),
        Got::Partial(n) => Ok(Json(json!({ "done": false, "offset": n })).into_response()),
        Got::Duplicate { name, size } => Ok(Json(json!({ "done": true, "duplicate": true, "name": name, "size": size })).into_response()),
        Got::Done { path, size } => {
            st.monitor.log(&w, "上傳", format!("{}/{}（{}）", q.path.trim_end_matches('/'), q.name, human(size)));
            crate::photos::invalidate(&st);
            Ok(Json(json!({ "done": true, "name": path.file_name().unwrap().to_string_lossy(), "size": size })).into_response())
        }
    }
}

/// 寫入一段的選項
pub struct Recv {
    pub resumable: bool,
    pub offset: u64,
    pub total: Option<u64>,
    pub mtime: Option<u64>,
    /// 同資料夾已有一模一樣的檔案就跳過
    pub dedup: bool,
    /// 同名時覆蓋（否則自動改名為「(2)」）
    pub overwrite: bool,
}

pub enum Got {
    /// offset 對不上，請從這裡接續
    Conflict(u64),
    /// 還沒傳完，目前收到這裡
    Partial(u64),
    Duplicate { name: String, size: u64 },
    Done { path: PathBuf, size: u64 },
}

/// 寫入一段上傳資料；傳完時把暫存檔改成正式檔名
pub async fn receive(st: &Arc<AppState>, t: &Target, o: &Recv, headers: &HeaderMap, body: Body) -> Result<Got, ApiErr> {
    let gzip = is_gzip(headers);
    let resumable = o.resumable;
    if t.final_path.is_dir() {
        return Err(ApiErr(StatusCode::CONFLICT, "已有同名資料夾".into()));
    }
    if o.total.is_some_and(|tot| o.offset > tot) {
        return Err(ApiErr::bad("offset 超過檔案大小"));
    }
    let parent = t.part.parent().unwrap().to_path_buf();
    tokio::fs::create_dir_all(&parent).await?;

    if !st.parts_busy.lock().unwrap().insert(t.part.clone()) {
        return Err(ApiErr(StatusCode::CONFLICT, "這個檔案正在由另一個連線上傳".into()));
    }
    let _lock = PartLock { st: st.clone(), path: t.part.clone() };
    let _active = st.activity();

    let cur = if resumable { part_len(&t.part).await } else { 0 };
    if o.offset != cur {
        return Ok(Got::Conflict(cur));
    }
    if resumable {
        st.track_part(&t.part);
    }

    let res = async {
        let file = tokio::fs::OpenOptions::new()
            .create(true)
            .append(resumable)
            .write(true)
            .truncate(!resumable)
            .open(&t.part)
            .await?;
        let mut out = tokio::io::BufWriter::with_capacity(512 * 1024, file);
        let mut reader = body_reader(body, gzip);
        let limit = o.total.map(|tot| tot - cur);
        let (written, err) = copy_limited(&mut reader, &mut out, limit).await;
        // 就算中斷，也把已收到的部分確實寫進磁碟，下次從這裡接續
        out.flush().await?;
        let f = out.into_inner();
        f.sync_data().await?;
        drop(f);
        if let Some(e) = err {
            return Err(e);
        }
        Ok::<u64, std::io::Error>(cur + written)
    }
    .await;

    let size = match res {
        Ok(n) => n,
        Err(e) => {
            if !resumable || e.to_string().contains("超過") {
                let _ = tokio::fs::remove_file(&t.part).await;
                st.untrack_part(&t.part);
            }
            if e.to_string().contains("超過") {
                return Err(ApiErr::bad(e.to_string()));
            }
            return Err(e.into());
        }
    };

    if o.total.is_some_and(|tot| size < tot) {
        return Ok(Got::Partial(size));
    }

    // 完成：決定最終檔名（同名就自動加 (2)）、補上原始修改時間、改名
    let mut target = t.final_path.clone();
    if o.dedup {
        let (st2, dir, part) = (st.clone(), t.final_path.parent().unwrap().to_path_buf(), t.part.clone());
        let dup = tokio::task::spawn_blocking(move || crate::media::find_duplicate(&st2.media, &dir, &part)).await.ok().flatten();
        if let Some(d) = dup {
            let _ = tokio::fs::remove_file(&t.part).await;
            st.untrack_part(&t.part);
            return Ok(Got::Duplicate { name: d.file_name().unwrap_or_default().to_string_lossy().into_owned(), size });
        }
    }
    if tokio::fs::try_exists(&target).await.unwrap_or(false) && !o.overwrite {
        target = unique_name(&target);
    }
    if let Some(ms) = o.mtime {
        if let Ok(f) = std::fs::OpenOptions::new().write(true).open(&t.part) {
            let _ = f.set_modified(UNIX_EPOCH + Duration::from_millis(ms));
        }
    }
    tokio::fs::rename(&t.part, &target).await?;
    st.untrack_part(&t.part);
    Ok(Got::Done { path: target, size })
}

/// a.jpg → a (2).jpg → a (3).jpg …
pub fn unique_name(p: &Path) -> PathBuf {
    let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = p.extension().map(|s| format!(".{}", s.to_string_lossy())).unwrap_or_default();
    (2..)
        .map(|i| p.with_file_name(format!("{stem} ({i}){ext}")))
        .find(|c| !c.exists())
        .unwrap()
}

// ───────── 暫存檔登記與清理 ─────────

fn registry_path() -> PathBuf {
    crate::config::config_dir().join("uploads.json")
}

pub fn load_registry() -> HashMap<PathBuf, SystemTime> {
    let list: Vec<PathBuf> = std::fs::read(registry_path())
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    list.into_iter()
        .filter_map(|p| {
            let t = std::fs::metadata(&p).and_then(|m| m.modified()).ok()?;
            Some((p, t))
        })
        .collect()
}

pub fn save_registry(map: &HashMap<PathBuf, SystemTime>) {
    let list: Vec<&PathBuf> = map.keys().collect();
    if let Ok(b) = serde_json::to_vec(&list) {
        let tmp = registry_path().with_extension("json.tmp");
        if std::fs::write(&tmp, b).is_ok() {
            let _ = std::fs::rename(&tmp, registry_path());
        }
    }
}

/// 每小時清掉超過 24 小時沒動的暫存檔
pub fn spawn_cleanup(st: Arc<AppState>) {
    tokio::spawn(async move {
        loop {
            let now = SystemTime::now();
            let stale: Vec<PathBuf> = {
                let busy = st.parts_busy.lock().unwrap().clone();
                st.parts
                    .lock()
                    .unwrap()
                    .iter()
                    .filter(|(p, t)| !busy.contains(*p) && now.duration_since(**t).unwrap_or_default() > STALE)
                    .map(|(p, _)| p.clone())
                    .collect()
            };
            for p in stale {
                let _ = tokio::fs::remove_file(&p).await;
                st.untrack_part(&p);
            }
            tokio::time::sleep(Duration::from_secs(3600)).await;
        }
    });
}

// ───────── 共用：讀取請求本體（可選 gzip） ─────────

/// 用戶端把這段先 gzip 壓過再送（只有文字類等壓得動的檔案才會這樣做）
fn is_gzip(h: &HeaderMap) -> bool {
    h.get("x-hd-encoding").is_some_and(|v| v == "gzip")
}

fn body_reader(body: Body, gzip: bool) -> Box<dyn AsyncRead + Send + Unpin> {
    // 手機斷線或鎖螢幕時，連線可能「看起來還在」卻不再有資料；放著會一直占住檔案，擋掉手機的重試
    let stream = futures_util::stream::unfold(Some(body.into_data_stream()), |s| async move {
        let mut s = s?;
        match tokio::time::timeout(BODY_IDLE, s.next()).await {
            Ok(Some(Ok(b))) => Some((Ok(b), Some(s))),
            Ok(Some(Err(e))) => Some((Err(std::io::Error::other(format!("上傳中斷：{e}"))), None)),
            Ok(None) => None,
            Err(_) => Some((Err(std::io::Error::other("上傳中斷：太久沒有收到資料")), None)),
        }
    });
    let raw = StreamReader::new(Box::pin(stream));
    if gzip {
        Box::new(async_compression::tokio::bufread::GzipDecoder::new(raw))
    } else {
        Box::new(raw)
    }
}

/// 複製資料並檢查上限（擋解壓縮炸彈與超量資料）。回傳 (寫入量, 錯誤)
async fn copy_limited<R, W>(r: &mut R, w: &mut W, limit: Option<u64>) -> (u64, Option<std::io::Error>)
where
    R: AsyncRead + Unpin + ?Sized,
    W: AsyncWrite + Unpin,
{
    let mut buf = vec![0u8; 256 * 1024];
    let mut written = 0u64;
    loop {
        let n = match r.read(&mut buf).await {
            Ok(0) => return (written, None),
            Ok(n) => n,
            Err(e) => return (written, Some(e)),
        };
        if limit.is_some_and(|l| written + n as u64 > l) {
            return (written, Some(std::io::Error::other("資料超過宣告的大小")));
        }
        if let Err(e) = w.write_all(&buf[..n]).await {
            return (written, Some(e));
        }
        written += n as u64;
    }
}

// ───────── 小檔案批次上傳 ─────────
//
//   PUT /api/upload-batch?path=資料夾&id=批次id   （可加 x-hd-encoding: gzip）
//   本體 = 重複 [4 位元組 LE 長度][JSON {"name","size","mtime"}][size 位元組內容]
//   → {"done": [{"name": 原始名稱, "saved": 最終檔名}], "failed": [{"name", "error"}]}
//
// 同一個批次 id 重送時（網路斷線重試），已完成的檔案會被略過，不會出現重複的 (2)。

#[derive(Deserialize)]
pub struct BatchQ {
    path: String,
    id: String,
}

#[derive(Deserialize)]
struct BatchHead {
    name: String,
    size: u64,
    mtime: Option<u64>,
}

const BATCH_TTL: Duration = Duration::from_secs(3600);

pub async fn batch(
    State(st): St,
    Who(w): Who,
    Query(q): Query<BatchQ>,
    headers: HeaderMap,
    body: Body,
) -> Result<Json<serde_json::Value>, ApiErr> {
    if !w.can_upload() {
        return Err(if w.signed_in() || w.guest { ApiErr::forbidden() } else { ApiErr::unauthorized() });
    }
    if !valid_id(&q.id) {
        return Err(ApiErr::bad("批次 id 不合法"));
    }
    let _active = st.activity();
    let already: std::collections::HashSet<String> = {
        let mut b = st.batches.lock().unwrap();
        b.retain(|_, (t, _)| t.elapsed() < BATCH_TTL);
        b.get(&q.id).map(|(_, s)| s.keys().cloned().collect()).unwrap_or_default()
    };
    let mut reader = body_reader(body, is_gzip(&headers));
    let mut done = Vec::new();
    let mut failed = Vec::new();
    // 先把之前已完成的回報回去
    if let Some((_, prev)) = st.batches.lock().unwrap().get(&q.id) {
        for (n, saved) in prev {
            done.push(json!({ "name": n, "saved": saved }));
        }
    }

    loop {
        let mut lenb = [0u8; 4];
        match reader.read_exact(&mut lenb).await {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e.into()),
        }
        let hl = u32::from_le_bytes(lenb) as usize;
        if hl == 0 || hl > 8192 {
            return Err(ApiErr::bad("批次格式錯誤"));
        }
        let mut hb = vec![0u8; hl];
        reader.read_exact(&mut hb).await?;
        let head: BatchHead = serde_json::from_slice(&hb).map_err(|_| ApiErr::bad("批次格式錯誤"))?;

        // 已完成或不合法的檔案：讀掉它的內容後略過
        let skip = |reason: Option<String>| (reason, head.size);
        let prepared = if already.contains(&head.name) {
            Err(skip(None))
        } else {
            let uq = UploadQ {
                path: q.path.clone(),
                name: head.name.clone(),
                id: None,
                offset: 0,
                total: Some(head.size),
                overwrite: false,
                mtime: head.mtime,
            };
            prepare(&st, &w, &uq).map_err(|e| skip(Some(e.1)))
        };
        let t = match prepared {
            Ok(t) if !t.final_path.is_dir() => t,
            Ok(_) => {
                discard(&mut reader, head.size).await?;
                failed.push(json!({ "name": head.name, "error": "已有同名資料夾" }));
                continue;
            }
            Err((reason, size)) => {
                discard(&mut reader, size).await?;
                if let Some(r) = reason {
                    failed.push(json!({ "name": head.name, "error": r }));
                }
                continue;
            }
        };

        let parent = t.part.parent().unwrap().to_path_buf();
        tokio::fs::create_dir_all(&parent).await?;
        let file = tokio::fs::File::create(&t.part).await?;
        let mut out = tokio::io::BufWriter::with_capacity(256 * 1024, file);
        let mut take = (&mut reader).take(head.size);
        let (n, err) = copy_limited(&mut take, &mut out, Some(head.size)).await;
        let flushed = out.flush().await;
        if err.is_some() || flushed.is_err() || n != head.size {
            drop(out);
            let _ = tokio::fs::remove_file(&t.part).await;
            return Err(err.unwrap_or_else(|| std::io::Error::other("上傳中斷")).into());
        }
        let f = out.into_inner();
        f.sync_data().await?;
        drop(f);
        let mut target = t.final_path.clone();
        if tokio::fs::try_exists(&target).await.unwrap_or(false) {
            target = unique_name(&target);
        }
        if let Some(ms) = head.mtime {
            if let Ok(f) = std::fs::OpenOptions::new().write(true).open(&t.part) {
                let _ = f.set_modified(UNIX_EPOCH + Duration::from_millis(ms));
            }
        }
        tokio::fs::rename(&t.part, &target).await?;
        let saved = target.file_name().unwrap().to_string_lossy().into_owned();
        st.monitor.log(&w, "上傳", format!("{}/{}（{}）", q.path.trim_end_matches('/'), head.name, human(head.size)));
        st.batches
            .lock()
            .unwrap()
            .entry(q.id.clone())
            .or_insert_with(|| (std::time::Instant::now(), HashMap::new()))
            .1
            .insert(head.name.clone(), saved.clone());
        done.push(json!({ "name": head.name, "saved": saved }));
    }
    Ok(Json(json!({ "done": done, "failed": failed })))
}

async fn discard<R: AsyncRead + Unpin + ?Sized>(r: &mut R, n: u64) -> std::io::Result<()> {
    let copied = tokio::io::copy(&mut r.take(n), &mut tokio::io::sink()).await?;
    if copied != n {
        return Err(std::io::Error::other("上傳中斷"));
    }
    Ok(())
}

pub fn human(b: u64) -> String {
    let u = ["B", "KB", "MB", "GB", "TB"];
    let mut v = b as f64;
    let mut i = 0;
    while v >= 1024.0 && i < u.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 { format!("{b} B") } else { format!("{v:.1} {}", u[i]) }
}
