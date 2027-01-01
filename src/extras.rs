//! 三個小功能：全部資料夾搜尋、自動檢查更新、硬碟空間總覽

use crate::api::{St, Who};
use crate::state::{ApiErr, AppState, is_system_file, resolve};
use axum::Json;
use axum::extract::Query;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};

// ───────── 搜尋 ─────────

#[derive(Deserialize)]
pub struct SearchQ {
    q: String,
    /// 只搜這個資料夾（含子資料夾）；空白 = 全部分享
    #[serde(default)]
    path: String,
}

const MAX_RESULTS: usize = 300;
const MAX_SCANNED: usize = 300_000;
const MAX_TIME: Duration = Duration::from_secs(5);

/// GET /api/search?q=…&path=/分享/子資料夾
pub async fn search(axum::extract::State(st): St, Who(w): Who, Query(q): Query<SearchQ>) -> Result<Json<Value>, ApiErr> {
    let needle = norm(q.q.trim());
    if needle.chars().count() < 1 {
        return Err(ApiErr::bad("請輸入要找的名稱"));
    }
    // 要搜尋的起點：(虛擬路徑, 實際路徑, 分享根目錄)
    let (roots, hide) = {
        let c = st.cfg.read().unwrap();
        let roots: Vec<(String, PathBuf, PathBuf)> = if q.path.trim_matches('/').is_empty() {
            let v: Vec<_> = c.shares.iter().filter(|s| w.can_see(s)).map(|s| (format!("/{}", s.name), s.path.clone(), s.path.clone())).collect();
            if v.is_empty() && !w.signed_in() && !w.guest {
                return Err(ApiErr::unauthorized());
            }
            v
        } else {
            let r = resolve(&c, &w, &q.path)?;
            vec![(format!("/{}", q.path.trim_matches('/')), r.path.clone(), r.share.path.clone())]
        };
        (roots, c.hide_system_files)
    };
    let out = tokio::task::spawn_blocking(move || {
        let start = Instant::now();
        let mut items: Vec<Value> = Vec::new();
        let mut scanned = 0usize;
        let mut truncated = false;
        'outer: for (vroot, dir, share_root) in roots {
            let Ok(canon_root) = share_root.canonicalize() else { continue };
            let mut stack = vec![(vroot, dir)];
            while let Some((vp, d)) = stack.pop() {
                let Ok(rd) = std::fs::read_dir(&d) else { continue };
                for e in rd.flatten() {
                    scanned += 1;
                    if items.len() >= MAX_RESULTS || scanned >= MAX_SCANNED || start.elapsed() > MAX_TIME {
                        truncated = true;
                        break 'outer;
                    }
                    let name = e.file_name().to_string_lossy().into_owned();
                    // 隱藏檔、HomeDrop 自己的資料夾不搜
                    if name.starts_with('.') || name == crate::trash::DIR || (hide && is_system_file(&name)) {
                        continue;
                    }
                    let Ok(ft) = e.file_type() else { continue };
                    if ft.is_symlink() && !std::fs::canonicalize(e.path()).is_ok_and(|c| c.starts_with(&canon_root)) {
                        continue;
                    }
                    let Ok(md) = std::fs::metadata(e.path()) else { continue };
                    let child = format!("{vp}/{name}");
                    if norm(&name).contains(&needle) {
                        let mtime = md.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
                        items.push(json!({ "path": child, "name": name, "dir": md.is_dir(), "size": md.len(), "mtime": mtime }));
                    }
                    // 不跟著捷徑進資料夾，避免繞圈
                    if md.is_dir() && !ft.is_symlink() {
                        stack.push((child, e.path()));
                    }
                }
            }
        }
        // 名稱完全相同、資料夾、比較淺的排前面
        items.sort_by_key(|v| {
            let n = norm(v["name"].as_str().unwrap_or(""));
            (n != needle, !v["dir"].as_bool().unwrap_or(false), v["path"].as_str().unwrap_or("").matches('/').count())
        });
        json!({ "items": items, "truncated": truncated, "scanned": scanned })
    })
    .await
    .map_err(|e| ApiErr::internal(e.to_string()))?;
    Ok(Json(out))
}

/// 比對用：小寫、全形英數轉半形；macOS 檔名是分解形式（NFD），去掉組合符號讓「é」跟「e」都找得到
fn norm(s: &str) -> String {
    s.chars()
        .filter(|c| !('\u{0300}'..='\u{036f}').contains(c) && *c != '\u{3099}' && *c != '\u{309a}')
        .map(|c| match c {
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
            _ => c,
        })
        .flat_map(char::to_lowercase)
        .collect()
}

// ───────── 自動檢查更新 ─────────

/// 測試更新流程時，編譯前設 HOMEDROP_UPDATE_API 可以改查別的網址；正式版不設，執行時也改不了
const RELEASES: &str = match option_env!("HOMEDROP_UPDATE_API") {
    Some(u) => u,
    None => "https://api.github.com/repos/mic1491/homedrop/releases/latest",
};
pub const DOWNLOAD_PAGE: &str = "https://github.com/mic1491/homedrop/releases/latest";

#[derive(Clone, Default)]
struct UpdateInfo {
    latest: Option<String>,
    url: String,
    release: crate::updater::Release,
    checked: u64,
    error: Option<String>,
}
static UPDATE: Mutex<Option<UpdateInfo>> = Mutex::new(None);

/// 有比現在新、而且有這個系統安裝檔的版本
pub fn newer_release() -> Option<crate::updater::Release> {
    let r = UPDATE.lock().unwrap().as_ref()?.release.clone();
    (crate::updater::is_newer(&r.version, crate::VERSION) && r.has_platform()).then_some(r)
}
pub fn newer_version() -> Option<String> {
    newer_release().map(|r| r.version)
}

/// 只送出一般的 HTTPS 請求到 GitHub，不帶任何帳號、檔案或裝置資料
fn check_now() {
    let res = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(15))
        .user_agent(&format!("HomeDrop/{}", crate::VERSION))
        .build()
        .get(RELEASES)
        .set("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| e.to_string())
        .and_then(|r| r.into_json::<Value>().map_err(|e| e.to_string()));
    let mut g = UPDATE.lock().unwrap();
    let u = g.get_or_insert_with(UpdateInfo::default);
    u.checked = crate::monitor::now_secs();
    match res {
        Ok(v) => {
            u.latest = v["tag_name"].as_str().map(|t| t.trim_start_matches('v').to_string());
            u.release = crate::updater::Release {
                version: u.latest.clone().unwrap_or_default(),
                assets: v["assets"].as_array().into_iter().flatten()
                    .filter_map(|a| Some((a["name"].as_str()?.to_string(), a["browser_download_url"].as_str()?.to_string())))
                    .collect(),
            };
            u.url = v["html_url"].as_str().unwrap_or(DOWNLOAD_PAGE).to_string();
            u.error = None;
        }
        Err(e) => u.error = Some(e),
    }
}

/// 背景：啟動 1 分鐘後檢查一次，之後每天一次。發現新版時跳一次通知
pub fn spawn_update_check(st: Arc<AppState>) {
    std::thread::Builder::new()
        .name("homedrop-update".into())
        .spawn(move || {
            std::thread::sleep(Duration::from_secs(60));
            let mut told: Option<String> = None;
            loop {
                if st.cfg.read().unwrap().check_updates {
                    check_now();
                    if let Some(r) = newer_release() {
                        let v = r.version.clone();
                        // 自動更新：同一版裝不起來就不再自動試，改成通知；只是下載斷線則隔天再試
                        let failed = crate::updater::last().is_some_and(|l| !l.ok && l.version == v && !l.message.starts_with("下載"));
                        if st.cfg.read().unwrap().update_mode == "auto" && r.one_click() && !failed
                            && crate::updater::start(st.clone(), r, false).is_ok()
                        {
                            std::thread::sleep(Duration::from_secs(24 * 3600));
                            continue;
                        }
                        if told.as_deref() != Some(&v) {
                            crate::desktop::notify("HomeDrop 有新版本", &format!("v{v} 已推出（目前 v{}）。到 HomeDrop 的「設定」就能更新", crate::VERSION));
                            told = Some(v);
                        }
                    }
                }
                std::thread::sleep(Duration::from_secs(24 * 3600));
            }
        })
        .ok();
}

#[derive(Deserialize, Default)]
pub struct UpdQ {
    #[serde(default)]
    check: bool,
}

/// GET /api/update?check=1
pub async fn update(axum::extract::State(st): St, Who(w): Who, Query(q): Query<UpdQ>) -> Result<Json<Value>, ApiErr> {
    if !w.is_admin() {
        return Err(ApiErr::forbidden());
    }
    if q.check {
        tokio::task::spawn_blocking(check_now).await.ok();
    }
    let u = UPDATE.lock().unwrap().clone().unwrap_or_default();
    Ok(Json(json!({
        "current": crate::VERSION,
        "latest": u.latest,
        "newer": newer_version(),
        "one_click": newer_release().is_some_and(|r| r.one_click()) && crate::updater::supported().is_ok(),
        "mode": st.cfg.read().unwrap().update_mode,
        "progress": crate::updater::progress(),
        "last": crate::updater::last(),
        // 不能一鍵更新時直接下載安裝檔，不用到網頁上自己找
        "file": newer_release().and_then(|r| r.file().cloned()),
        "url": if u.url.is_empty() { DOWNLOAD_PAGE.to_string() } else { u.url },
        "checked": u.checked,
        "error": u.error,
        "enabled": st.cfg.read().unwrap().check_updates,
    })))
}

// ───────── 硬碟空間總覽 ─────────

/// 剩餘空間低於這個比例，或少於 2 GB，就算「快滿了」
const LOW_RATIO: f64 = 0.05;
const LOW_BYTES: u64 = 2 * 1024 * 1024 * 1024;

pub fn is_low(free: u64, total: u64) -> bool {
    total > 0 && (free < LOW_BYTES || (free as f64) < total as f64 * LOW_RATIO)
}

struct SizeCache {
    at: Instant,
    total: u64,
    files: u64,
    children: Vec<(String, u64, bool)>,
    trash: u64,
}
static SIZES: Mutex<Option<HashMap<PathBuf, SizeCache>>> = Mutex::new(None);

/// 資料夾總大小（不跟著捷徑）
fn dir_size(p: &Path, files: &mut u64, deadline: Instant) -> u64 {
    let mut sum = 0;
    let mut stack = vec![p.to_path_buf()];
    while let Some(d) = stack.pop() {
        if Instant::now() > deadline {
            break;
        }
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                stack.push(e.path());
            } else if let Ok(m) = e.metadata() {
                sum += m.len();
                *files += 1;
            }
        }
    }
    sum
}

fn measure(root: &Path) -> SizeCache {
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut files = 0;
    let mut children = Vec::new();
    let mut trash = 0;
    let mut total = 0;
    for e in std::fs::read_dir(root).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_symlink() {
            continue;
        }
        let size = if ft.is_dir() { dir_size(&e.path(), &mut files, deadline) } else { e.metadata().map(|m| m.len()).unwrap_or(0) };
        if !ft.is_dir() {
            files += 1;
        }
        total += size;
        if name == crate::trash::DIR {
            trash = size;
        } else if !name.starts_with('.') {
            children.push((name, size, ft.is_dir()));
        }
    }
    children.sort_by(|a, b| b.1.cmp(&a.1));
    children.truncate(8);
    SizeCache { at: Instant::now(), total, files, children, trash }
}

#[derive(Deserialize, Default)]
pub struct StorQ {
    #[serde(default)]
    refresh: bool,
}

/// GET /api/admin/storage
pub async fn storage(axum::extract::State(st): St, Who(w): Who, Query(q): Query<StorQ>) -> Result<Json<Value>, ApiErr> {
    if !w.is_admin() {
        return Err(ApiErr::forbidden());
    }
    let shares: Vec<(String, PathBuf)> = st.cfg.read().unwrap().shares.iter().map(|s| (s.name.clone(), s.path.clone())).collect();
    let out = tokio::task::spawn_blocking(move || {
        let mut list = Vec::new();
        let mut vols: Vec<Value> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for (name, path) in shares {
            if !path.is_dir() {
                list.push(json!({ "name": name, "missing": true }));
                continue;
            }
            let (free, total) = crate::drivebackup::space(&path).unwrap_or((0, 0));
            // 同一顆硬碟只列一次
            if seen.insert((total, free / (64 * 1024 * 1024))) {
                vols.push(json!({ "share": name, "free": free, "total": total, "low": is_low(free, total) }));
            }
            let key = path.clone();
            let need = q.refresh || SIZES.lock().unwrap().as_ref().and_then(|m| m.get(&key)).is_none_or(|c| c.at.elapsed() > Duration::from_secs(600));
            if need {
                let c = measure(&path);
                SIZES.lock().unwrap().get_or_insert_with(HashMap::new).insert(key.clone(), c);
            }
            let g = SIZES.lock().unwrap();
            let c = g.as_ref().unwrap().get(&key).unwrap();
            list.push(json!({
                "name": name,
                "size": c.total,
                "files": c.files,
                "trash": c.trash,
                "free": free,
                "total": total,
                "low": is_low(free, total),
                "children": c.children.iter().map(|(n, s, d)| json!({ "name": n, "size": s, "dir": d })).collect::<Vec<_>>(),
            }));
        }
        json!({ "shares": list, "volumes": vols })
    })
    .await
    .map_err(|e| ApiErr::internal(e.to_string()))?;
    Ok(Json(out))
}

/// 背景：每 10 分鐘看一次分享所在的硬碟，快滿時一天最多提醒一次
pub fn spawn_space_watch(st: Arc<AppState>) {
    std::thread::Builder::new()
        .name("homedrop-space".into())
        .spawn(move || {
            let mut told: HashMap<PathBuf, Instant> = HashMap::new();
            loop {
                std::thread::sleep(Duration::from_secs(600));
                let shares: Vec<(String, PathBuf)> = st.cfg.read().unwrap().shares.iter().map(|s| (s.name.clone(), s.path.clone())).collect();
                for (name, p) in shares {
                    let Some((free, total)) = crate::drivebackup::space(&p) else { continue };
                    if is_low(free, total) && told.get(&p).is_none_or(|t| t.elapsed() > Duration::from_secs(24 * 3600)) {
                        crate::desktop::notify("HomeDrop：硬碟快滿了", &format!("「{name}」所在的硬碟只剩 {}，上傳和備份可能會失敗。可以清空垃圾桶或搬走一些大檔案", crate::upload::human(free)));
                        crate::diag::warn(format!("硬碟快滿：{name} 剩 {}", crate::upload::human(free)));
                        told.insert(p, Instant::now());
                    }
                }
            }
        })
        .ok();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn normalize() {
        assert_eq!(norm("ＡＢＣ.TXT"), "abc.txt");
        assert_eq!(norm("Cafe\u{301}"), "cafe");
        assert!(norm("報告2024.PDF").contains(&norm("報告")));
    }
    #[test]
    fn low_space() {
        assert!(is_low(1 << 30, 1 << 40));
        assert!(!is_low(500 << 30, 1 << 40));
    }
}


// Quick storage summary: no recursive directory scan.
pub async fn home_summary(axum::extract::State(st): St, Who(w): Who) -> Result<Json<Value>, ApiErr> {
    if !w.local || !w.is_admin() { return Err(ApiErr::forbidden()); }
    let shares = st.cfg.read().unwrap().shares.clone();
    let result = tokio::task::spawn_blocking(move || {
        let volumes: Vec<_> = shares.iter().filter_map(|s| {
            let (free,total) = crate::drivebackup::space(&s.path)?;
            Some(json!({"name":s.name,"free":free,"total":total,"low":is_low(free,total)}))
        }).collect();
        json!({"volumes": volumes})
    }).await.map_err(|_| ApiErr::internal("無法取得硬碟狀態"))?;
    Ok(Json(result))
}

#[derive(Deserialize)]
pub struct DuplicateQ { path: String }

/// Read-only exact duplicates. Bounds both directory traversal and content reads.
pub async fn photo_duplicates(axum::extract::State(st): St, Who(w): Who, Query(q): Query<DuplicateQ>) -> Result<Json<Value>, ApiErr> {
    if !w.local || !w.is_admin() { return Err(ApiErr::forbidden()); }
    let root = {
        let c = st.cfg.read().unwrap();
        if crate::license::active(&c).is_none() { return Err(ApiErr::forbidden()); }
        resolve(&c,&w,&q.path)?.path.canonicalize()?
    };
    if !root.is_dir() { return Err(ApiErr::bad("請選擇相簿資料夾")); }
    let result = tokio::task::spawn_blocking(move || {
        duplicate_scan(&root)
    }).await.map_err(|_| ApiErr::internal("重複照片檢查中斷"))?;
    Ok(Json(result))
}

fn duplicate_scan(root: &Path) -> Value {
    use std::io::Read;
    use sha2::{Sha256, Digest};
    let start = Instant::now();
    let mut by_size: HashMap<u64, Vec<PathBuf>> = HashMap::new();
    let mut dirs = vec![root.to_path_buf()];
    let mut scanned=0usize; let mut partial=false; let mut unreadable=0usize;
    'scan: while let Some(dir)=dirs.pop() {
        if !dir.canonicalize().is_ok_and(|p|p==dir && p.starts_with(root)) { partial=true; continue; }
        let Ok(rd)=std::fs::read_dir(&dir) else { unreadable+=1; continue };
        for entry in rd {
            if scanned>=100_000 || start.elapsed()>Duration::from_secs(30) { partial=true; break 'scan; }
            scanned+=1;
            let Ok(e)=entry else { unreadable+=1; continue };
            let name=e.file_name();
            let Some(name)=name.to_str() else { unreadable+=1; continue };
            if name.starts_with('.') || is_system_file(name) || name==crate::trash::DIR || !crate::state::valid_name(name) { continue; }
            let Ok(t)=e.file_type() else { unreadable+=1; continue };
            if t.is_symlink() {continue;}
            if t.is_dir(){dirs.push(e.path());}
            else if t.is_file() && crate::media::is_image(name) {
                if let Ok(m)=e.metadata(){if m.len()>0 {by_size.entry(m.len()).or_default().push(e.path());}}
                else {unreadable+=1;}
            }
        }
    }
    let mut groups: Vec<Value>=Vec::new(); let mut hashed=0usize; let mut bytes=0u64;
    let mut buffer=vec![0u8;1024*1024];
    let mut sizes: Vec<_>=by_size.into_iter().filter(|(_,v)|v.len()>1).collect();
    sizes.sort_by_key(|(size,_)|*size);
    'hash: for (size,mut paths) in sizes {
        paths.sort();
        let mut matches: HashMap<String,Vec<String>>=HashMap::new();
        let mut stop=false;
        for path in paths {
            if start.elapsed()>Duration::from_secs(45) || bytes.saturating_add(size)>4*1024*1024*1024 || hashed>=20_000 {
                partial=true; stop=true; break;
            }
            let h=(|| -> Option<String>{
                if path.canonicalize().ok()? != path || !path.starts_with(root){return None;}
                let mut opts=std::fs::OpenOptions::new();opts.read(true);
                #[cfg(unix)] { use std::os::unix::fs::OpenOptionsExt; opts.custom_flags(libc::O_NOFOLLOW); }
                let mut f=opts.open(&path).ok()?;
                let before=f.metadata().ok()?;
                if !before.is_file() || before.len()!=size{return None;}
                let mut hash=Sha256::new();let mut total=0u64;
                loop {
                    let n=f.read(&mut buffer).ok()?; if n==0{break;}
                    total+=n as u64;bytes+=n as u64;
                    if total>size || start.elapsed()>Duration::from_secs(45){return None;}
                    hash.update(&buffer[..n]);
                }
                let after=f.metadata().ok()?;
                if total!=size || after.len()!=size || before.modified().ok()?!=after.modified().ok()? {return None;}
                Some(hex::encode(hash.finalize()))
            })();
            hashed+=1;
            if let Some(h)=h {
                if let Ok(rel)=path.strip_prefix(root){matches.entry(h).or_default().push(rel.to_string_lossy().replace(std::path::MAIN_SEPARATOR,"/"));}
            }else{unreadable+=1;}
        }
        for (_,mut paths) in matches {
            if paths.len()>1 {
                paths.sort();groups.push(json!({"size":size,"paths":paths}));
                if groups.len()>=200 {partial=true;break 'hash;}
            }
        }
        if stop{break;}
    }
    groups.sort_by(|a,b| b["size"].as_u64().cmp(&a["size"].as_u64()));
    json!({"groups":groups,"checked":hashed,"partial":partial||unreadable>0,"unreadable":unreadable})
}
