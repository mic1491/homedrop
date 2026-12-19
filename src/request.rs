//! 收件連結（HomeDrop Pro）：別人不用帳號，用連結把檔案上傳給你。
//!
//!   GET  /api/r/{token}                       → 上傳頁要的資料（有密碼且沒解鎖時回 401）
//!   GET  /api/r/{token}/upload?name&id&who     → {"offset": 已收到的位元組}
//!   PUT  /api/r/{token}/upload?name&id&who&offset&total&mtime  （可續傳，同 /api/upload）
//!   解鎖密碼共用 POST /api/s/{token}/unlock
//!
//! 上傳者看不到資料夾裡的任何檔案；收到的檔案放在
//! 「目標資料夾 / 日期 名字 /」底下，互相不會混在一起。

use crate::api::{St, Who};
use crate::photos::{Link, link_dir, link_visitor, unlocked};
use crate::state::{ApiErr, AppState, valid_name};
use crate::upload::{Got, Recv, Target, human, part_len, receive, valid_id};
use axum::Json;
use axum::body::Body;
use axum::extract::{Path as AxPath, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;

type R<T = Json<serde_json::Value>> = Result<T, ApiErr>;

/// 只接受收件連結
fn request_link(st: &AppState, token: &str) -> Result<(Link, PathBuf), ApiErr> {
    let (l, dir) = link_dir(st, token)?;
    if !l.is_request() {
        return Err(ApiErr::bad("收件連結不存在或已被取消"));
    }
    if !dir.is_dir() {
        return Err(ApiErr::bad("收件的資料夾已被移除"));
    }
    Ok((l, dir))
}

fn check(st: &AppState, l: &Link, headers: &HeaderMap) -> Result<(), ApiErr> {
    if unlocked(st, l, headers) { Ok(()) } else { Err(ApiErr(StatusCode::UNAUTHORIZED, "需要密碼".into())) }
}

/// GET /api/r/{token}
pub async fn info(State(st): St, AxPath(token): AxPath<String>, headers: HeaderMap) -> R<Response> {
    let (l, _) = request_link(&st, &token)?;
    if !unlocked(&st, &l, &headers) {
        return Ok((StatusCode::UNAUTHORIZED, Json(json!({ "locked": true, "label": l.label, "by": l.by }))).into_response());
    }
    Ok(Json(json!({
        "label": l.label,
        "by": l.by,
        "message": l.message,
        "ask_name": l.ask_name,
        "expires": l.expires,
        "max_file": l.max_file_mb.map(|m| m * 1024 * 1024),
        "uploads_left": l.max_uploads.map(|m| m.saturating_sub(l.uploads)),
    }))
    .into_response())
}

#[derive(Deserialize)]
pub struct Q {
    name: String,
    id: String,
    #[serde(default)]
    who: String,
    #[serde(default)]
    offset: u64,
    total: Option<u64>,
    mtime: Option<u64>,
}

/// 上傳者的名字 → 安全的資料夾名稱
fn clean_who(s: &str) -> String {
    let t: String = s
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        .take(40)
        .collect();
    let t = t.trim().trim_start_matches('.').trim_end_matches(['.', ' ']).to_string();
    if t.is_empty() { "未具名".into() } else { t }
}

fn target(l: &Link, dir: &std::path::Path, q: &Q) -> Result<(Target, String, String), ApiErr> {
    // 只取檔名本身，不接受子資料夾
    let name = q.name.rsplit(['/', '\\']).next().unwrap_or("").trim().to_string();
    if !valid_name(&name) || name.starts_with('.') {
        return Err(ApiErr::bad("檔名不合法"));
    }
    if !valid_id(&q.id) {
        return Err(ApiErr::bad("上傳 id 不合法"));
    }
    if l.ask_name && q.who.trim().is_empty() {
        return Err(ApiErr::bad("請先填寫你的名字"));
    }
    let who = clean_who(&q.who);
    let day = chrono::Local::now().format("%Y-%m-%d").to_string();
    let folder = if l.ask_name || !q.who.trim().is_empty() { format!("{day} {who}") } else { day };
    let sub = dir.join(&folder);
    let id = q.id.to_lowercase();
    Ok((Target { part: sub.join(format!(".{name}.{id}.hdpart")), final_path: sub.join(&name) }, name, who))
}

/// GET /api/r/{token}/upload：查詢續傳位置
pub async fn status(State(st): St, AxPath(token): AxPath<String>, Query(q): Query<Q>, headers: HeaderMap) -> R {
    let (l, dir) = request_link(&st, &token)?;
    check(&st, &l, &headers)?;
    let (t, _, _) = target(&l, &dir, &q)?;
    Ok(Json(json!({ "offset": part_len(&t.part).await })))
}

/// PUT /api/r/{token}/upload
pub async fn put(State(st): St, Who(w): Who, AxPath(token): AxPath<String>, Query(q): Query<Q>, headers: HeaderMap, body: Body) -> R<Response> {
    let (l, dir) = request_link(&st, &token)?;
    check(&st, &l, &headers)?;
    let Some(total) = q.total else {
        return Err(ApiErr::bad("缺少檔案大小"));
    };
    if let Some(mb) = l.max_file_mb {
        if total > mb * 1024 * 1024 {
            return Err(ApiErr(StatusCode::PAYLOAD_TOO_LARGE, format!("單一檔案最大 {mb} MB")));
        }
    }
    let (t, name, who) = target(&l, &dir, &q)?;
    // 子資料夾只能在收件資料夾裡（防符號連結跳出）
    if let Some(sub) = t.final_path.parent() {
        tokio::fs::create_dir_all(sub).await?;
        let (croot, csub) = (std::fs::canonicalize(&dir)?, std::fs::canonicalize(sub)?);
        if !csub.starts_with(&croot) || csub == croot && sub != dir {
            return Err(ApiErr::forbidden());
        }
    }
    let opts = Recv { resumable: true, offset: q.offset, total: Some(total), mtime: q.mtime, dedup: false, overwrite: false };
    match receive(&st, &t, &opts, &headers, body).await? {
        Got::Conflict(cur) => Ok((StatusCode::CONFLICT, Json(json!({ "error": "offset", "offset": cur }))).into_response()),
        Got::Partial(n) => Ok(Json(json!({ "done": false, "offset": n })).into_response()),
        Got::Duplicate { size, .. } => Ok(Json(json!({ "done": true, "name": name, "size": size })).into_response()),
        Got::Done { path, size } => {
            received(&st, &l, &w, &who, &name, &path, size);
            // 不告訴上傳者最終檔名（避免透露資料夾裡有哪些檔案）
            Ok(Json(json!({ "done": true, "name": name, "size": size })).into_response())
        }
    }
}

/// 收到一個完整檔案：計數、活動紀錄、通知
fn received(st: &Arc<AppState>, l: &Link, w: &crate::auth::Ident, who: &str, name: &str, path: &std::path::Path, size: u64) {
    let _ = st.update(|c| {
        if let Some(x) = c.links.iter_mut().find(|x| x.token == l.token) {
            x.uploads += 1;
            x.upload_bytes += size;
            x.last_access = crate::monitor::now_secs();
        }
        Ok(())
    });
    let rel = path.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    st.monitor.log(&link_visitor(w, l), "收件", format!("/{}/{}/{rel}/{name}（{}，{who}）", l.share, l.rel, human(size)));
    crate::photos::invalidate(st);
    if l.notify {
        notify(l, who, name, w);
    }
}

/// 同一個收件連結每分鐘最多通知一次
fn notify(l: &Link, who: &str, name: &str, w: &crate::auth::Ident) {
    use std::time::{Duration, Instant};
    static LAST: std::sync::Mutex<Option<std::collections::HashMap<String, Instant>>> = std::sync::Mutex::new(None);
    let mut g = LAST.lock().unwrap();
    let m = g.get_or_insert_with(Default::default);
    if m.get(&l.token).is_some_and(|t| t.elapsed() < Duration::from_secs(60)) {
        return;
    }
    m.insert(l.token.clone(), Instant::now());
    crate::desktop::notify(&format!("「{}」收到檔案", l.label), &format!("{who} 傳了 {name}・{}", w.device));
}

#[cfg(test)]
mod tests {
    use super::clean_who;
    #[test]
    fn who_names() {
        assert_eq!(clean_who("../王小明"), "王小明");
        assert_eq!(clean_who("  "), "未具名");
        assert_eq!(clean_who("a/b\\c:d"), "abcd");
        assert_eq!(clean_who("...hidden"), "hidden");
        assert_eq!(clean_who("名字. "), "名字");
    }
}
