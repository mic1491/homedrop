//! 診斷紀錄：程式本身發生了什麼（啟動、錯誤、當機、憑證更新…），用來查問題。
//! 和「活動紀錄」（誰做了什麼）分開。檔案：設定資料夾/homedrop.log，超過 2 MB 輪替成 homedrop.1.log。
//! 不記密碼、不記檔案內容。

use std::io::{IsTerminal, Write};
use std::sync::Mutex;

static LOCK: Mutex<()> = Mutex::new(());
const MAX: u64 = 2 * 1024 * 1024;

pub fn path() -> std::path::PathBuf {
    crate::config::config_dir().join("homedrop.log")
}

fn stamp() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

pub fn write(level: &str, msg: &str) {
    let line = format!("{} [{level}] {}{}\n", stamp(), process_tag(), msg.replace('\n', " ⏎ "));
    // 從終端機執行時也印到螢幕（開機啟動 / 雙擊 App 時沒有終端機，只寫檔案）
    if std::io::stderr().is_terminal() {
        eprint!("{line}");
    }
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let p = path();
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if std::fs::metadata(&p).is_ok_and(|m| m.len() > MAX) {
        let _ = std::fs::rename(&p, p.with_extension("1.log"));
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
        let _ = f.write_all(line.as_bytes());
    }
}

/// 視窗行程與主行程寫同一個檔案，加上標記方便分辨
fn process_tag() -> &'static str {
    if std::env::args().any(|a| a == "--window") { "[視窗] " } else { "" }
}

pub fn info(msg: impl AsRef<str>) {
    write("資訊", msg.as_ref());
}
pub fn warn(msg: impl AsRef<str>) {
    write("警告", msg.as_ref());
}
pub fn error(msg: impl AsRef<str>) {
    write("錯誤", msg.as_ref());
}

/// 程式當掉（panic）時記下位置與原因
pub fn install_panic_hook() {
    std::panic::set_hook(Box::new(|p| {
        let msg = p
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| p.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "（未知）".into());
        let at = p.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        write("當機", &format!("{msg}（{at}）"));
    }));
}

/// 最近的紀錄（新的在前）
pub fn tail(limit: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for p in [path().with_extension("1.log"), path()] {
        if let Ok(s) = std::fs::read_to_string(&p) {
            lines.extend(s.lines().map(String::from));
        }
    }
    lines.into_iter().rev().take(limit).collect()
}

pub fn clear() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _ = std::fs::remove_file(path().with_extension("1.log"));
    let _ = std::fs::write(path(), b"");
}

/// 開機時記下環境，查問題時最常需要
pub fn startup_banner(port: u16) {
    info(format!(
        "HomeDrop {} 啟動（{} {}），連接埠 {port}，設定資料夾 {}",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        crate::config::config_dir().display()
    ));
    let nics: Vec<String> =
        crate::net::lan_nics().iter().map(|n| format!("{} {} {}", n.kind, n.name, n.ip)).collect();
    info(format!("網卡：{}", if nics.is_empty() { "（沒有找到區網 IP）".into() } else { nics.join("、") }));
}
