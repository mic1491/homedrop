//! 網頁版「備份照片」：登入的人在手機網頁選照片，
//! 依拍攝日期存到「備份分享 / 備份資料夾 / 帳號名稱 / 年 / 月」，重複的自動跳過。
//! 上傳沿用分段續傳（斷線、切出網頁再回來都能接著傳）。

use crate::api::{St, Who};
use crate::state::{ApiErr, AppState};
use crate::upload::{Got, Recv, Target};
use axum::body::Body;
use axum::extract::Query;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::io::AsyncReadExt;

/// 這個帳號的備份資料夾
fn user_root(st: &AppState, w: &crate::auth::Ident) -> Result<PathBuf, ApiErr> {
    if !w.signed_in() {
        return Err(ApiErr(StatusCode::UNAUTHORIZED, "請先登入，才能備份照片".into()));
    }
    if !w.can_upload() {
        return Err(ApiErr(StatusCode::FORBIDDEN, "這個帳號沒有上傳權限，請管理員改成「可編輯」".into()));
    }
    let cfg = st.cfg.read().unwrap();
    let share = cfg.share(&cfg.backup.share).ok_or_else(|| ApiErr(StatusCode::CONFLICT, "管理員還沒設定備份要存到哪裡（設定 → 手機自動備份）".into()))?;
    if share.private || !w.can_see(share) {return Err(ApiErr::forbidden());}
    if !crate::state::valid_name(&w.name) {
        return Err(ApiErr::bad("帳號名稱不能當資料夾名稱"));
    }
    let rel=format!("{}/{}",cfg.backup.dir.trim_matches('/'),w.name);
    crate::state::check_dav_path(&share.path,&rel)?;
    Ok(share.path.join(rel))
}

#[derive(Deserialize)]
pub struct Q {
    name: String,
    id: String,
    #[serde(default)]
    offset: u64,
    total: Option<u64>,
    mtime: Option<u64>,
}

fn target(root: &Path, q: &Q) -> Result<Target, ApiErr> {
    if !crate::upload::valid_id(&q.id) {
        return Err(ApiErr::bad("id 不正確"));
    }
    let base = q.name.rsplit(['/', '\\']).next().unwrap_or("").trim();
    let ext = Path::new(base).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let ext: String = ext.chars().filter(|c| c.is_ascii_alphanumeric()).take(8).collect();
    let stage = root.join(".hdweb");
    Ok(Target {
        final_path: stage.join(if ext.is_empty() { q.id.clone() } else { format!("{}.{ext}", q.id) }),
        part: stage.join(format!("{}.part", q.id)),
    })
}

/// GET /api/webbackup/info：備份到哪、上次備份到哪一天
pub async fn info(axum::extract::State(st): St, Who(w): Who) -> Result<Json<serde_json::Value>, ApiErr> {
    let root = match user_root(&st, &w) {
        Ok(r) => r,
        Err(ApiErr(code, msg)) if code == StatusCode::CONFLICT => return Ok(Json(json!({ "ready": false, "error": msg }))),
        Err(e) => return Err(e),
    };
    let st2 = st.clone();
    let r2 = root.clone();
    let (last, count) = tokio::task::spawn_blocking(move || newest(&st2, &r2)).await.unwrap_or((None, 0));
    let shown = {
        let cfg = st.cfg.read().unwrap();
        format!("{}/{}/{}", cfg.backup.share, cfg.backup.dir.trim_matches('/'), w.name).replace("//", "/")
    };
    Ok(Json(json!({ "ready": true, "dir": shown, "last": last, "month_count": count })))
}

/// 最新一個「年/月」資料夾裡，最晚的拍攝時間與檔案數
fn newest(st: &AppState, root: &Path) -> (Option<i64>, usize) {
    let pick = |p: &Path| -> Option<PathBuf> {
        let mut v: Vec<PathBuf> = std::fs::read_dir(p).ok()?.flatten().map(|e| e.path()).filter(|p| p.is_dir() && p.file_name().is_some_and(|n| n.to_string_lossy().chars().all(|c| c.is_ascii_digit()))).collect();
        v.sort();
        v.pop()
    };
    let Some(month) = pick(root).and_then(|y| pick(&y)) else { return (None, 0) };
    let mut last = None;
    let mut n = 0;
    for e in std::fs::read_dir(&month).into_iter().flatten().flatten() {
        let p = e.path();
        if !p.is_file() || p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.')) {
            continue;
        }
        if let Ok(md) = e.metadata() {
            n += 1;
            let t = st.media.taken(&p, &md);
            last = Some(last.map_or(t, |l: i64| l.max(t)));
        }
    }
    (last, n)
}

/// GET /api/webbackup?name&id：已經收到多少（續傳用）
pub async fn status(axum::extract::State(st): St, Who(w): Who, Query(q): Query<Q>) -> Result<Json<serde_json::Value>, ApiErr> {
    let root = user_root(&st, &w)?;
    let t = target(&root, &q)?;
    Ok(Json(json!({ "offset": crate::upload::part_len(&t.part).await })))
}

/// PUT /api/webbackup?name&id&offset&total&mtime
pub async fn put(axum::extract::State(st): St, Who(w): Who, Query(q): Query<Q>, headers: HeaderMap, body: Body) -> Result<Response, ApiErr> {
    let root = user_root(&st, &w)?;
    let t = target(&root, &q)?;
    let Some(total) = q.total else { return Err(ApiErr::bad("缺少檔案大小")) };
    if total == 0 {
        return Err(ApiErr::bad("收到的檔案是空的"));
    }
    tokio::fs::create_dir_all(t.part.parent().unwrap()).await?;
    let _active = st.activity();
    let opts = Recv { resumable: true, offset: q.offset, total: Some(total), mtime: q.mtime, dedup: false, overwrite: true };
    match crate::upload::receive(&st, &t, &opts, &headers, body).await? {
        Got::Conflict(cur) => Ok((StatusCode::CONFLICT, Json(json!({ "error": "offset", "offset": cur }))).into_response()),
        Got::Partial(n) => Ok(Json(json!({ "done": false, "offset": n })).into_response()),
        Got::Duplicate { .. } => Ok(Json(json!({ "done": true, "duplicate": true })).into_response()),
        Got::Done { path, size } => {
            let mut head = vec![0u8; 32];
            let n = match tokio::fs::File::open(&path).await {
                Ok(mut f) => f.read(&mut head).await.unwrap_or(0),
                Err(_) => 0,
            };
            head.truncate(n);
            let st2: Arc<AppState> = st.clone();
            let name = q.name.clone();
            let mtime = q.mtime;
            let r2 = root.clone();
            let p2 = path.clone();
            let res = tokio::task::spawn_blocking(move || crate::photos::file_backup(&st2, &r2, &p2, Some(&name), &head, mtime))
                .await
                .map_err(|e| ApiErr::internal(e.to_string()))?;
            let (saved, dup) = match res {
                Ok(x) => x,
                Err(e) => {
                    let _ = tokio::fs::remove_file(&path).await;
                    return Err(e.into());
                }
            };
            if !dup {
                st.monitor.log(&w, "備份照片", format!("{saved}（{}）", crate::upload::human(size)));
                crate::photos::invalidate(&st);
            }
            Ok(Json(json!({ "done": true, "duplicate": dup, "saved": saved })).into_response())
        }
    }
}
