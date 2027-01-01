//! 桌面小雲朵：把這台電腦上的檔案拖到雲朵，複製進分享資料夾。
//! 只限本機管理員，而且要從 localhost 進來。一律複製，不動原本的檔案，同名不覆蓋。
//!
//!   GET/POST /api/admin/puff            → 設定
//!   POST     /api/admin/puff/copy       → {"id"}
//!   GET/POST /api/admin/puff/job/{id}   → 進度／取消
//!   POST     /api/admin/puff/reveal/{id}→ 在 Finder／檔案總管顯示

use crate::api::{St, Who, need_local};
use crate::state::ApiErr;
use axum::Json;
use axum::extract::{Path as AxPath, State};
use axum::http::HeaderMap;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime};

/// 複製中的暫存資料夾，放在目的資料夾裡，全部成功才改名出來
pub const STAGE: &str = ".homedrop-puff-";
const SPARE: u64 = 100 * 1024 * 1024;
const KEEP: Duration = Duration::from_secs(3600);

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Cfg {
    pub on: bool,
    /// 直接放在雲朵上時，存到哪個分享
    pub share: String,
    /// 不要出現在泡泡裡的分享
    pub hidden: Vec<String>,
    /// 有全螢幕程式時先躲起來（Windows；Mac 的全螢幕桌面本來就看不到）
    pub fullscreen: bool,
}

impl Default for Cfg {
    fn default() -> Self {
        Cfg { on: false, share: String::new(), hidden: vec![], fullscreen: true }
    }
}

#[derive(Default)]
struct Done {
    phase: &'static str, // copy / done / error / cancelled
    error: String,
    share: String,
    names: Vec<String>,
    paths: Vec<PathBuf>,
    /// 只放了一個檔案（可以產生 QR Code）
    file: bool,
    skipped: usize,
    at: Option<Instant>,
}

#[derive(Default)]
struct Job {
    total: AtomicU64,
    sent: AtomicU64,
    cancel: AtomicBool,
    done: Mutex<Done>,
}

static JOBS: LazyLock<Mutex<HashMap<String, Arc<Job>>>> = LazyLock::new(Default::default);

type R = Result<Json<Value>, ApiErr>;

fn here(w: &crate::auth::Ident, h: &HeaderMap) -> Result<(), ApiErr> {
    need_local(w)?;
    if crate::auth::host_is_local(h) { Ok(()) } else { Err(ApiErr::forbidden()) }
}

pub async fn get(State(st): St, Who(w): Who, h: HeaderMap) -> R {
    here(&w, &h)?;
    let c = st.cfg.read().unwrap();
    let names: Vec<&str> = c.shares.iter().map(|s| s.name.as_str()).collect();
    let share = names.iter().find(|n| **n == c.puff.share).or(names.first()).copied().unwrap_or("");
    Ok(Json(json!({
        "supported": st.ui_puff.lock().unwrap().is_some(),
        "os": std::env::consts::OS,
        "on": c.puff.on, "share": share, "fullscreen": c.puff.fullscreen,
        "shares": names.iter().map(|n| json!({ "name": n, "shown": !c.puff.hidden.iter().any(|x| x == n) })).collect::<Vec<_>>(),
    })))
}

#[derive(Deserialize)]
pub struct SetB {
    on: Option<bool>,
    share: Option<String>,
    fullscreen: Option<bool>,
    hidden: Option<Vec<String>>,
}

pub async fn set(State(st): St, Who(w): Who, h: HeaderMap, Json(b): Json<SetB>) -> R {
    here(&w, &h)?;
    if b.on == Some(true) && st.ui_puff.lock().unwrap().is_none() {
        return Err(ApiErr::bad("小雲朵只能在 Mac 和 Windows 的桌面使用"));
    }
    st.update(|c| {
        if let Some(s) = b.share {
            if !c.shares.iter().any(|x| x.name == s) {
                return Err(ApiErr::not_found());
            }
            c.puff.share = s;
        }
        if let Some(v) = b.hidden {
            c.puff.hidden = v.into_iter().filter(|n| c.shares.iter().any(|s| s.name == *n)).collect();
        }
        c.puff.on = b.on.unwrap_or(c.puff.on);
        c.puff.fullscreen = b.fullscreen.unwrap_or(c.puff.fullscreen);
        Ok(())
    })?;
    if let Some(f) = st.ui_puff.lock().unwrap().as_ref() {
        f();
    }
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct CopyB {
    share: String,
    paths: Vec<PathBuf>,
}

pub async fn copy(State(st): St, Who(w): Who, h: HeaderMap, Json(b): Json<CopyB>) -> R {
    here(&w, &h)?;
    let root = st.cfg.read().unwrap().shares.iter().find(|s| s.name == b.share).map(|s| s.path.clone()).ok_or_else(ApiErr::not_found)?;
    if b.paths.is_empty() {
        return Err(ApiErr::bad("沒有收到檔案"));
    }
    let id = crate::config::random_hex(8);
    let job = Arc::new(Job::default());
    *job.done.lock().unwrap() = Done { phase: "copy", share: b.share.clone(), ..Done::default() };
    {
        let mut m = JOBS.lock().unwrap();
        m.retain(|_, j| j.done.lock().unwrap().at.is_none_or(|t| t.elapsed() < KEEP));
        m.insert(id.clone(), job.clone());
    }
    tokio::task::spawn_blocking(move || {
        let _busy = st.activity();
        let r = run(&root, &b.paths, &job);
        st.timeline.lock().unwrap().clear();
        if let Ok(o) = &r {
            let first = o.paths.first().and_then(|p| p.file_name()).unwrap_or_default().to_string_lossy();
            let more = if o.paths.len() > 1 { format!(" 等 {} 個", o.paths.len()) } else { String::new() };
            st.monitor.log(&w, "小雲朵放入", format!("{}/{first}{more}", b.share));
        }
        let mut d = job.done.lock().unwrap();
        d.at = Some(Instant::now());
        match r {
            Ok(o) => {
                d.phase = "done";
                d.names = o.paths.iter().map(|p| p.file_name().unwrap_or_default().to_string_lossy().into_owned()).collect();
                (d.paths, d.file, d.skipped) = (o.paths, o.file, o.skipped);
            }
            Err(_) if job.cancel.load(Ordering::Relaxed) => d.phase = "cancelled",
            Err(e) => {
                crate::diag::warn(format!("小雲朵複製失敗：{e}"));
                (d.phase, d.error) = ("error", e);
            }
        }
    });
    Ok(Json(json!({ "id": id })))
}

fn job(id: &str) -> Result<Arc<Job>, ApiErr> {
    JOBS.lock().unwrap().get(id).cloned().ok_or_else(ApiErr::not_found)
}

pub async fn status(Who(w): Who, h: HeaderMap, AxPath(id): AxPath<String>) -> R {
    here(&w, &h)?;
    let j = job(&id)?;
    let d = j.done.lock().unwrap();
    Ok(Json(json!({
        "phase": d.phase, "error": d.error, "share": d.share, "names": d.names, "file": d.file, "skipped": d.skipped,
        "sent": j.sent.load(Ordering::Relaxed), "total": j.total.load(Ordering::Relaxed),
    })))
}

pub async fn cancel(Who(w): Who, h: HeaderMap, AxPath(id): AxPath<String>) -> R {
    here(&w, &h)?;
    job(&id)?.cancel.store(true, Ordering::Relaxed);
    Ok(Json(json!({ "ok": true })))
}

pub async fn reveal(Who(w): Who, h: HeaderMap, AxPath(id): AxPath<String>) -> R {
    here(&w, &h)?;
    let p = job(&id)?.done.lock().unwrap().paths.first().cloned().filter(|p| p.exists()).ok_or_else(ApiErr::not_found)?;
    crate::desktop::reveal(&p);
    Ok(Json(json!({ "ok": true })))
}

// ───────── 複製 ─────────

struct Out {
    paths: Vec<PathBuf>,
    file: bool,
    skipped: usize,
}

/// 離開時清掉自己建立的暫存資料夾（成功時裡面已經是空的）
struct Stage(PathBuf);
impl Drop for Stage {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn why(p: &Path, e: &std::io::Error) -> String {
    let n = p.file_name().unwrap_or_default().to_string_lossy();
    match e.kind() {
        std::io::ErrorKind::PermissionDenied => format!("沒有權限：{n}"),
        std::io::ErrorKind::NotFound => format!("找不到：{n}"),
        std::io::ErrorKind::StorageFull => "磁碟空間不足".into(),
        _ => format!("{n}：{e}"),
    }
}

/// 算大小；捷徑（符號連結）和特殊檔案不複製，免得把分享資料夾以外的東西帶進來
fn measure(p: &Path, j: &Job, skipped: &mut usize) -> Result<u64, String> {
    if j.cancel.load(Ordering::Relaxed) {
        return Err("已取消".into());
    }
    let m = std::fs::symlink_metadata(p).map_err(|e| why(p, &e))?;
    if m.is_file() {
        return Ok(m.len());
    }
    if !m.is_dir() {
        *skipped += 1;
        return Ok(0);
    }
    let mut n = 0;
    for e in std::fs::read_dir(p).map_err(|e| why(p, &e))? {
        n += measure(&e.map_err(|e| why(p, &e))?.path(), j, skipped)?;
    }
    Ok(n)
}

fn put(src: &Path, dst: &Path, j: &Job, buf: &mut [u8]) -> Result<(), String> {
    let m = std::fs::symlink_metadata(src).map_err(|e| why(src, &e))?;
    if m.is_dir() {
        std::fs::create_dir(dst).map_err(|e| why(src, &e))?;
        for e in std::fs::read_dir(src).map_err(|e| why(src, &e))? {
            let e = e.map_err(|e| why(src, &e))?;
            put(&e.path(), &dst.join(safe(&e.file_name())), j, buf)?;
        }
        return Ok(());
    }
    if !m.is_file() {
        return Ok(());
    }
    let mut r = std::fs::File::open(src).map_err(|e| why(src, &e))?;
    let mut w = std::fs::OpenOptions::new().write(true).create_new(true).open(dst).map_err(|e| why(src, &e))?;
    loop {
        if j.cancel.load(Ordering::Relaxed) {
            return Err("已取消".into());
        }
        let n = r.read(buf).map_err(|e| why(src, &e))?;
        if n == 0 {
            break;
        }
        w.write_all(&buf[..n]).map_err(|e| why(src, &e))?;
        j.sent.fetch_add(n as u64, Ordering::Relaxed);
    }
    if let Ok(t) = m.modified() {
        let _ = w.set_modified(t);
    }
    // 保留「可執行」，Mac 的 App 複製後才打得開
    #[cfg(unix)]
    let _ = std::fs::set_permissions(dst, m.permissions());
    Ok(())
}

/// Mac 可以用、但 HomeDrop 打不開的檔名（例如有 ? 或 <），換成底線
fn safe(name: &std::ffi::OsStr) -> String {
    let n = name.to_string_lossy();
    if crate::state::valid_name(&n) {
        return n.into_owned();
    }
    let s: String = n.chars().map(|c| if c.is_control() || r#"<>:"|?*\/"#.contains(c) { '_' } else { c }).collect();
    let s = s.trim_end_matches([' ', '.']);
    if crate::state::valid_name(s) { s.into() } else { format!("_{s}") }
}

fn free_name(root: &Path, name: &str, dir: bool) -> PathBuf {
    let p = root.join(name);
    if std::fs::symlink_metadata(&p).is_err() {
        return p;
    }
    if !dir {
        return crate::upload::unique_name(&p);
    }
    (2..).map(|i| root.join(format!("{name} ({i})"))).find(|c| std::fs::symlink_metadata(c).is_err()).unwrap()
}

/// 上次當掉留下、超過一天的暫存資料夾
fn sweep(root: &Path) {
    for e in std::fs::read_dir(root).into_iter().flatten().flatten() {
        let old = e.metadata().ok().filter(|m| m.is_dir()).and_then(|m| m.modified().ok()).and_then(|t| SystemTime::now().duration_since(t).ok());
        if e.file_name().to_string_lossy().starts_with(STAGE) && old.is_some_and(|d| d > Duration::from_secs(86400)) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

fn run(root: &Path, paths: &[PathBuf], j: &Job) -> Result<Out, String> {
    let root = root.canonicalize().ok().filter(|p| p.is_dir()).ok_or("分享資料夾不存在，可能是硬碟沒接上")?;
    let (mut from, mut total, mut skipped) = (Vec::new(), 0, 0);
    for p in paths {
        // 只解析上一層：放進來的捷徑本身要看得出是捷徑
        let (Some(name), Some(dir)) = (p.file_name().filter(|_| p.is_absolute()), p.parent()) else {
            return Err("不能放整顆硬碟，請選裡面的檔案或資料夾".into());
        };
        let dir = dir.canonicalize().map_err(|e| why(p, &e))?;
        let src = dir.join(name);
        if dir == root {
            continue; // 本來就在這個資料夾
        }
        if root.starts_with(src.canonicalize().map_err(|e| why(p, &e))?) {
            return Err("不能把資料夾放進它自己裡面".into());
        }
        let m = std::fs::symlink_metadata(&src).map_err(|e| why(p, &e))?;
        if !m.is_file() && !m.is_dir() {
            skipped += 1;
            continue;
        }
        total += measure(&src, j, &mut skipped)?;
        from.push((src, m.is_dir()));
    }
    if from.is_empty() {
        return Err(if skipped > 0 { "捷徑不能放進來，請放原本的檔案" } else { "檔案已經在這個資料夾裡了" }.into());
    }
    j.total.store(total, Ordering::Relaxed);
    if crate::drivebackup::space(&root).is_some_and(|(free, _)| free < total.saturating_add(SPARE)) {
        return Err("磁碟空間不足".into());
    }
    sweep(&root);
    let stage = Stage(root.join(format!("{STAGE}{}", crate::config::random_hex(8))));
    std::fs::create_dir(&stage.0).map_err(|e| why(&root, &e))?;
    let mut buf = vec![0; 1024 * 1024];
    for (i, (src, _)) in from.iter().enumerate() {
        put(src, &stage.0.join(i.to_string()), j, &mut buf)?;
    }
    let file = from.len() == 1 && !from[0].1;
    let mut out = Vec::new();
    for (i, (src, dir)) in from.iter().enumerate() {
        let to = free_name(&root, &safe(src.file_name().unwrap()), *dir);
        if let Err(e) = std::fs::rename(stage.0.join(i.to_string()), &to) {
            // 全部放進去才算數：已經放出來的收回暫存，離開時一起清掉
            for (k, p) in out.iter().enumerate() {
                let _ = std::fs::rename(p, stage.0.join(k.to_string()));
            }
            return Err(why(src, &e));
        }
        out.push(to);
    }
    Ok(Out { paths: out, file, skipped })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct T(PathBuf);
    impl Drop for T {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn dirs() -> (T, PathBuf, PathBuf) {
        let t = std::env::temp_dir().join(format!("hd-puff-{}", crate::config::random_hex(6)));
        let (a, b) = (t.join("來源 & it's"), t.join("分享"));
        std::fs::create_dir_all(a.join("夾/深")).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(a.join("一.txt"), "one").unwrap();
        std::fs::write(a.join("夾/深/二.bin"), vec![7u8; 3_000_000]).unwrap();
        (T(t), a, b)
    }
    fn ls(p: &Path) -> Vec<String> {
        let mut v: Vec<_> = std::fs::read_dir(p).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }

    #[test]
    fn copies_without_overwriting() {
        let (_t, a, b) = dirs();
        let src = [a.join("一.txt"), a.join("夾")];
        for _ in 0..2 {
            let j = Job::default();
            let o = run(&b, &src, &j).unwrap();
            assert_eq!((o.paths.len(), o.file, o.skipped), (2, false, 0));
            assert_eq!(j.sent.load(Ordering::Relaxed), 3_000_003);
        }
        assert_eq!(ls(&b), ["一 (2).txt", "一.txt", "夾", "夾 (2)"]);
        assert_eq!(std::fs::read(b.join("夾 (2)/深/二.bin")).unwrap(), vec![7u8; 3_000_000]);
        assert!(a.join("一.txt").exists() && a.join("夾/深/二.bin").exists());
        let m = |p: PathBuf| std::fs::metadata(p).unwrap().modified().unwrap();
        assert_eq!(m(a.join("一.txt")), m(b.join("一.txt")));
        assert!(run(&b, &src[..1], &Job::default()).unwrap().file);
    }

    #[test]
    fn refuses_bad_drops() {
        let (t, a, b) = dirs();
        std::fs::write(b.join("here"), "").unwrap();
        let err = |p: PathBuf| run(&b, &[p], &Job::default()).err().unwrap();
        assert!(err(b.join("here")).contains("已經在"));
        assert!(err(t.0.clone()).contains("它自己"));
        assert!(err(b.clone()).contains("它自己"));
        assert!(err(a.join("沒有")).contains("找不到"));
        assert!(err("一.txt".into()).contains("硬碟"));
        let j = Job::default();
        j.cancel.store(true, Ordering::Relaxed);
        assert!(run(&b, &[a.join("夾")], &j).is_err());
        assert_eq!(ls(&b), ["here"]);
    }

    #[cfg(unix)]
    #[test]
    fn leaves_nothing_behind_on_failure() {
        let (_t, a, b) = dirs();
        std::os::unix::fs::symlink("/etc/passwd", a.join("夾/link")).unwrap();
        let o = run(&b, &[a.join("夾")], &Job::default()).unwrap();
        assert_eq!(o.skipped, 1);
        assert!(!b.join("夾/link").exists());
        std::fs::write(a.join("夾/a?<b>.txt"), "x").unwrap();
        std::fs::write(a.join("為何?.txt"), "y").unwrap();
        run(&b, &[a.join("夾"), a.join("為何?.txt")], &Job::default()).unwrap();
        assert!(b.join("夾 (2)/a__b_.txt").exists() && b.join("為何_.txt").exists());
        std::fs::remove_dir_all(b.join("夾 (2)")).unwrap();
        std::fs::remove_file(b.join("為何_.txt")).unwrap();
        assert!(run(&b, &[a.join("夾/link")], &Job::default()).err().unwrap().contains("捷徑"));
        // 第二個改名失敗（名稱加上編號會太長）時，第一個也要收回
        let long = "x".repeat(255);
        std::fs::write(a.join(&long), "new").unwrap();
        std::fs::write(b.join(&long), "old").unwrap();
        assert!(run(&b, &[a.join("一.txt"), a.join(&long)], &Job::default()).is_err());
        assert_eq!(std::fs::read(b.join(&long)).unwrap(), b"old");
        std::fs::remove_file(b.join(&long)).unwrap();
        assert_eq!(ls(&b), ["夾"]);
    }
}
