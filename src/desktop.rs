//! 與桌面系統互動：開瀏覽器、選資料夾、在 Finder/檔案總管顯示、AirDrop。

use std::path::{Path, PathBuf};
use std::process::Command;

/// Windows 上執行外部指令時不要跳出黑色視窗
pub fn no_window(_c: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        _c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
}

fn spawn(cmd: &str, args: &[&str]) {
    let mut c = Command::new(cmd);
    c.args(args);
    no_window(&mut c);
    match c.spawn() {
        // 背景等待結束，避免殭屍行程
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
        }
        Err(e) => crate::diag::error(format!("無法執行 {cmd}: {e}")),
    }
}

/// 系統通知（右上角 / 右下角跳出）
pub fn notify(title: &str, body: &str) {
    let clean = |t: &str| t.replace(['"', '\'', '\\', '\n'], " ");
    let (title, body) = (clean(title), clean(body));
    if cfg!(target_os = "macos") {
        spawn("osascript", &["-e", &format!("display notification \"{body}\" with title \"{title}\"")]);
    } else if cfg!(windows) {
        let ps = format!(
            "Add-Type -AssemblyName System.Windows.Forms; Add-Type -AssemblyName System.Drawing; \
             $n = New-Object System.Windows.Forms.NotifyIcon; $n.Icon = [System.Drawing.SystemIcons]::Information; \
             $n.Visible = $true; $n.ShowBalloonTip(10000, '{title}', '{body}', 'Info'); Start-Sleep -Seconds 11; $n.Dispose()"
        );
        spawn("powershell", &["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps]);
    } else {
        spawn("notify-send", &[&title, &body]);
    }
}

pub fn open_url(url: &str) {
    if cfg!(target_os = "macos") {
        spawn("open", &[url]);
    } else if cfg!(windows) {
        spawn("rundll32", &["url.dll,FileProtocolHandler", url]);
    } else {
        spawn("xdg-open", &[url]);
    }
}

pub fn reveal(p: &Path) {
    let s = p.to_string_lossy();
    if cfg!(target_os = "macos") {
        spawn("open", &["-R", &s]);
    } else if cfg!(windows) {
        spawn("explorer", &[&format!("/select,{s}")]);
    } else {
        spawn("xdg-open", &[&p.parent().unwrap_or(p).to_string_lossy()]);
    }
}

/// 跳出系統原生的「選擇資料夾」視窗
pub fn pick_folder() -> Option<PathBuf> {
    let out = if cfg!(target_os = "macos") {
        Command::new("osascript")
            .args([
                "-e",
                "tell application \"System Events\" to activate",
                "-e",
                "POSIX path of (choose folder with prompt \"選擇要分享的資料夾\")",
            ])
            .output()
            .ok()?
    } else if cfg!(windows) {
        let ps = "Add-Type -AssemblyName System.Windows.Forms;\
                  $d = New-Object System.Windows.Forms.FolderBrowserDialog;\
                  $d.Description = '選擇要分享的資料夾';\
                  $f = New-Object System.Windows.Forms.Form; $f.TopMost = $true;\
                  if ($d.ShowDialog($f) -eq 'OK') { [Console]::OutputEncoding = [Text.Encoding]::UTF8; $d.SelectedPath }";
        let mut c = Command::new("powershell");
        c.args(["-NoProfile", "-STA", "-Command", ps]);
        no_window(&mut c);
        c.output().ok()?
    } else {
        Command::new("zenity").args(["--file-selection", "--directory"]).output().ok()?
    };
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() {
        return None;
    }
    let t = s.trim_end_matches(['/', '\\']);
    Some(PathBuf::from(if t.is_empty() || t.ends_with(':') { s.as_str() } else { t }))
}

const AIRDROP_JS: &str = include_str!("../assets/airdrop.js");

/// 在伺服器這台 Mac 上開啟 AirDrop 視窗傳送檔案
pub fn airdrop(files: &[PathBuf]) -> Result<(), String> {
    if !cfg!(target_os = "macos") {
        return Err("AirDrop 只支援 macOS".into());
    }
    if files.is_empty() || files.iter().any(|f| !f.is_file()) {
        return Err("請選擇檔案（AirDrop 不能傳資料夾）".into());
    }
    let script = crate::config::config_dir().join("airdrop.js");
    if std::fs::read_to_string(&script).ok().as_deref() != Some(AIRDROP_JS) {
        std::fs::write(&script, AIRDROP_JS).map_err(|e| e.to_string())?;
    }
    let mut c = Command::new("osascript");
    c.arg("-l").arg("JavaScript").arg(&script).args(files);
    let mut child = c.spawn().map_err(|e| e.to_string())?;
    std::thread::spawn(move || child.wait());
    Ok(())
}
