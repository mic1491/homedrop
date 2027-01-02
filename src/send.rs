//! 打包後傳送：在開著 HomeDrop 的這台電腦上，把 ZIP 存到「下載」並選取好，或上傳到已連接的 Google Drive。
//! 只限本機管理員。一律由使用者按下才開始；上傳到 Drive 的檔案維持私人，不會自動分享。
//!
//!   POST /api/zip/{token}/save    → {"id"}   存到「下載」
//!   POST /api/zip/{token}/drive   → {"id"}   上傳到 Google Drive
//!   GET  /api/send/{id}           → 進度
//!   POST /api/send/{id}/cancel    → 取消（暫存檔會刪掉）

use crate::api::{St, Who, need_local};
use crate::state::{ApiErr, AppState, valid_name};
use axum::Json;
use axum::extract::{Path as AxPath, State};
use serde_json::{Value, json};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, Instant, SystemTime};

const KEEP: Duration = Duration::from_secs(3600);
const PART: (&str, &str) = (".homedrop-", ".zip.part");
/// 打包後至少要留給系統的空間
const SPARE: u64 = 100 * 1024 * 1024;

#[derive(Default)]
struct Status {
    phase: &'static str, // zip / upload / done / error / cancelled
    done: Option<Instant>,
    error: String,
    /// 完成後的檔名、大小、讀不到而略過的檔案數、Drive 連結
    name: String,
    size: u64,
    skipped: usize,
    link: Option<String>,
    path: Option<PathBuf>,
}

pub struct SendJob {
    total: AtomicU64,
    sent: AtomicU64,
    cancel: AtomicBool,
    status: Mutex<Status>,
}

impl SendJob {
    fn new() -> Arc<Self> {
        Arc::new(SendJob {
            total: AtomicU64::new(0),
            sent: AtomicU64::new(0),
            cancel: AtomicBool::new(false),
            status: Mutex::new(Status { phase: "zip", ..Default::default() }),
        })
    }
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
    fn phase(&self, p: &'static str, total: u64) {
        self.sent.store(0, Ordering::Relaxed);
        self.total.store(total, Ordering::Relaxed);
        self.status.lock().unwrap().phase = p;
    }
    fn view(&self) -> Value {
        let s = self.status.lock().unwrap();
        json!({
            "phase": s.phase, "sent": self.sent.load(Ordering::Relaxed), "total": self.total.load(Ordering::Relaxed),
            "error": s.error, "name": s.name, "size": s.size, "skipped": s.skipped, "link": s.link,
        })
    }
}

fn stopped() -> std::io::Error {
    std::io::Error::other("已取消")
}

/// 邊寫邊記進度；按了取消就中斷
struct Tracked<T> {
    inner: T,
    job: Arc<SendJob>,
}

impl<W: tokio::io::AsyncWrite + Unpin> tokio::io::AsyncWrite for Tracked<W> {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, b: &[u8]) -> Poll<std::io::Result<usize>> {
        if self.job.cancelled() {
            return Poll::Ready(Err(stopped()));
        }
        let r = Pin::new(&mut self.inner).poll_write(cx, b);
        if let Poll::Ready(Ok(n)) = r {
            self.job.sent.fetch_add(n as u64, Ordering::Relaxed);
        }
        r
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

impl<R: Read> Read for Tracked<R> {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        if self.job.cancelled() {
            return Err(stopped());
        }
        let n = self.inner.read(b)?;
        self.job.sent.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

/// 暫存檔：沒有成功改名就自動刪掉
struct Part(PathBuf);
impl Drop for Part {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn new_part(dir: &Path) -> std::io::Result<(Part, std::fs::File)> {
    let p = dir.join(format!("{}{}{}", PART.0, crate::config::random_hex(8), PART.1));
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    // 暫存資料夾可能是共用的，別讓同一台電腦的其他帳號讀到
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let f = o.open(&p)?;
    Ok((Part(p), f))
}

/// 上次當掉留下、超過一天的暫存檔
fn sweep(dir: &Path) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        let old = e.metadata().ok().filter(|m| m.is_file()).and_then(|m| m.modified().ok()).and_then(|t| SystemTime::now().duration_since(t).ok());
        if n.starts_with(PART.0) && n.ends_with(PART.1) && old.is_some_and(|d| d > Duration::from_secs(86400)) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// ZIP 檔名：不合法就換掉，太長就截短（留空間給「 (2).zip」）
fn zip_name(name: &str) -> String {
    let mut base = name.strip_suffix(".zip").unwrap_or(name).to_string();
    if !valid_name(&base) {
        base = "HomeDrop".into();
    }
    while base.len() > 200 {
        base.pop();
    }
    base.trim_end().to_string()
}

/// 先用新檔佔住名字再改名，不會蓋掉「下載」裡原有的檔案
fn place(part: Part, dir: &Path, base: &str) -> std::io::Result<PathBuf> {
    for i in 1..10_000 {
        let p = dir.join(if i == 1 { format!("{base}.zip") } else { format!("{base} ({i}).zip") });
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&p) {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
        if let Err(e) = std::fs::rename(&part.0, &p) {
            let _ = std::fs::remove_file(&p);
            return Err(e);
        }
        return Ok(p);
    }
    Err(std::io::Error::other("同名的檔案太多"))
}

fn fmt(b: u64) -> String {
    if b >= 1 << 30 { format!("{:.1} GB", b as f64 / (1u64 << 30) as f64) } else { format!("{:.0} MB", (b as f64 / (1 << 20) as f64).ceil()) }
}

fn enough(free: Option<u64>, need: u64) -> Result<(), ApiErr> {
    match free {
        Some(f) if f < need.saturating_add(SPARE) => Err(ApiErr::bad(format!("硬碟空間不足：打包約需要 {}，只剩 {}", fmt(need), fmt(f)))),
        _ => Ok(()),
    }
}

/// 打包到 dir 裡的暫存檔，回傳（暫存檔, 大小, 略過的檔案數）
async fn pack(job: &Arc<SendJob>, zip: crate::zip::ZipJob, dir: PathBuf) -> Result<(Part, u64, usize), ApiErr> {
    let (z, d) = (zip.clone(), dir.clone());
    let (m, free, made) = tokio::task::spawn_blocking(move || {
        sweep(&d);
        let m = crate::zip::measure(&z);
        (m, crate::drivebackup::space(&d).map(|s| s.0), new_part(&d))
    })
    .await
    .map_err(|e| ApiErr::internal(e.to_string()))?;
    let (part, f) = made?;
    enough(free, m.size)?;
    job.phase("zip", m.size);
    let w = Tracked { inner: tokio::io::BufWriter::with_capacity(256 * 1024, tokio::fs::File::from_std(f)), job: job.clone() };
    let skipped = crate::zip::write_zip(w, zip).await?;
    let size = tokio::fs::metadata(&part.0).await?.len();
    Ok((part, size, skipped))
}

fn downloads() -> Result<PathBuf, ApiErr> {
    let d = dirs::download_dir().or_else(|| dirs::home_dir().map(|h| h.join("Downloads"))).ok_or_else(|| ApiErr::bad("找不到「下載」資料夾"))?;
    std::fs::create_dir_all(&d)?;
    Ok(d)
}

async fn run_save(job: &Arc<SendJob>, zip: crate::zip::ZipJob, name: String) -> Result<(), ApiErr> {
    let dir = tokio::task::spawn_blocking(downloads).await.map_err(|e| ApiErr::internal(e.to_string()))??;
    let (part, size, skipped) = pack(job, zip, dir.clone()).await?;
    if job.cancelled() {
        return Err(stopped().into());
    }
    let p = place(part, &dir, &name)?;
    crate::desktop::reveal(&p);
    let mut s = job.status.lock().unwrap();
    s.name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
    (s.size, s.skipped, s.path) = (size, skipped, Some(p));
    Ok(())
}

async fn run_drive(st: &Arc<AppState>, job: &Arc<SendJob>, zip: crate::zip::ZipJob, name: String, account: String) -> Result<(), ApiErr> {
    let (part, size, skipped) = pack(job, zip, std::env::temp_dir()).await?;
    job.phase("upload", size);
    let (st, j, n) = (st.clone(), job.clone(), format!("{name}.zip"));
    let v = tokio::task::spawn_blocking(move || {
        let r = Tracked { inner: std::fs::File::open(&part.0)?, job: j };
        crate::cloud::send_zip(&st, &account, &n, size, r) // part 用完才刪
    })
    .await
    .map_err(|e| ApiErr::internal(e.to_string()))??;
    let mut s = job.status.lock().unwrap();
    s.name = v["name"].as_str().unwrap_or_default().to_string();
    (s.size, s.skipped) = (size, skipped);
    s.link = v["webViewLink"].as_str().filter(|l| l.starts_with("https://drive.google.com/")).map(str::to_string);
    Ok(())
}

pub async fn start(State(st): St, Who(w): Who, AxPath((token, to)): AxPath<(String, String)>) -> Result<Json<Value>, ApiErr> {
    need_local(&w)?;
    let account = match to.as_str() {
        "save" => None,
        // 先記住帳號：打包途中換了帳號就不傳，避免傳到別人的 Drive
        "drive" => Some(crate::cloud::account(&st).ok_or_else(|| ApiErr::bad("還沒連接 Google Drive"))?),
        _ => return Err(ApiErr::not_found()),
    };
    let zip = crate::zip::take(&st, &w, &token)?;
    let name = zip_name(zip.name());
    let id = crate::config::random_hex(16);
    let job = SendJob::new();
    {
        let mut m = st.sends.lock().unwrap();
        m.retain(|_, j| j.status.lock().unwrap().done.is_none_or(|t| t.elapsed() < KEEP));
        m.insert(id.clone(), job.clone());
    }
    st.monitor.log(&w, if account.is_some() { "打包上傳 Google Drive" } else { "打包到下載" }, format!("{name}.zip"));
    let busy = st.activity(); // 打包中不睡眠、不自動更新
    tokio::spawn(async move {
        let _busy = busy;
        let r = match account {
            Some(a) => run_drive(&st, &job, zip, name, a).await,
            None => run_save(&job, zip, name).await,
        };
        let mut s = job.status.lock().unwrap();
        s.done = Some(Instant::now());
        match r {
            Ok(()) => s.phase = "done",
            Err(_) if job.cancelled() => s.phase = "cancelled",
            Err(e) => {
                crate::diag::error(format!("打包傳送失敗：{}", e.1));
                s.phase = "error";
                s.error = e.1;
            }
        }
    });
    Ok(Json(json!({ "id": id })))
}

fn find(st: &AppState, id: &str) -> Result<Arc<SendJob>, ApiErr> {
    st.sends.lock().unwrap().get(id).cloned().ok_or_else(ApiErr::not_found)
}

pub async fn status(State(st): St, Who(w): Who, AxPath(id): AxPath<String>) -> Result<Json<Value>, ApiErr> {
    need_local(&w)?;
    Ok(Json(find(&st, &id)?.view()))
}

pub async fn cancel(State(st): St, Who(w): Who, AxPath(id): AxPath<String>) -> Result<Json<Value>, ApiErr> {
    need_local(&w)?;
    find(&st, &id)?.cancel.store(true, Ordering::Relaxed);
    Ok(Json(json!({ "ok": true })))
}

/// 再次在 Finder／檔案總管選取剛打包好的檔案
pub async fn reveal(State(st): St, Who(w): Who, AxPath(id): AxPath<String>) -> Result<Json<Value>, ApiErr> {
    need_local(&w)?;
    let p = find(&st, &id)?.status.lock().unwrap().path.clone().filter(|p| p.is_file()).ok_or_else(|| ApiErr::bad("檔案已經不在「下載」裡了"))?;
    crate::desktop::reveal(&p);
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("hd-send-{}", crate::config::random_hex(8)));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn never_overwrites_and_leaves_no_part() {
        let d = tmp();
        std::fs::write(d.join("相簿.zip"), b"mine").unwrap();
        let (part, _) = new_part(&d).unwrap();
        std::fs::write(&part.0, b"new").unwrap();
        assert_eq!(place(part, &d, "相簿").unwrap(), d.join("相簿 (2).zip"));
        assert_eq!(std::fs::read(d.join("相簿.zip")).unwrap(), b"mine");
        assert_eq!(std::fs::read(d.join("相簿 (2).zip")).unwrap(), b"new");
        let (p, _f) = new_part(&d).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&p.0).unwrap().permissions().mode() & 0o777, 0o600);
        }
        // 剛建立的暫存檔不能被當成殘留清掉；放超過一天的要清
        sweep(&d);
        assert!(p.0.exists());
        _f.set_modified(SystemTime::now() - Duration::from_secs(2 * 86400)).unwrap();
        drop(_f);
        sweep(&d);
        assert!(!p.0.exists());
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 2);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn names_and_space() {
        assert_eq!(zip_name("照片（3 項）.zip"), "照片（3 項）");
        assert_eq!(zip_name("../x.zip"), "HomeDrop");
        assert!(zip_name(&"長".repeat(100)).len() <= 200);
        assert!(enough(Some(SPARE), 1).is_err());
        assert!(enough(Some(SPARE + 1), 1).is_ok());
        assert!(enough(None, 1).is_ok());
    }

    #[test]
    fn cancel_stops_reading() {
        let job = SendJob::new();
        let mut r = Tracked { inner: &[1u8; 10][..], job: job.clone() };
        let mut b = [0u8; 4];
        assert_eq!(r.read(&mut b).unwrap(), 4);
        assert_eq!(job.sent.load(Ordering::Relaxed), 4);
        job.cancel.store(true, Ordering::Relaxed);
        assert!(r.read(&mut b).is_err());
    }
}
