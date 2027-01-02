//! 一鍵更新：下載 → 驗證簽章 → 等傳輸結束 → 換新版 → 重開；新版打不開就換回舊版。
//!
//! 每次發佈附一個 `homedrop-update.json`：內容（版本、各平台檔名、SHA-256）用更新專用的 Ed25519 私鑰簽章。
//! App 內只有公鑰，所以就算下載來源被動手腳，也換不進不是作者發佈的檔案。
//! 換版後由「舊版程式」在旁邊看著新版有沒有正常啟動，新版整個壞掉時才還原得回來。

use crate::state::{ApiErr, AppState};
use axum::Json;
use base64::Engine;
use ring::signature::{self, Ed25519KeyPair, KeyPair};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// 更新專用公鑰（私鑰由作者離線保管，和授權碼的金鑰不同把）
///
/// 自動測試在編譯前設 HOMEDROP_UPDATE_PUBKEY 換成臨時金鑰；正式版不設，執行時也改不了
const PUBLIC_KEY: &str = match option_env!("HOMEDROP_UPDATE_PUBKEY") {
    Some(k) => k,
    None => "HAsBwQe1X9L5w3wBCzvkWGg_ATXgKRUHk8fuFSySrHQ",
};
pub const MANIFEST: &str = "homedrop-update.json";
const PLATFORM: &str = if cfg!(target_os = "macos") { "macos" } else if cfg!(windows) { "windows" } else { "linux" };
const MAX_SIZE: u64 = 300 * 1024 * 1024;
const BUNDLE_ID: &str = "com.homedrop.server";
/// 作者自用版放在 App 裡的檔案，換版時要留著
const KEEP: &[&str] = &["homedrop-license.txt", "google-oauth.json"];

fn b64() -> base64::engine::general_purpose::GeneralPurpose {
    base64::engine::general_purpose::URL_SAFE_NO_PAD
}

// ───────── 版本比較 ─────────

/// 正式版比同號的測試版新：1.1.0-beta.1 < 1.1.0-beta.2 < 1.1.0
pub fn is_newer(a: &str, b: &str) -> bool {
    fn parse(s: &str) -> Option<([u64; 3], Vec<(bool, u64, String)>)> {
        let s = s.trim().trim_start_matches('v');
        let s = s.split('+').next()?;
        let (core, pre) = s.split_once('-').map_or((s, ""), |(c, p)| (c, p));
        let mut n = [0u64; 3];
        let parts: Vec<_> = core.split('.').collect();
        if parts.len() > 3 {
            return None;
        }
        for (i, x) in parts.iter().enumerate() {
            n[i] = x.parse().ok()?;
        }
        let pre = pre.split('.').filter(|x| !x.is_empty()).map(|x| match x.parse::<u64>() {
            Ok(v) => (false, v, String::new()),
            Err(_) => (true, 0, x.to_string()),
        });
        Some((n, pre.collect()))
    }
    let (Some((an, ap)), Some((bn, bp))) = (parse(a), parse(b)) else { return false };
    if an != bn {
        return an > bn;
    }
    match (ap.is_empty(), bp.is_empty()) {
        (true, false) => true,
        (_, true) => false,
        _ => ap > bp,
    }
}

// ───────── 簽章過的更新清單 ─────────

#[derive(Serialize, Deserialize, Clone, Debug)]
struct FileInfo {
    name: String,
    sha256: String,
    size: u64,
}
#[derive(Serialize, Deserialize, Clone, Debug)]
struct Manifest {
    version: String,
    files: BTreeMap<String, FileInfo>,
}
#[derive(Serialize, Deserialize)]
struct Signed {
    data: String,
    sig: String,
}

fn open_manifest(text: &str, public_key: &str) -> Result<Manifest, String> {
    let s: Signed = serde_json::from_str(text).map_err(|_| "更新資訊格式不正確")?;
    let data = b64().decode(&s.data).map_err(|_| "更新資訊格式不正確")?;
    let sig = b64().decode(&s.sig).map_err(|_| "更新資訊格式不正確")?;
    let pk = b64().decode(public_key).map_err(|_| "程式內的更新公鑰損壞")?;
    signature::UnparsedPublicKey::new(&signature::ED25519, pk)
        .verify(&data, &sig)
        .map_err(|_| "更新檔的簽章不對，可能被動過手腳，已停止更新")?;
    serde_json::from_slice(&data).map_err(|_| "更新資訊格式不正確".into())
}

fn hash_file(p: &Path) -> Result<(String, u64), String> {
    let mut f = std::fs::File::open(p).map_err(|e| e.to_string())?;
    let (mut h, mut n, mut buf) = (Sha256::new(), 0u64, vec![0u8; 256 * 1024]);
    loop {
        let k = f.read(&mut buf).map_err(|e| e.to_string())?;
        if k == 0 {
            return Ok((hex::encode(h.finalize()), n));
        }
        h.update(&buf[..k]);
        n += k as u64;
    }
}

// ───────── 狀態（給設定頁顯示） ─────────

#[derive(Clone, Default, Serialize)]
pub struct Progress {
    /// "" / download / wait / install / restart / error
    phase: &'static str,
    version: String,
    done: u64,
    total: u64,
    error: Option<String>,
}
static PROGRESS: Mutex<Option<Progress>> = Mutex::new(None);

pub fn progress() -> Progress {
    PROGRESS.lock().unwrap().clone().unwrap_or_default()
}
fn set(f: impl FnOnce(&mut Progress)) {
    f(PROGRESS.lock().unwrap().get_or_insert_with(Progress::default));
}
fn begin(version: &str) -> bool {
    let mut g = PROGRESS.lock().unwrap();
    if g.as_ref().is_some_and(|p| !matches!(p.phase, "" | "error")) {
        return false;
    }
    *g = Some(Progress { phase: "download", version: version.into(), ..Default::default() });
    true
}

fn dir() -> PathBuf {
    crate::config::config_dir().join("update")
}

/// 上次更新的結果
#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Last {
    pub version: String,
    pub ok: bool,
    pub message: String,
    pub at: u64,
}
pub fn last() -> Option<Last> {
    serde_json::from_slice(&std::fs::read(dir().join("last.json")).ok()?).ok()
}
fn save_last(version: &str, ok: bool, message: &str) {
    let l = Last { version: version.into(), ok, message: message.into(), at: crate::monitor::now_secs() };
    let _ = std::fs::create_dir_all(dir());
    let _ = std::fs::write(dir().join("last.json"), serde_json::to_vec(&l).unwrap_or_default());
}

// ───────── 安裝位置 ─────────

/// 要換掉的東西：Mac 是整個 HomeDrop.app，Windows 是 exe
fn target() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().and_then(|p| p.canonicalize()).map_err(|e| e.to_string())?;
    if cfg!(target_os = "macos") {
        if exe.to_string_lossy().contains("/AppTranslocation/") {
            return Err("請先把 HomeDrop 拖到「應用程式」資料夾再更新".into());
        }
        exe.ancestors().nth(3).filter(|a| a.extension().is_some_and(|x| x == "app")).map(Path::to_path_buf).ok_or_else(|| "這個版本不是從 App 執行，不能自動更新".into())
    } else if cfg!(windows) {
        // canonicalize 會變成 \\?\ 開頭，改用原本的路徑
        std::env::current_exe().map_err(|e| e.to_string())
    } else {
        Err("Linux 版還不能自動更新".into())
    }
}
fn exe_in(target: &Path) -> PathBuf {
    if cfg!(target_os = "macos") { target.join("Contents/MacOS/homedrop") } else { target.to_path_buf() }
}
/// 放在旁邊的暫時名稱（同一顆硬碟才能瞬間改名）
fn sibling(target: &Path, tag: &str) -> PathBuf {
    let stem = target.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = target.extension().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    target.with_file_name(format!(".{stem}-{tag}.{ext}"))
}
fn remove(p: &Path) {
    let _ = if p.is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) };
}

pub fn supported() -> Result<(), String> {
    let t = target()?;
    let probe = sibling(&t, "write-test");
    std::fs::write(&probe, b"").map_err(|_| "沒有權限更改 HomeDrop 所在的資料夾，請手動下載更新".to_string())?;
    let _ = std::fs::remove_file(probe);
    Ok(())
}

// ───────── 下載與檢查 ─────────

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(30))
        .user_agent(&format!("HomeDrop/{}", crate::VERSION))
        .build()
}

fn fetch(url: &str, info: &FileInfo, out: &Path) -> Result<(), String> {
    let r = agent().get(url).call().map_err(|e| format!("下載失敗：{e}"))?;
    let mut src = r.into_reader().take(info.size + 1);
    let mut f = std::fs::File::create(out).map_err(|e| format!("無法存檔：{e}"))?;
    let mut buf = vec![0u8; 256 * 1024];
    let mut n = 0u64;
    loop {
        let k = src.read(&mut buf).map_err(|e| format!("下載中斷：{e}"))?;
        if k == 0 {
            break;
        }
        f.write_all(&buf[..k]).map_err(|e| format!("無法存檔：{e}"))?;
        n += k as u64;
        set(|p| p.done = n);
    }
    f.sync_all().map_err(|e| format!("無法存檔：{e}"))?;
    if n != info.size {
        return Err("下載不完整，請再試一次".into());
    }
    if hash_file(out)?.0 != info.sha256 {
        return Err("更新檔內容不對，可能被動過手腳，已停止更新".into());
    }
    Ok(())
}

/// 執行一個指令，最多等 secs 秒
fn run(c: &mut Command, secs: u64) -> Option<(bool, String)> {
    crate::desktop::no_window(c);
    let mut child = c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let t = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if t.elapsed() < Duration::from_secs(secs) => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    let mut s = String::new();
    child.stdout.take()?.read_to_string(&mut s).ok()?;
    Some((status.success(), s))
}

/// 把下載的檔案準備成可以直接換上去的樣子，放在舊版旁邊
fn prepare(file: &Path, work: &Path, target: &Path, version: &str) -> Result<PathBuf, String> {
    let fresh = sibling(target, "new");
    remove(&fresh);
    let res = (|| {
        if cfg!(target_os = "macos") {
            let un = work.join("unzipped");
            remove(&un);
            let ok = run(Command::new("/usr/bin/ditto").args(["-x", "-k"]).arg(file).arg(&un), 120);
            if !ok.is_some_and(|r| r.0) {
                return Err("解壓縮失敗（可能是硬碟空間不足）".to_string());
            }
            let app = std::fs::read_dir(&un).map_err(|e| e.to_string())?.flatten().map(|e| e.path())
                .find(|p| p.extension().is_some_and(|x| x == "app")).ok_or("更新檔裡找不到 HomeDrop")?;
            let id = run(Command::new("/usr/bin/plutil").args(["-extract", "CFBundleIdentifier", "raw", "-o", "-"]).arg(app.join("Contents/Info.plist")), 10);
            if id.is_none_or(|r| r.1.trim() != BUNDLE_ID) {
                return Err("更新檔不是 HomeDrop".into());
            }
            let res_dir = app.join("Contents/Resources");
            let mut kept = false;
            for k in KEEP {
                let old = target.join("Contents/Resources").join(k);
                if old.is_file() && !res_dir.join(k).exists() {
                    std::fs::copy(&old, res_dir.join(k)).map_err(|e| format!("無法保留授權檔：{e}"))?;
                    kept = true;
                }
            }
            if kept {
                // 內容變了要重新做 ad-hoc 簽章，否則 Apple 晶片的 Mac 會拒絕執行
                run(Command::new("/usr/bin/codesign").args(["--force", "--deep", "--sign", "-"]).arg(&app), 60);
            }
            if !run(Command::new("/usr/bin/codesign").args(["--verify", "--deep"]).arg(&app), 60).is_some_and(|r| r.0) {
                return Err("更新檔的 App 簽章檢查沒過".into());
            }
            if !run(Command::new("/usr/bin/ditto").arg(&app).arg(&fresh), 120).is_some_and(|r| r.0) {
                return Err("無法寫入新版（可能是硬碟空間不足）".into());
            }
        } else {
            std::fs::copy(file, &fresh).map_err(|e| format!("無法寫入新版：{e}"))?;
        }
        // 先試跑一次：確認這台電腦跑得動，而且版本正確
        match run(Command::new(exe_in(&fresh)).arg("--version"), 20) {
            Some((true, s)) if s.split(['（', ' ']).any(|w| w == version) => Ok(()),
            _ => Err("新版在這台電腦上無法執行，已停止更新".into()),
        }
    })();
    if res.is_err() {
        remove(&fresh);
    }
    res.map(|_| fresh)
}

// ───────── 主流程 ─────────

/// 開始更新（在背景執行）。reopen = 更新後要不要把視窗打開
pub fn start(st: Arc<AppState>, release: Release, reopen: bool) -> Result<(), String> {
    supported()?;
    if !begin(&release.version) {
        return Err("正在更新中".into());
    }
    std::thread::Builder::new()
        .name("homedrop-install".into())
        .spawn(move || {
            crate::diag::info(format!("開始更新到 v{}", release.version));
            let e = match install(&st, &release, reopen) {
                Ok(never) => match never {},
                Err(e) => e,
            };
            crate::diag::error(format!("更新失敗：{e}"));
            save_last(&release.version, false, &e);
            set(|p| {
                p.phase = "error";
                p.error = Some(e);
            });
        })
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// GitHub 上的一個發佈版本
#[derive(Clone, Default, Debug)]
pub struct Release {
    pub version: String,
    /// 檔名 → 下載網址
    pub assets: BTreeMap<String, String>,
}
impl Release {
    /// 這個平台的安裝檔網址
    pub fn file(&self) -> Option<&String> {
        self.assets.iter().find(|(n, _)| {
            let n = n.to_ascii_lowercase();
            match PLATFORM {
                "macos" => n.contains("macos") && n.ends_with(".zip"),
                "windows" => n.ends_with(".exe"),
                _ => false,
            }
        }).map(|(_, u)| u)
    }
    /// 有沒有這個平台的安裝檔（沒有就不要提示更新）
    pub fn has_platform(&self) -> bool {
        PLATFORM == "linux" || self.file().is_some()
    }
    pub fn one_click(&self) -> bool {
        self.assets.contains_key(MANIFEST)
    }
}

fn install(st: &AppState, rel: &Release, reopen: bool) -> Result<std::convert::Infallible, String> {
    let target = target()?;
    let work = dir();
    std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let url = rel.assets.get(MANIFEST).ok_or("這一版沒有提供自動更新，請手動下載")?;
    let mut text = String::new();
    agent().get(url).call().map_err(|e| format!("下載失敗：{e}"))?.into_reader().take(64 * 1024).read_to_string(&mut text).map_err(|e| e.to_string())?;
    let m = open_manifest(&text, PUBLIC_KEY)?;
    // 版本以簽章過的為準：不能拿舊版的清單來騙 App 降版
    if m.version != rel.version || !is_newer(&m.version, crate::VERSION) {
        return Err("更新資訊和版本對不上，已停止更新".into());
    }
    let info = m.files.get(PLATFORM).ok_or("這一版沒有這個系統的安裝檔")?;
    if info.size == 0 || info.size > MAX_SIZE {
        return Err("更新檔大小不正常".into());
    }
    let url = rel.assets.get(&info.name).ok_or("找不到安裝檔")?;
    for d in [work.as_path(), target.parent().unwrap_or(&work)] {
        if crate::drivebackup::space(d).is_some_and(|(free, _)| free < info.size * 6) {
            return Err("硬碟空間不足，請先清出一些空間".into());
        }
    }
    set(|p| p.total = info.size);
    let file = work.join("download.tmp");
    let r = fetch(url, info, &file).and_then(|_| prepare(&file, &work, &target, &m.version));
    remove(&file);
    remove(&work.join("unzipped"));
    let fresh = r?;

    // 等大家傳完：連續 5 秒沒有傳輸才換
    set(|p| p.phase = "wait");
    let mut idle = Instant::now();
    while idle.elapsed() < Duration::from_secs(5) {
        if st.active.load(Ordering::Relaxed) > 0 {
            idle = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(500));
    }

    set(|p| p.phase = "install");
    let backup = sibling(&target, "old");
    remove(&backup);
    // 新版可能會改寫設定，還原時要一起換回來
    let cfg_path = crate::config::config_path();
    let _ = std::fs::copy(&cfg_path, work.join("config.bak"));
    remove(&work.join("running.json"));
    std::fs::rename(&target, &backup).map_err(|e| {
        remove(&fresh);
        format!("無法換掉舊版（系統可能不允許修改 App）：{e}")
    })?;
    if let Err(e) = std::fs::rename(&fresh, &target) {
        let _ = std::fs::rename(&backup, &target);
        remove(&fresh);
        return Err(format!("無法放上新版，已還原：{e}"));
    }
    let plan = Plan { pid: std::process::id(), port: st.port, version: m.version.clone(), target: target.clone(), backup: backup.clone(), reopen };
    let mut c = Command::new(exe_in(&backup));
    c.arg("update-watch").arg(serde_json::to_string(&plan).unwrap()).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    detach(&mut c);
    if let Err(e) = c.spawn() {
        let _ = std::fs::rename(&target, &fresh);
        let _ = std::fs::rename(&backup, &target);
        remove(&fresh);
        return Err(format!("無法重新啟動，已還原：{e}"));
    }
    set(|p| p.phase = "restart");
    crate::diag::info(format!("換上 v{}，重新啟動", m.version));
    std::thread::sleep(Duration::from_millis(1500)); // 讓設定頁看得到「重新啟動中」
    crate::iso::eject_all();
    std::process::exit(0)
}

/// 監看程式不能跟著主程式一起結束
fn detach(c: &mut Command) {
    crate::desktop::no_window(c);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        c.process_group(0);
    }
}

// ───────── 監看新版啟動（由舊版程式執行） ─────────

#[derive(Serialize, Deserialize)]
struct Plan {
    pid: u32,
    port: u16,
    version: String,
    target: PathBuf,
    backup: PathBuf,
    reopen: bool,
}
#[derive(Serialize, Deserialize)]
struct Running {
    version: String,
    pid: u32,
    ready: bool,
}

fn write_running(ready: bool) {
    let r = Running { version: crate::VERSION.into(), pid: std::process::id(), ready };
    let p = dir().join("running.json");
    let tmp = dir().join("running.tmp");
    if std::fs::write(&tmp, serde_json::to_vec(&r).unwrap_or_default()).is_ok() {
        let _ = std::fs::rename(tmp, p);
    }
}
/// 主程式剛啟動時呼叫：先留下行程編號，卡住時監看程式才能結束它
pub fn mark_starting() {
    if dir().exists() {
        write_running(false);
    }
}
/// 伺服器真的跑起來後呼叫
pub fn mark_ready() {
    if !dir().exists() {
        return;
    }
    write_running(true);
    // 監看程式 60 秒內會決定要不要還原，之後才能清掉舊版
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(120));
        if let Ok(t) = target() {
            for tag in ["old", "new", "failed"] {
                remove(&sibling(&t, tag));
            }
        }
        remove(&dir().join("config.bak"));
    });
}

fn answering(port: u16) -> bool {
    let Ok(mut s) = std::net::TcpStream::connect_timeout(&std::net::SocketAddr::from(([127, 0, 0, 1], port)), Duration::from_secs(1)) else { return false };
    let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = s.write_all(b"GET /api/ping HTTP/1.0\r\nHost: localhost\r\n\r\n");
    let mut b = String::new();
    let _ = s.read_to_string(&mut b);
    b.contains("homedrop")
}
fn wait_port_free(port: u16, secs: u64) -> bool {
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(secs) {
        if std::net::TcpListener::bind(std::net::SocketAddr::from(([0, 0, 0, 0], port))).is_ok() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    false
}
fn kill(pid: u32) {
    #[cfg(unix)]
    unsafe {
        libc::kill(pid as i32, libc::SIGKILL);
    }
    #[cfg(windows)]
    {
        let mut c = Command::new("taskkill");
        c.args(["/F", "/PID", &pid.to_string()]);
        run(&mut c, 10);
    }
}
fn launch(p: &Plan) {
    let mut args = vec!["--port".to_string(), p.port.to_string()];
    if !p.reopen {
        args.push("--background".into());
    }
    let mut c;
    if cfg!(target_os = "macos") {
        // 用 open 開，系統才會把它當成正常打開的 App（權限、通知都正確）
        c = Command::new("/usr/bin/open");
        c.arg("-n");
        if let Ok(h) = std::env::var("HOMEDROP_HOME") {
            c.arg("--env").arg(format!("HOMEDROP_HOME={h}"));
        }
        c.arg(&p.target).arg("--args").args(args);
    } else {
        c = Command::new(&p.target);
        c.args(args);
    }
    c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    detach(&mut c);
    let _ = c.spawn();
}

/// homedrop update-watch <計畫>：內部使用
pub fn watch(plan: &str) {
    let Ok(p) = serde_json::from_str::<Plan>(plan) else { return };
    if !wait_port_free(p.port, 20) {
        kill(p.pid);
        wait_port_free(p.port, 10);
    }
    launch(&p);
    let running = || -> Option<Running> { serde_json::from_slice(&std::fs::read(dir().join("running.json")).ok()?).ok() };
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(60) {
        std::thread::sleep(Duration::from_millis(500));
        if running().is_some_and(|r| r.ready && r.version == p.version) && answering(p.port) {
            // 再看 5 秒，確定不是一開就當掉
            std::thread::sleep(Duration::from_secs(5));
            if answering(p.port) {
                crate::diag::info(format!("已更新到 v{}", p.version));
                save_last(&p.version, true, "");
                crate::desktop::notify("HomeDrop 已更新", &format!("現在是 v{}", p.version));
                return;
            }
        }
    }
    // 新版沒有正常啟動 → 換回舊版
    if let Some(r) = running() {
        kill(r.pid);
    }
    wait_port_free(p.port, 10);
    let failed = sibling(&p.target, "failed");
    remove(&failed);
    let _ = std::fs::rename(&p.target, &failed);
    // Windows 可以幫執行中的 exe 改名，所以這裡直接換回去
    if let Err(e) = std::fs::rename(&p.backup, &p.target) {
        let _ = std::fs::rename(&failed, &p.target);
        crate::diag::error(format!("無法換回舊版：{e}"));
        return;
    }
    remove(&failed);
    let _ = std::fs::copy(dir().join("config.bak"), crate::config::config_path());
    let msg = "新版沒有正常啟動，已自動換回原本的版本";
    crate::diag::error(format!("v{}：{msg}", p.version));
    save_last(&p.version, false, msg);
    launch(&p);
    crate::desktop::notify("HomeDrop 更新沒有成功", msg);
}

// ───────── 作者用：產生更新金鑰、簽發佈檔 ─────────

/// homedrop update-keygen <資料夾>
pub fn cli_keygen(dir: &str) -> Result<(), String> {
    let pk8 = Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new()).map_err(|_| "產生金鑰失敗")?;
    let kp = Ed25519KeyPair::from_pkcs8(pk8.as_ref()).map_err(|_| "金鑰格式錯誤")?;
    let dir = Path::new(dir);
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let p = dir.join("homedrop-update-private.pk8");
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    o.open(&p).and_then(|mut f| f.write_all(pk8.as_ref())).map_err(|e| format!("{}：{e}（已存在的金鑰不會覆蓋）", p.display()))?;
    let public = b64().encode(kp.public_key().as_ref());
    std::fs::write(dir.join("homedrop-update-public.txt"), &public).map_err(|e| e.to_string())?;
    println!("{public}");
    Ok(())
}

/// homedrop update-sign --key 私鑰 --version 版本 [--macos zip] [--windows exe] --out homedrop-update.json
pub fn cli_sign(key: &str, version: &str, files: &[(&str, String)], out: &str) -> Result<(), String> {
    let kp = Ed25519KeyPair::from_pkcs8(&std::fs::read(key).map_err(|e| format!("讀不到私鑰：{e}"))?).map_err(|_| "私鑰格式錯誤")?;
    let mut m = Manifest { version: version.trim_start_matches('v').into(), files: BTreeMap::new() };
    for (plat, path) in files {
        let p = Path::new(path);
        let (sha256, size) = hash_file(p).map_err(|e| format!("{path}：{e}"))?;
        let name = p.file_name().ok_or("檔名不正確")?.to_string_lossy().into_owned();
        m.files.insert(plat.to_string(), FileInfo { name, sha256, size });
    }
    if m.files.is_empty() {
        return Err("請用 --macos 或 --windows 指定安裝檔".into());
    }
    let data = serde_json::to_vec(&m).map_err(|e| e.to_string())?;
    let text = serde_json::to_string(&Signed { sig: b64().encode(kp.sign(&data).as_ref()), data: b64().encode(&data) }).unwrap();
    if open_manifest(&text, PUBLIC_KEY).is_err() {
        return Err("這把私鑰和程式裡的公鑰不是一對，簽了使用者也無法更新".into());
    }
    std::fs::write(out, text).map_err(|e| e.to_string())?;
    println!("已簽章：{out}（v{}，{}）", m.version, m.files.keys().cloned().collect::<Vec<_>>().join("、"));
    Ok(())
}

// ───────── API ─────────

/// POST /api/update/install
pub async fn api_install(axum::extract::State(st): crate::api::St, crate::api::Who(w): crate::api::Who) -> Result<Json<Value>, ApiErr> {
    if !w.is_admin() {
        return Err(ApiErr::forbidden());
    }
    let rel = crate::extras::newer_release().ok_or_else(|| ApiErr::bad("已經是最新版本"))?;
    if !rel.one_click() {
        return Err(ApiErr::bad("這一版沒有提供自動更新，請手動下載"));
    }
    st.monitor.log(&w, "更新 HomeDrop", format!("v{}", rel.version));
    let local = w.local;
    start(st, rel, local).map_err(ApiErr::bad)?;
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_order() {
        assert!(is_newer("1.1.0", "1.1.0-beta.1"));
        assert!(is_newer("1.1.0-beta.10", "1.1.0-beta.2"));
        assert!(is_newer("v1.0.2", "1.0.1"));
        assert!(is_newer("0.10.0", "0.9.9"));
        assert!(!is_newer("1.0.1", "1.1.0-beta.1"));
        assert!(!is_newer("1.1.0-beta.1", "1.1.0"));
        assert!(!is_newer("1.1.0", "1.1.0"));
        assert!(!is_newer("亂寫", "1.0.0"));
    }

    #[test]
    fn manifest_signature() {
        let new = || {
            let k = Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new()).unwrap();
            Ed25519KeyPair::from_pkcs8(k.as_ref()).unwrap()
        };
        let (kp, other) = (new(), new());
        let pk = |k: &Ed25519KeyPair| b64().encode(k.public_key().as_ref());
        let data = br#"{"version":"9.9.9","files":{}}"#;
        let make = |d: &[u8], s: &[u8]| serde_json::to_string(&Signed { data: b64().encode(d), sig: b64().encode(s) }).unwrap();
        let sig = kp.sign(data);
        assert_eq!(open_manifest(&make(data, sig.as_ref()), &pk(&kp)).unwrap().version, "9.9.9");
        assert!(open_manifest(&make(br#"{"version":"9.9.8","files":{}}"#, sig.as_ref()), &pk(&kp)).is_err());
        assert!(open_manifest(&make(data, sig.as_ref()), &pk(&other)).is_err());
        assert!(open_manifest("{}", &pk(&kp)).is_err());
    }

    #[test]
    fn platform_assets() {
        let r = |names: &[&str]| Release { version: "1".into(), assets: names.iter().map(|n| (n.to_string(), String::new())).collect() };
        assert!(!r(&["SHA256SUMS.txt"]).has_platform() || PLATFORM == "linux");
        assert!(r(&["HomeDrop-macOS.zip", "HomeDrop.exe"]).has_platform());
    }
}
