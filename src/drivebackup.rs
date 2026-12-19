//! 外接硬碟自動備份（Pro）
//!
//! 插上指定的外接硬碟 → 自動把分享資料夾備份進去：
//!   <硬碟>/HomeDrop 備份/<分享名稱>/最新/…         ← 跟電腦上一模一樣
//!   <硬碟>/HomeDrop 備份/<分享名稱>/舊版本/<時間>/… ← 被改掉、刪掉的檔案（保留指定天數）
//! 只複製新增、改過的檔案。就算沒有 HomeDrop，用 Finder／檔案總管也看得懂。
//!
//! 怎麼認硬碟：建立備份時在硬碟的「HomeDrop 備份」資料夾放一個標記檔，記著這個備份的 id；
//! 硬碟換了掛載位置（例如 Windows 的磁碟代號變了）也找得到。

use crate::api::{St, Who};
use crate::state::{ApiErr, AppState};
use axum::Json;
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, UNIX_EPOCH};

const ROOT_DIR: &str = "HomeDrop 備份";
const MARKER: &str = ".homedrop-backup.json";
const LATEST: &str = "最新";
const VERSIONS: &str = "舊版本";
/// 硬碟一直插著時，多久再備份一次
const AGAIN: Duration = Duration::from_secs(60 * 60);

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct DriveJob {
    pub id: String,
    pub share: String,
    /// 建立時的硬碟名稱（顯示用）
    pub drive: String,
    /// 舊版本保留幾天（0 = 永久）
    #[serde(default = "thirty")]
    pub keep_days: u32,
    #[serde(default = "yes")]
    pub enabled: bool,
    pub created: u64,
}
fn thirty() -> u32 {
    30
}
fn yes() -> bool {
    true
}

// ───────── 硬碟 ─────────

#[derive(Serialize, Clone, Debug)]
pub struct Volume {
    pub name: String,
    pub path: PathBuf,
    pub free: u64,
    pub total: u64,
}

/// 目前接著的外接硬碟／隨身碟（不含系統碟）
pub fn volumes() -> Vec<Volume> {
    let mut out = Vec::new();
    #[cfg(target_os = "macos")]
    {
        for e in std::fs::read_dir("/Volumes").into_iter().flatten().flatten() {
            let p = e.path();
            // 「Macintosh HD」是指到 / 的捷徑
            if p.is_symlink() || p.canonicalize().map(|c| c == Path::new("/")).unwrap_or(true) {
                continue;
            }
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || name == "Recovery" || name == "Preboot" || name == "VM" {
                continue;
            }
            if !removable(&p) {
                continue; // 內建硬碟的其他磁區（例如 Boot Camp）不列出
            }
            if let Some((free, total)) = space(&p) {
                out.push(Volume { name, path: p, free, total });
            }
        }
    }
    #[cfg(windows)]
    {
        let sys = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()).to_uppercase();
        for l in b'A'..=b'Z' {
            let root = format!("{}:\\", l as char);
            if root.starts_with(&sys) {
                continue;
            }
            let w: Vec<u16> = root.encode_utf16().chain([0]).collect();
            let kind = unsafe { windows_sys::Win32::Storage::FileSystem::GetDriveTypeW(w.as_ptr()) };
            if kind != 2 && kind != 3 {
                continue; // 只要卸除式與固定式（USB 硬碟常回報為固定式）
            }
            let p = PathBuf::from(&root);
            let Some((free, total)) = space(&p) else { continue };
            let mut label = [0u16; 128];
            let ok = unsafe { windows_sys::Win32::Storage::FileSystem::GetVolumeInformationW(w.as_ptr(), label.as_mut_ptr(), 128, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), 0) };
            let n = label.iter().position(|c| *c == 0).unwrap_or(0);
            let lab = if ok != 0 && n > 0 { String::from_utf16_lossy(&label[..n]) } else { "外接硬碟".into() };
            out.push(Volume { name: format!("{lab}（{}:）", l as char), path: p, free, total });
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let user = std::env::var("USER").unwrap_or_default();
        for base in [format!("/run/media/{user}"), format!("/media/{user}"), "/media".into(), "/mnt".into()] {
            for e in std::fs::read_dir(&base).into_iter().flatten().flatten() {
                let p = e.path();
                if !p.is_dir() || out.iter().any(|v: &Volume| v.path == p) {
                    continue;
                }
                if let Some((free, total)) = space(&p) {
                    out.push(Volume { name: e.file_name().to_string_lossy().into_owned(), path: p, free, total });
                }
            }
        }
    }
    // 測試用：額外的「硬碟」資料夾
    if let Ok(extra) = std::env::var("HOMEDROP_TEST_VOLUMES") {
        for e in std::fs::read_dir(extra).into_iter().flatten().flatten() {
            if let Some((free, total)) = space(&e.path()) {
                out.push(Volume { name: e.file_name().to_string_lossy().into_owned(), path: e.path(), free, total });
            }
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// macOS：是不是外接（可退出）的磁碟。結果依裝置編號記住，不用每 10 秒問一次 diskutil
#[cfg(target_os = "macos")]
fn removable(p: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    static CACHE: Mutex<Option<HashMap<(PathBuf, u64), bool>>> = Mutex::new(None);
    let Ok(dev) = std::fs::metadata(p).map(|m| m.dev()) else { return false };
    let key = (p.to_path_buf(), dev);
    if let Some(v) = CACHE.lock().unwrap().as_ref().and_then(|m| m.get(&key).copied()) {
        return v;
    }
    let v = std::process::Command::new("diskutil")
        .arg("info")
        .arg(p)
        .output()
        .map(|o| {
            let t = String::from_utf8_lossy(&o.stdout);
            let field = |k: &str| t.lines().find(|l| l.trim_start().starts_with(k)).map(|l| l.split(':').nth(1).unwrap_or("").trim().to_string());
            field("Ejectable").as_deref() == Some("Yes") || field("Device Location").as_deref() == Some("External") || field("Protocol").as_deref().is_some_and(|x| x.contains("USB") || x.contains("Thunderbolt"))
        })
        .unwrap_or(false);
    CACHE.lock().unwrap().get_or_insert_with(HashMap::new).insert(key, v);
    v
}

/// （剩餘可用, 總容量）
pub fn space(p: &Path) -> Option<(u64, u64)> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let c = std::ffi::CString::new(p.as_os_str().as_bytes()).ok()?;
        let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 {
            return None;
        }
        let f = s.f_frsize as u64;
        Some((s.f_bavail as u64 * f, s.f_blocks as u64 * f))
    }
    #[cfg(windows)]
    {
        let w: Vec<u16> = p.as_os_str().to_string_lossy().encode_utf16().chain([0]).collect();
        let (mut free, mut total, mut _all) = (0u64, 0u64, 0u64);
        let ok = unsafe { windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(w.as_ptr(), &mut free, &mut total, &mut _all) };
        (ok != 0).then_some((free, total))
    }
}

#[derive(Serialize, Deserialize, Default)]
struct Marker {
    jobs: Vec<String>,
}

fn read_marker(vol: &Path) -> Marker {
    std::fs::read(vol.join(ROOT_DIR).join(MARKER)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// 找出這個備份對應的硬碟
fn find_volume(id: &str, vols: &[Volume]) -> Option<Volume> {
    vols.iter().find(|v| read_marker(&v.path).jobs.iter().any(|j| j == id)).cloned()
}

// ───────── 狀態 ─────────

#[derive(Serialize, Clone, Default)]
pub struct Status {
    /// waiting / running / ok / error
    pub state: String,
    pub message: String,
    pub last_ok: u64,
    pub done: u64,
    pub total: u64,
    pub copied: u64,
    pub versioned: u64,
    pub bytes: u64,
    pub files: u64,
    pub drive: String,
    pub free: u64,
    pub connected: bool,
}

static STATUS: Mutex<Option<HashMap<String, Status>>> = Mutex::new(None);
static WAKE: OnceLock<std::sync::mpsc::Sender<String>> = OnceLock::new();

fn status_of(id: &str) -> Status {
    STATUS.lock().unwrap().as_ref().and_then(|m| m.get(id).cloned()).unwrap_or_default()
}
fn set_status(id: &str, f: impl FnOnce(&mut Status)) {
    let mut g = STATUS.lock().unwrap();
    f(g.get_or_insert_with(HashMap::new).entry(id.to_string()).or_default());
}

// ───────── API ─────────

/// GET /api/admin/drives
pub async fn admin_get(axum::extract::State(st): St, Who(w): Who) -> Result<Json<Value>, ApiErr> {
    if !w.is_admin() {
        return Err(ApiErr::forbidden());
    }
    let vols = tokio::task::spawn_blocking(volumes).await.unwrap_or_default();
    let c = st.cfg.read().unwrap();
    let jobs: Vec<Value> = c
        .drive_jobs
        .iter()
        .map(|j| {
            let v = find_volume(&j.id, &vols);
            let mut s = status_of(&j.id);
            s.connected = v.is_some();
            if let Some(v) = &v {
                s.free = v.free;
                s.drive = v.name.clone();
            }
            json!({ "id": j.id, "share": j.share, "drive": j.drive, "keep_days": j.keep_days, "enabled": j.enabled, "status": s })
        })
        .collect();
    Ok(Json(json!({ "jobs": jobs, "volumes": vols, "shares": c.shares.iter().map(|s| &s.name).collect::<Vec<_>>(), "pro": crate::license::active(&c).is_some() })))
}

#[derive(Deserialize)]
pub struct NewJob {
    share: String,
    /// 硬碟路徑（從 volumes 選）
    volume: String,
    #[serde(default = "thirty")]
    keep_days: u32,
}

/// POST /api/admin/drives/job
pub async fn admin_job(axum::extract::State(st): St, Who(w): Who, Json(b): Json<NewJob>) -> Result<Json<Value>, ApiErr> {
    if !w.is_admin() {
        return Err(ApiErr::forbidden());
    }
    if crate::license::active(&st.cfg.read().unwrap()).is_none() {
        return Err(ApiErr(StatusCode::PAYMENT_REQUIRED, "外接硬碟自動備份是 HomeDrop Pro 的功能".into()));
    }
    let vols = tokio::task::spawn_blocking(volumes).await.unwrap_or_default();
    let vol = vols.into_iter().find(|v| v.path == Path::new(&b.volume)).ok_or_else(|| ApiErr::bad("找不到這顆硬碟，請確認有接上"))?;
    let src = st.cfg.read().unwrap().share(&b.share).map(|s| s.path.clone()).ok_or_else(|| ApiErr::bad("沒有這個分享"))?;
    // 不能把資料夾備份到自己裡面
    if let (Ok(a), Ok(v)) = (src.canonicalize(), vol.path.canonicalize()) {
        if v.starts_with(&a) || a.starts_with(&v) {
            return Err(ApiErr::bad("這個分享就在這顆硬碟上，不能備份到同一顆硬碟。請選另一顆"));
        }
    }
    if st.cfg.read().unwrap().drive_jobs.iter().any(|j| j.share == b.share && find_volume(&j.id, std::slice::from_ref(&vol)).is_some()) {
        return Err(ApiErr(StatusCode::CONFLICT, "這個分享已經會備份到這顆硬碟了".into()));
    }
    let id = crate::config::random_hex(6);
    // 在硬碟上做記號
    let root = vol.path.join(ROOT_DIR);
    let mut m = read_marker(&vol.path);
    m.jobs.push(id.clone());
    std::fs::create_dir_all(&root).and_then(|_| std::fs::write(root.join(MARKER), serde_json::to_vec_pretty(&m).unwrap())).map_err(|e| ApiErr::bad(format!("無法寫入這顆硬碟（{e}）。是否為唯讀，或 macOS 沒有給 HomeDrop 取用權限？")))?;
    let job = DriveJob { id: id.clone(), share: b.share.clone(), drive: vol.name.clone(), keep_days: b.keep_days, enabled: true, created: crate::monitor::now_secs() };
    st.update(|c| {
        c.drive_jobs.push(job.clone());
        Ok(())
    })?;
    st.monitor.log(&w, "設定", format!("新增外接硬碟備份：{} → {}", b.share, vol.name));
    wake(&id);
    Ok(Json(json!({ "ok": true, "id": id })))
}

#[derive(Deserialize)]
pub struct Act {
    id: String,
    /// run / pause / resume / delete / reveal / keep
    act: String,
    #[serde(default)]
    keep_days: Option<u32>,
}

/// POST /api/admin/drives/act
pub async fn admin_act(axum::extract::State(st): St, Who(w): Who, Json(b): Json<Act>) -> Result<Json<Value>, ApiErr> {
    if !w.is_admin() {
        return Err(ApiErr::forbidden());
    }
    let job = st.cfg.read().unwrap().drive_jobs.iter().find(|j| j.id == b.id).cloned().ok_or_else(|| ApiErr::bad("沒有這個備份"))?;
    match b.act.as_str() {
        "run" => wake(&b.id),
        "pause" | "resume" => {
            st.update(|c| {
                if let Some(j) = c.drive_jobs.iter_mut().find(|j| j.id == b.id) {
                    j.enabled = b.act == "resume";
                }
                Ok(())
            })?;
            if b.act == "resume" {
                wake(&b.id);
            }
        }
        "keep" => {
            let d = b.keep_days.unwrap_or(30);
            st.update(|c| {
                if let Some(j) = c.drive_jobs.iter_mut().find(|j| j.id == b.id) {
                    j.keep_days = d;
                }
                Ok(())
            })?;
        }
        "reveal" => {
            if !w.local {
                return Err(ApiErr::bad("只能在這台電腦上打開"));
            }
            let vols = tokio::task::spawn_blocking(volumes).await.unwrap_or_default();
            let v = find_volume(&b.id, &vols).ok_or_else(|| ApiErr::bad("硬碟沒有接上"))?;
            crate::desktop::reveal(&v.path.join(ROOT_DIR).join(&job.share).join(LATEST));
        }
        "delete" => {
            st.update(|c| {
                c.drive_jobs.retain(|j| j.id != b.id);
                Ok(())
            })?;
            // 硬碟上的備份檔案保留，只拿掉記號
            let vols = tokio::task::spawn_blocking(volumes).await.unwrap_or_default();
            if let Some(v) = find_volume(&b.id, &vols) {
                let mut m = read_marker(&v.path);
                m.jobs.retain(|j| j != &b.id);
                let _ = std::fs::write(v.path.join(ROOT_DIR).join(MARKER), serde_json::to_vec_pretty(&m).unwrap());
            }
            st.monitor.log(&w, "設定", format!("移除外接硬碟備份：{}（硬碟上的檔案保留）", job.share));
        }
        _ => return Err(ApiErr::bad("不明的動作")),
    }
    Ok(Json(json!({ "ok": true })))
}

fn wake(id: &str) {
    if let Some(tx) = WAKE.get() {
        let _ = tx.send(id.to_string());
    }
}

// ───────── 背景：偵測插入、執行備份 ─────────

pub fn spawn(st: Arc<AppState>) {
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    let _ = WAKE.set(tx);
    std::thread::Builder::new()
        .name("homedrop-drive-backup".into())
        .spawn(move || {
            let mut present: HashSet<String> = HashSet::new();
            let mut last: HashMap<String, Instant> = HashMap::new();
            let mut retry: HashSet<String> = HashSet::new();
            let mut first = true;
            loop {
                let forced = if first { None } else { rx.recv_timeout(Duration::from_secs(10)).ok() };
                first = false;
                let jobs = st.cfg.read().unwrap().drive_jobs.clone();
                if jobs.is_empty() {
                    continue;
                }
                let vols = volumes();
                for j in &jobs {
                    let vol = find_volume(&j.id, &vols);
                    let Some(vol) = vol else {
                        if present.remove(&j.id) || status_of(&j.id).state.is_empty() {
                            set_status(&j.id, |s| {
                                if s.state != "error" || s.message.contains("沒有接上") {
                                    s.state = "waiting".into();
                                    s.message = format!("等待插入「{}」", j.drive);
                                }
                            });
                        }
                        continue;
                    };
                    let just_plugged = present.insert(j.id.clone());
                    let is_forced = forced.as_deref() == Some(j.id.as_str());
                    let due = last.get(&j.id).is_none_or(|t| t.elapsed() >= AGAIN);
                    let again = retry.remove(&j.id);
                    if is_forced || (j.enabled && (just_plugged || due || again)) {
                        if run(&st, j, &vol, just_plugged || is_forced) {
                            retry.insert(j.id.clone());
                        }
                        last.insert(j.id.clone(), Instant::now());
                    }
                }
            }
        })
        .ok();
}

/// 回傳 true = 有檔案還在寫入，等一下要再跑一次
fn run(st: &Arc<AppState>, job: &DriveJob, vol: &Volume, announce: bool) -> bool {
    set_status(&job.id, |s| {
        s.state = "running".into();
        s.message = "備份中…".into();
        s.done = 0;
        s.total = 0;
    });
    let _active = st.activity();
    match backup_once(st, job, vol) {
        Ok(r) => {
            let again = r.busy;
            let changed = r.copied + r.versioned > 0;
            let msg = if again {
                format!("已備份 {} 個檔案；有檔案正在儲存中，等一下會再備份，先不要拔硬碟", r.copied)
            } else if changed {
                format!("已備份 {} 個檔案到「{}」，可以安全退出硬碟", r.copied, vol.name)
            } else {
                format!("「{}」已是最新，可以安全退出硬碟", vol.name)
            };
            if r.copied + r.versioned > 0 {
                let who = crate::auth::Ident { name: "外接硬碟備份".into(), device: vol.name.clone(), ..crate::auth::Ident::anonymous() };
                st.monitor.log(&who, "硬碟備份", format!("{} → {}：新增或更新 {}、舊版本 {}（{}）", job.share, vol.name, r.copied, r.versioned, crate::upload::human(r.bytes)));
            }
            // 插上硬碟、按「立即備份」、或真的有備份到東西時才通知；每小時沒變動的那次不吵
            if !again && (announce || changed) {
                crate::desktop::notify("HomeDrop 備份完成", &msg);
            }
            let free = space(&vol.path).map(|x| x.0).unwrap_or(0);
            set_status(&job.id, |s| {
                *s = Status { state: "ok".into(), message: msg, last_ok: crate::monitor::now_secs(), done: r.total, total: r.total, copied: r.copied, versioned: r.versioned, bytes: r.bytes, files: r.files, drive: vol.name.clone(), free, connected: true };
            });
            again
        }
        Err(e) => {
            crate::diag::warn(format!("外接硬碟備份失敗（{}）：{e}", job.share));
            crate::desktop::notify("HomeDrop 備份沒有完成", &e);
            set_status(&job.id, |s| {
                s.state = "error".into();
                s.message = e;
            });
            false
        }
    }
}

struct Report {
    busy: bool,
    copied: u64,
    versioned: u64,
    bytes: u64,
    total: u64,
    files: u64,
}

fn join(root: &Path, rel: &str) -> PathBuf {
    let mut p = root.to_path_buf();
    for s in rel.split('/') {
        p.push(s);
    }
    p
}

/// 把檔案移到「舊版本/<時間>/…」
fn to_versions(mirror: &Path, vroot: &Path, rel: &str) -> std::io::Result<()> {
    let dest = join(vroot, rel);
    if let Some(d) = dest.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::rename(join(mirror, rel), dest)
}

fn backup_once(st: &Arc<AppState>, job: &DriveJob, vol: &Volume) -> Result<Report, String> {
    let src = {
        let c = st.cfg.read().unwrap();
        if crate::license::active(&c).is_none() {
            return Err("需要 HomeDrop Pro 才能繼續備份".into());
        }
        c.share(&job.share).map(|s| s.path.clone()).ok_or("這個分享已被移除")?
    };
    if !src.is_dir() {
        return Err("要備份的資料夾不存在".into());
    }
    let base = vol.path.join(ROOT_DIR).join(&job.share);
    let mirror = base.join(LATEST);
    let vroot_parent = base.join(VERSIONS);
    let tmpdir = base.join(".homedrop-tmp");
    std::fs::create_dir_all(&mirror).map_err(|e| format!("無法寫入硬碟：{e}"))?;
    // busy：幾秒內剛改過、可能還在寫入的檔案，這輪先跳過（也不能當成已刪除）
    let (s, busy) = crate::sync::scan(&src);
    let (m, _) = crate::sync::scan(&mirror);
    if s.files.is_empty() && !m.files.is_empty() {
        return Err("要備份的資料夾是空的，為了安全先不動硬碟上的備份".into());
    }
    let stamp = chrono::Local::now().format("%Y-%m-%d %H.%M.%S").to_string();
    let vroot = vroot_parent.join(&stamp);

    // 要複製的：新的或改過的
    let todo: Vec<(&String, (u64, i64))> = s.files.iter().filter(|(p, v)| m.files.get(*p).is_none_or(|mv| !crate::sync::same(**v, *mv))).map(|(p, v)| (p, *v)).collect();
    let need: u64 = todo.iter().map(|(_, v)| v.0).sum();
    // 電腦上已經沒有的：移到舊版本
    let gone: Vec<&String> = m.files.keys().filter(|p| !s.files.contains_key(*p) && !busy.contains(*p)).collect();
    let total = (todo.len() + gone.len()) as u64;
    set_status(&job.id, |x| {
        x.total = total;
        x.drive = vol.name.clone();
    });
    prune(&vroot_parent, job.keep_days);
    let (free, total_space) = space(&vol.path).unwrap_or((u64::MAX, u64::MAX));
    // 留一點空間給檔案系統（小隨身碟留少一點）
    let margin = (total_space / 50).clamp(1024 * 1024, 64 * 1024 * 1024);
    // 改過的檔案舊版會移走（同一顆硬碟上搬移不佔空間），所以需要的空間大約是新內容的大小
    if need > free.saturating_sub(margin) {
        return Err(format!("外接硬碟空間不足：這次要寫入 {}，硬碟只剩 {}。可以清掉一些「舊版本」或換一顆大一點的硬碟", crate::upload::human(need), crate::upload::human(free)));
    }
    let mut r = Report { busy: false, copied: 0, versioned: 0, bytes: 0, total, files: 0 };
    let mut done = 0u64;
    std::fs::create_dir_all(&tmpdir).map_err(|e| e.to_string())?;
    for (rel, (size, mt)) in &todo {
        let from = join(&src, rel);
        let to = join(&mirror, rel);
        // 先寫暫存檔，完成才換上，避免拔硬碟時留下半個檔案
        let tmp = tmpdir.join(format!("{}.part", crate::config::random_hex(8)));
        let res = (|| -> std::io::Result<()> {
            std::fs::copy(&from, &tmp)?;
            let f = std::fs::OpenOptions::new().write(true).open(&tmp)?;
            f.set_modified(UNIX_EPOCH + Duration::from_millis((*mt).max(0) as u64))?;
            f.sync_all()?;
            drop(f);
            if to.exists() {
                to_versions(&mirror, &vroot, rel)?;
                r.versioned += 1;
            }
            if let Some(d) = to.parent() {
                std::fs::create_dir_all(d)?;
            }
            std::fs::rename(&tmp, &to)
        })();
        if let Err(e) = res {
            let _ = std::fs::remove_file(&tmp);
            if !vol.path.exists() {
                return Err("硬碟在備份途中被拔掉了，下次插上會接著備份".into());
            }
            return Err(format!("{rel}：{e}"));
        }
        r.copied += 1;
        r.bytes += size;
        done += 1;
        if done % 20 == 0 {
            set_status(&job.id, |x| x.done = done);
        }
    }
    for rel in gone {
        if to_versions(&mirror, &vroot, rel).is_ok() {
            r.versioned += 1;
        }
        done += 1;
    }
    // 空資料夾：電腦上有的建立；電腦上沒有了、硬碟上是空的就刪掉
    for d in &s.dirs {
        let _ = std::fs::create_dir_all(join(&mirror, d));
    }
    let mut extra: Vec<&String> = m.dirs.iter().filter(|d| !s.dirs.contains(*d)).collect();
    extra.sort_by_key(|d| std::cmp::Reverse(d.matches('/').count()));
    for d in extra {
        let _ = std::fs::remove_dir(join(&mirror, d)); // 只會刪空的
    }
    let _ = std::fs::remove_dir(&tmpdir);
    set_status(&job.id, |x| x.done = done);
    r.files = s.files.len() as u64;
    r.busy = !busy.is_empty();
    Ok(r)
}

/// 清掉超過保留天數的舊版本
fn prune(vroot_parent: &Path, keep_days: u32) {
    if keep_days == 0 {
        return;
    }
    let limit = chrono::Local::now() - chrono::Duration::days(keep_days as i64);
    for e in std::fs::read_dir(vroot_parent).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if let Ok(t) = chrono::NaiveDateTime::parse_from_str(&name, "%Y-%m-%d %H.%M.%S") {
            if t < limit.naive_local() {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
}
