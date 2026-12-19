//! 每個帳號自己的「我的最愛」與「最近使用」
//!
//! 存在設定資料夾的 userdata/<帳號>.json，換手機、換電腦登入同一個帳號都看得到。
//! 訪客沒有帳號，網頁會改存在瀏覽器裡。

use crate::api::{St, Who};
use crate::state::{ApiErr, resolve};
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Mutex;

const MAX_FAV: usize = 100;
const MAX_RECENT: usize = 30;

#[derive(Serialize, Deserialize, Clone, Default)]
struct Item {
    /// 虛擬路徑，例如 /照片/2024
    path: String,
    #[serde(default)]
    dir: bool,
    #[serde(default)]
    t: u64,
}

#[derive(Serialize, Deserialize, Default)]
struct Data {
    #[serde(default)]
    favorites: Vec<Item>,
    #[serde(default)]
    recent: Vec<Item>,
}

/// 同時寫入時排隊
static LOCK: Mutex<()> = Mutex::new(());

fn file(user: &str) -> PathBuf {
    use ring::digest::{SHA256, digest};
    let h: String = digest(&SHA256, user.as_bytes()).as_ref()[..8].iter().map(|b| format!("{b:02x}")).collect();
    crate::config::config_dir().join("userdata").join(format!("{h}.json"))
}

fn load(user: &str) -> Data {
    std::fs::read(file(user)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save(user: &str, d: &Data) -> Result<(), ApiErr> {
    let p = file(user);
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = p.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_vec(d).unwrap())?;
    std::fs::rename(tmp, p)?;
    Ok(())
}

/// 回傳時順便標出「已經不在了 / 沒權限」的項目，讓網頁顯示灰色
fn present(st: &crate::state::AppState, w: &crate::auth::Ident, items: &[Item]) -> Vec<Value> {
    let cfg = st.cfg.read().unwrap();
    items
        .iter()
        .map(|i| {
            let ok = resolve(&cfg, w, &i.path).map(|r| r.path.exists()).unwrap_or(false);
            let name = i.path.rsplit('/').next().unwrap_or("").to_string();
            json!({ "path": i.path, "name": name, "dir": i.dir, "t": i.t, "ok": ok })
        })
        .collect()
}

fn need_user(w: &crate::auth::Ident) -> Result<(), ApiErr> {
    if w.signed_in() { Ok(()) } else { Err(ApiErr(axum::http::StatusCode::UNAUTHORIZED, "訪客的最愛只存在這個瀏覽器".into())) }
}

/// GET /api/me/prefs
pub async fn get(axum::extract::State(st): St, Who(w): Who) -> Result<Json<Value>, ApiErr> {
    need_user(&w)?;
    let d = load(&w.name);
    Ok(Json(json!({ "favorites": present(&st, &w, &d.favorites), "recent": present(&st, &w, &d.recent) })))
}

#[derive(Deserialize)]
pub struct Fav {
    path: String,
    #[serde(default)]
    dir: bool,
    on: bool,
}

/// POST /api/me/fav
pub async fn fav(axum::extract::State(st): St, Who(w): Who, Json(b): Json<Fav>) -> Result<Json<Value>, ApiErr> {
    need_user(&w)?;
    let path = norm(&b.path);
    if b.on {
        // 只能加自己看得到的東西
        resolve(&st.cfg.read().unwrap(), &w, &path)?;
    }
    let _g = LOCK.lock().unwrap();
    let mut d = load(&w.name);
    d.favorites.retain(|i| i.path != path);
    if b.on {
        if d.favorites.len() >= MAX_FAV {
            return Err(ApiErr::bad(format!("最多 {MAX_FAV} 個最愛")));
        }
        d.favorites.push(Item { path, dir: b.dir, t: crate::monitor::now_secs() });
    }
    save(&w.name, &d)?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct Recent {
    path: String,
    #[serde(default)]
    dir: bool,
}

/// POST /api/me/recent（打開或上傳檔案時，網頁會呼叫）
pub async fn recent(axum::extract::State(st): St, Who(w): Who, Json(b): Json<Recent>) -> Result<Json<Value>, ApiErr> {
    if !w.signed_in() {
        return Ok(Json(json!({ "ok": false })));
    }
    let path = norm(&b.path);
    resolve(&st.cfg.read().unwrap(), &w, &path)?;
    let _g = LOCK.lock().unwrap();
    let mut d = load(&w.name);
    d.recent.retain(|i| i.path != path);
    d.recent.insert(0, Item { path, dir: b.dir, t: crate::monitor::now_secs() });
    d.recent.truncate(MAX_RECENT);
    save(&w.name, &d)?;
    Ok(Json(json!({ "ok": true })))
}

/// POST /api/me/recent/clear
pub async fn recent_clear(Who(w): Who) -> Result<Json<Value>, ApiErr> {
    need_user(&w)?;
    let _g = LOCK.lock().unwrap();
    let mut d = load(&w.name);
    d.recent.clear();
    save(&w.name, &d)?;
    Ok(Json(json!({ "ok": true })))
}

fn norm(p: &str) -> String {
    format!("/{}", p.split('/').filter(|s| !s.is_empty()).collect::<Vec<_>>().join("/"))
}
