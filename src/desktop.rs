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
    run(c, cmd);
}

fn run(mut c: Command, cmd: &str) {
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

/// 分享路徑在 Windows 會帶 \\?\ 開頭，檔案總管不認得
fn plain(p: &Path) -> String {
    let s = p.to_string_lossy();
    match s.strip_prefix(r"\\?\UNC\") {
        Some(r) => format!(r"\\{r}"),
        None => s.strip_prefix(r"\\?\").unwrap_or(&s).to_string(),
    }
}

pub fn reveal(p: &Path) {
    let s = plain(p);
    if cfg!(target_os = "macos") {
        spawn("open", &["-R", &s]);
    } else if cfg!(windows) {
        // 檔名有空白時，引號要包在路徑外面，不能包住整個參數
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let mut c = Command::new("explorer");
            c.raw_arg(format!("/select,\"{s}\""));
            run(c, "explorer");
        }
    } else {
        spawn("xdg-open", &[&p.parent().unwrap_or(p).to_string_lossy()]);
    }
}

/// 在 Finder／檔案總管打開資料夾
pub fn open_dir(p: &Path) {
    let cmd = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    spawn(cmd, &[&plain(p)]);
}

/// 選資料夾的起點：常用資料夾與各顆硬碟。不碰硬碟內容，離線的網路磁碟才不會卡住
pub fn places() -> Vec<(String, PathBuf)> {
    let mut v: Vec<(String, PathBuf)> = [
        ("桌面", dirs::desktop_dir()),
        ("下載", dirs::download_dir()),
        ("文件", dirs::document_dir()),
        ("圖片", dirs::picture_dir()),
        ("影片", dirs::video_dir()),
        ("音樂", dirs::audio_dir()),
        ("個人資料夾", dirs::home_dir()),
    ]
    .into_iter()
    .filter_map(|(n, p)| Some((n.to_string(), p?)))
    .collect();
    #[cfg(windows)]
    {
        let mask = unsafe { windows_sys::Win32::Storage::FileSystem::GetLogicalDrives() };
        v.extend((0..26u8).filter(|i| mask & (1 << i) != 0).map(|i| {
            let d = (b'A' + i) as char;
            (format!("{d}:"), PathBuf::from(format!("{d}:\\")))
        }));
    }
    #[cfg(target_os = "macos")]
    v.extend(subdirs(std::path::Path::new("/Volumes")).unwrap_or_default());
    #[cfg(all(unix, not(target_os = "macos")))]
    v.push(("/".into(), PathBuf::from("/")));
    v
}

/// 列出一層子資料夾（略過隱藏的），依名稱排序
pub fn subdirs(p: &std::path::Path) -> std::io::Result<Vec<(String, PathBuf)>> {
    let mut v = Vec::new();
    for e in std::fs::read_dir(p)?.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Ok(t) = e.file_type() else { continue };
        if name.starts_with('.') || !(t.is_dir() || t.is_symlink() && e.path().is_dir()) {
            continue;
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            // 隱藏或系統資料夾（$Recycle.Bin 等）
            if e.metadata().is_ok_and(|m| m.file_attributes() & 0x6 != 0) {
                continue;
            }
        }
        v.push((name, e.path()));
    }
    v.sort_by_cached_key(|(n, _)| n.to_lowercase());
    Ok(v)
}

const PICK_JS: &str = r#"ObjC.import('AppKit');
function run() {
  var app = $.NSApplication.sharedApplication;
  app.setActivationPolicy($.NSApplicationActivationPolicyAccessory);
  var p = $.NSOpenPanel.openPanel;
  p.canChooseDirectories = true; p.canChooseFiles = false; p.canCreateDirectories = true;
  p.message = $('選擇要分享的資料夾');
  p.level = 8;
  app.activateIgnoringOtherApps(true);
  p.orderFrontRegardless;
  return p.runModal == 1 ? ObjC.unwrap(p.URL.path) : '';
}"#;

/// 跳出系統原生的「選擇資料夾」視窗。Ok(None) = 使用者按取消；Err = 視窗開不起來
pub fn pick_folder() -> Result<Option<PathBuf>, String> {
    let mut c = if cfg!(target_os = "macos") {
        let mut c = Command::new("osascript");
        // 直接開系統面板並浮在最上層（不會被 HomeDrop 視窗蓋住），也不需要「自動化」權限
        c.args(["-l", "JavaScript", "-e", PICK_JS]);
        c
    } else if cfg!(windows) {
        // 先放一個看不見的最上層視窗當父視窗，選擇視窗才不會被蓋在後面
        let ps = "$ErrorActionPreference='Stop'; [Console]::OutputEncoding=[Text.Encoding]::UTF8;\
                  Add-Type -AssemblyName System.Windows.Forms;\
                  $f = New-Object System.Windows.Forms.Form;\
                  $f.TopMost = $true; $f.ShowInTaskbar = $false; $f.Opacity = 0; $f.StartPosition = 'CenterScreen';\
                  $f.Show(); $f.Activate();\
                  $d = New-Object System.Windows.Forms.FolderBrowserDialog;\
                  $d.Description = '選擇要分享的資料夾';\
                  if ($d.ShowDialog($f) -eq 'OK') { $d.SelectedPath }; $f.Close()";
        let mut c = Command::new("powershell");
        c.args(["-NoProfile", "-STA", "-Command", ps]);
        c
    } else {
        let mut c = Command::new("zenity");
        c.args(["--file-selection", "--directory"]);
        c
    };
    no_window(&mut c);
    let out = c.output().map_err(|e| e.to_string())?;
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        // zenity 取消時沒有訊息
        return if out.status.success() || err.is_empty() { Ok(None) } else { Err(err) };
    }
    let t = s.trim_end_matches(['/', '\\']);
    Ok(Some(PathBuf::from(if t.is_empty() || t.ends_with(':') { s.as_str() } else { t })))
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
