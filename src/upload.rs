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
use crate::state::{ApiErr, AppState, resolve, valid_name};
use axum::Json;
use axum::body::Body;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::json;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::AsyncWriteExt;

const STALE: Duration = Duration::from_secs(24 * 3600);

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

struct Target {
    final_path: PathBuf,
    part: PathBuf,
}

fn valid_id(id: &str) -> bool {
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
        resolve(&cfg, w, &full)?
    };
    if r.rel.is_empty() {
        return Err(ApiErr::bad("不能覆蓋分享根目錄"));
    }
    let last_name = parts.last().unwrap().to_string();
    let parent = r.path.parent().unwrap().to_path_buf();
    Ok(Target { part: parent.join(format!(".{last_name}.{id}.hdpart")), final_path: r.path })
}

async fn part_len(p: &Path) -> u64 {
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

pub async fn put(State(st): St, Who(w): Who, Query(q): Query<UploadQ>, body: Body) -> Result<Response, ApiErr> {
    let resumable = q.id.is_some();
    let t = prepare(&st, &w, &q)?;
    if t.final_path.is_dir() {
        return Err(ApiErr(StatusCode::CONFLICT, "已有同名資料夾".into()));
    }
    if q.total.is_some_and(|tot| q.offset > tot) {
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
    if q.offset != cur {
        return Ok((StatusCode::CONFLICT, Json(json!({ "error": "offset", "offset": cur }))).into_response());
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
        let mut stream = body.into_data_stream();
        let mut written: u64 = 0;
        let limit = q.total.map(|tot| tot - cur);
        let mut err = None;
        while let Some(chunk) = stream.next().await {
            match chunk {
                Ok(c) => {
                    written += c.len() as u64;
                    if limit.is_some_and(|l| written > l) {
                        err = Some(std::io::Error::other("資料超過宣告的大小"));
                        break;
                    }
                    out.write_all(&c).await?;
                }
                Err(e) => {
                    err = Some(std::io::Error::other(format!("上傳中斷：{e}")));
                    break;
                }
            }
        }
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

    if q.total.is_some_and(|tot| size < tot) {
        return Ok(Json(json!({ "done": false, "offset": size })).into_response());
    }

    // 完成：決定最終檔名（同名就自動加 (2)）、補上原始修改時間、改名
    let mut target = t.final_path.clone();
    if tokio::fs::try_exists(&target).await.unwrap_or(false) && !(q.overwrite && w.can_write()) {
        target = unique_name(&target);
    }
    if let Some(ms) = q.mtime {
        if let Ok(f) = std::fs::OpenOptions::new().write(true).open(&t.part) {
            let _ = f.set_modified(UNIX_EPOCH + Duration::from_millis(ms));
        }
    }
    tokio::fs::rename(&t.part, &target).await?;
    st.untrack_part(&t.part);
    Ok(Json(json!({
        "done": true,
        "name": target.file_name().unwrap().to_string_lossy(),
        "size": size,
    }))
    .into_response())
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
