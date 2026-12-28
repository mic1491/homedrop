//! 打開 ISO：用系統內建功能唯讀掛載，變成一個獨立的唯讀分享。
//!
//! 因為它就是一個分享，瀏覽、播放、下載、網路磁碟機（/dav）都直接能用。
//! - 不寫進設定檔；HomeDrop 結束就退出。
//! - 誰看得到，跟 ISO 所在的分享一樣（分享設定改了也跟著改）。
//! - 只退出 HomeDrop 自己掛載的，不動使用者自己掛載的。

use crate::api::{St, Who};
use crate::config::{Config, Share};
use crate::state::{ApiErr, AppState, resolve, valid_name};
use axum::Json;
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::Duration;

const MAX_OPEN: usize = 5;

#[derive(Clone, Debug)]
pub struct Iso {
    /// name = 顯示名稱、path = 掛載位置
    pub share: Share,
    src: PathBuf,
    from: String,
    from_path: PathBuf,
    /// HomeDrop 自己掛載的（才可以退出）
    owned: bool,
    /// 磁碟識別碼：掛載點換成別的磁碟時不可以繼續分享
    volume: u64,
}

impl Iso {
    pub fn alive(&self) -> bool {
        volume_id(&self.share.path) == Some(self.volume)
    }
}

/// 權限跟著原本的分享走；原本的分享不見了就只有管理員看得到
pub fn sync_access(c: &mut Config) {
    let Config { isos, shares, .. } = c;
    for i in isos {
        let src = shares.iter().find(|s| s.name == i.from && s.path == i.from_path).or_else(|| shares.iter().find(|s| s.path == i.from_path));
        match src {
            Some(s) => {
                i.from = s.name.clone();
                i.share.guest = s.guest;
                i.share.private = s.private;
                i.share.members = s.members.clone();
            }
            None => {
                i.share.guest = false;
                i.share.private = true;
                i.share.members.clear();
            }
        }
    }
}

#[cfg(unix)]
fn volume_id(p: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(p).ok().map(|m| m.dev())
}

#[cfg(windows)]
fn volume_id(p: &Path) -> Option<u64> {
    use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetVolumeInformationW};
    let w: Vec<u16> = p.to_string_lossy().encode_utf16().chain([0]).collect();
    use std::ptr::null_mut;
    let mut serial = 0u32;
    unsafe {
        // 5 = 光碟機。隨身碟之後用到同一個代號時不會被當成 ISO
        if GetDriveTypeW(w.as_ptr()) != 5 {
            return None;
        }
        (GetVolumeInformationW(w.as_ptr(), null_mut(), 0, &mut serial, null_mut(), null_mut(), null_mut(), 0) != 0).then_some(serial as u64)
    }
}

/// 真的是光碟映像檔嗎？（ISO 9660 或 UDF；順便擋掉改名的加密映像檔）
fn looks_like_iso(p: &Path) -> std::io::Result<bool> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(p)?;
    let mut b = [0u8; 6];
    for sector in 16..32u64 {
        f.seek(SeekFrom::Start(sector * 2048))?;
        if f.read_exact(&mut b).is_err() {
            return Ok(false);
        }
        if matches!(&b[1..6], b"CD001" | b"BEA01" | b"NSR02" | b"NSR03") {
            return Ok(true);
        }
    }
    Ok(false)
}

// ───────── 掛載紀錄（當掉後重開時清理用）─────────

#[derive(Serialize, Deserialize, Clone)]
struct Record {
    src: PathBuf,
    mount: PathBuf,
}

static RECORDS: Mutex<Vec<Record>> = Mutex::new(Vec::new());

fn record_file() -> PathBuf {
    crate::config::config_dir().join("iso-mounts.json")
}

fn save_records(r: &[Record]) {
    let f = record_file();
    let res = if r.is_empty() {
        if f.exists() { std::fs::remove_file(&f) } else { Ok(()) }
    } else {
        std::fs::write(&f, serde_json::to_vec(r).unwrap_or_default())
    };
    if let Err(e) = res {
        crate::diag::error(format!("無法更新 ISO 掛載紀錄：{e}"));
    }
}

/// 啟動時：退出上次沒有正常退出的 ISO
pub fn cleanup_stale() {
    let Ok(b) = std::fs::read(record_file()) else { return };
    let old: Vec<Record> = serde_json::from_slice(&b).unwrap_or_default();
    let left: Vec<Record> = old.into_iter().filter(|r| unmount(r).is_err()).collect();
    let mut cur = RECORDS.lock().unwrap();
    cur.extend(left);
    save_records(&cur);
}

/// HomeDrop 結束前：退出自己掛載的全部 ISO
pub fn eject_all() {
    let mut cur = RECORDS.lock().unwrap_or_else(|e| e.into_inner());
    if cur.is_empty() {
        return;
    }
    cur.retain(|r| unmount(r).is_err());
    save_records(&cur);
}

// ───────── 系統掛載 ─────────

fn run(mut c: Command) -> Result<std::process::Output, String> {
    crate::desktop::no_window(&mut c);
    c.stdin(Stdio::null()).output().map_err(|e| e.to_string())
}

#[cfg(target_os = "macos")]
fn mount_dir() -> PathBuf {
    crate::config::config_dir().join("iso")
}

/// plist → JSON（系統內建 plutil）
#[cfg(target_os = "macos")]
fn plist_json(plist: &[u8]) -> Result<Value, String> {
    use std::io::Write;
    let mut p = Command::new("plutil")
        .args(["-convert", "json", "-o", "-", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let r = p.stdin.take().unwrap().write_all(plist);
    let j = p.wait_with_output().map_err(|e| e.to_string())?;
    r.map_err(|e| e.to_string())?;
    serde_json::from_slice(&j.stdout).map_err(|e| e.to_string())
}

/// 使用者已經自己掛載這個檔案時，回傳那個位置
#[cfg(target_os = "macos")]
fn already_mounted(src: &Path) -> Option<PathBuf> {
    let mut c = Command::new("hdiutil");
    c.args(["info", "-plist"]);
    let v = plist_json(&run(c).ok()?.stdout).ok()?;
    let img = v["images"].as_array()?.iter().find(|i| i["image-path"].as_str().and_then(|p| Path::new(p).canonicalize().ok()).is_some_and(|p| p == src))?;
    img["system-entities"].as_array()?.iter().find_map(|e| e["mount-point"].as_str()).map(PathBuf::from)
}

/// 回傳（掛載位置, 是不是我們掛的）
#[cfg(target_os = "macos")]
fn mount(src: &Path) -> Result<(PathBuf, bool), String> {
    if let Some(m) = already_mounted(src) {
        return Ok((m, false));
    }
    let dir = mount_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let dir = dir.canonicalize().map_err(|e| e.to_string())?;
    let mut c = Command::new("hdiutil");
    c.args(["attach", "-plist", "-readonly", "-nobrowse", "-noautoopen", "-mountrandom"]).arg(&dir).arg(src);
    let out = run(c)?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    let v = plist_json(&out.stdout)?;
    let ents = v["system-entities"].as_array().cloned().unwrap_or_default();
    match ents.iter().find_map(|e| e["mount-point"].as_str()) {
        Some(m) => {
            let m = PathBuf::from(m);
            let m = m.canonicalize().unwrap_or(m);
            Ok((m, true))
        }
        None => {
            if let Some(d) = ents.iter().find_map(|e| e["dev-entry"].as_str()) {
                let mut c = Command::new("hdiutil");
                c.args(["detach", d]);
                let _ = run(c);
            }
            Err("沒有可以讀取的內容".into())
        }
    }
}

#[cfg(target_os = "macos")]
fn unmount(r: &Record) -> Result<(), String> {
    let dir = mount_dir().canonicalize().map_err(|e| e.to_string()).unwrap_or_default();
    // 只碰自己資料夾裡的掛載點；已經退出的（跟上層同一個磁碟）就當作完成
    if dir.as_os_str().is_empty() || !r.mount.starts_with(&dir) || volume_id(&r.mount).is_none_or(|v| Some(v) == volume_id(&dir)) {
        return Ok(());
    }
    let mut c = Command::new("hdiutil");
    c.args(["detach", "-force"]).arg(&r.mount);
    let out = run(c)?;
    if out.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_string()) }
}

#[cfg(windows)]
fn powershell(script: &str, src: &Path) -> Result<String, String> {
    let mut c = Command::new("powershell");
    // 路徑用環境變數傳，檔名有引號或特殊符號也不會變成指令
    c.env("HD_ISO", src).args(["-NoProfile", "-NonInteractive", "-Command"]);
    c.arg(format!("$ErrorActionPreference='Stop'; [Console]::OutputEncoding=[Text.Encoding]::UTF8; $p=$env:HD_ISO; {script}"));
    let out = run(c)?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// Mount-DiskImage 不接受 \\?\ 開頭的路徑
#[cfg(windows)]
fn plain(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(r) = s.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{r}"))
    } else {
        PathBuf::from(s.strip_prefix(r"\\?\").unwrap_or(&s))
    }
}

#[cfg(windows)]
fn mount(src: &Path) -> Result<(PathBuf, bool), String> {
    let src = plain(src);
    let out = powershell(
        "$had=(Get-DiskImage -ImagePath $p).Attached; \
         if(-not $had){ Mount-DiskImage -ImagePath $p -StorageType ISO -Access ReadOnly | Out-Null }; \
         $l=$null; for($i=0; $i -lt 40 -and -not $l; $i++){ $l=(Get-DiskImage -ImagePath $p | Get-Volume).DriveLetter; if(-not $l){ Start-Sleep -Milliseconds 250 } }; \
         if(-not $l){ if(-not $had){ Dismount-DiskImage -ImagePath $p | Out-Null }; throw 'no drive letter' }; \
         \"$l $had\"",
        &src,
    )?;
    let (l, had) = out.split_once(' ').ok_or("無法取得光碟機代號")?;
    let l = l.chars().next().filter(char::is_ascii_alphabetic).ok_or("無法取得光碟機代號")?;
    Ok((PathBuf::from(format!("{l}:\\")), had != "True"))
}

#[cfg(windows)]
fn unmount(r: &Record) -> Result<(), String> {
    powershell("if((Test-Path -LiteralPath $p) -and (Get-DiskImage -ImagePath $p).Attached){ Dismount-DiskImage -ImagePath $p | Out-Null }", &plain(&r.src)).map(|_| ())
}

#[cfg(not(any(target_os = "macos", windows)))]
fn mount(_: &Path) -> Result<(PathBuf, bool), String> {
    Err("這個系統還不支援".into())
}
#[cfg(not(any(target_os = "macos", windows)))]
fn unmount(_: &Record) -> Result<(), String> {
    Ok(())
}

// ───────── API（只有管理員）─────────

#[derive(Deserialize)]
pub struct OpenB {
    path: String,
}

/// 一次只處理一個，避免同一個 ISO 掛兩次
static BUSY: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub async fn open(axum::extract::State(st): St, Who(w): Who, Json(b): Json<OpenB>) -> Result<Json<Value>, ApiErr> {
    if !w.is_admin() {
        return Err(ApiErr::forbidden());
    }
    if !cfg!(any(target_os = "macos", windows)) {
        return Err(ApiErr::bad("放檔案的電腦要是 Mac 或 Windows 才能打開 ISO"));
    }
    let r = resolve(&st.cfg.read().unwrap(), &w, &b.path)?;
    let file = r.rel.last().cloned().unwrap_or_default();
    if !r.path.is_file() || !file.to_ascii_lowercase().ends_with(".iso") {
        return Err(ApiErr::bad("請選擇 ISO 檔"));
    }
    let src = r.path.canonicalize()?;
    let _g = BUSY.lock().await;
    prune(&st);
    {
        let c = st.cfg.read().unwrap();
        // 分享不同時權限可能不同，所以要同一個分享才沿用
        if let Some(i) = c.isos.iter().find(|i| i.src == src) {
            if i.from == r.share.name {
                return Ok(Json(json!({ "ok": true, "name": i.share.name })));
            }
            return Err(ApiErr(StatusCode::CONFLICT, "這個 ISO 已經從另一個分享打開，請先退出".into()));
        }
        if c.isos.len() >= MAX_OPEN {
            return Err(ApiErr::bad(format!("最多同時打開 {MAX_OPEN} 個 ISO，請先退出其他的")));
        }
    }
    let s2 = src.clone();
    let (mnt, owned, volume) = tokio::task::spawn_blocking(move || -> Result<_, ApiErr> {
        if !looks_like_iso(&s2)? {
            return Err(ApiErr::bad("這個檔案壞掉了，或不是光碟映像檔"));
        }
        let (mnt, owned) = mount(&s2).map_err(|e| {
            crate::diag::error(format!("打開 ISO 失敗：{e}"));
            ApiErr::bad("電腦無法讀取這個 ISO（格式不支援，或檔案已經損壞）")
        })?;
        let rec = Record { src: s2, mount: mnt.clone() };
        let Some(v) = volume_id(&mnt) else {
            if owned {
                let _ = unmount(&rec);
            }
            return Err(ApiErr::bad("電腦無法讀取這個 ISO"));
        };
        if owned {
            let mut cur = RECORDS.lock().unwrap();
            cur.push(rec);
            save_records(&cur);
        }
        Ok((mnt, owned, v))
    })
    .await
    .map_err(|e| ApiErr::internal(e.to_string()))??;

    let stem = file[..file.len() - 4].trim().trim_end_matches('.');
    let name = {
        let mut c = st.cfg.write().unwrap();
        let mut name = format!("{stem}（ISO）");
        if !valid_name(&name) {
            name = "光碟（ISO）".into();
        }
        let base = name.clone();
        let mut n = 2;
        while c.share(&name).is_some() || c.isos.iter().any(|i| i.share.name == name) {
            name = format!("{base} {n}");
            n += 1;
        }
        c.isos.push(Iso {
            share: Share { name: name.clone(), path: mnt, guest: false, private: true, members: vec![] },
            src,
            from: r.share.name.clone(),
            from_path: r.share.path.clone(),
            owned,
            volume,
        });
        sync_access(&mut c);
        name
    };
    st.dav.lock().unwrap().clear();
    st.monitor.log(&w, "打開 ISO", format!("/{}/{}", r.share.name, r.rel.join("/")));
    Ok(Json(json!({ "ok": true, "name": name })))
}

/// 被使用者從 Finder／檔案總管退出的，從清單拿掉
fn prune(st: &AppState) {
    let mut c = st.cfg.write().unwrap();
    let before = c.isos.len();
    c.isos.retain(Iso::alive);
    if c.isos.len() != before {
        drop(c);
        st.dav.lock().unwrap().clear();
    }
}

#[derive(Deserialize)]
pub struct EjectB {
    name: String,
}

pub async fn eject(axum::extract::State(st): St, Who(w): Who, Json(b): Json<EjectB>) -> Result<Json<Value>, ApiErr> {
    if !w.is_admin() {
        return Err(ApiErr::forbidden());
    }
    let _g = BUSY.lock().await;
    let i = {
        let mut c = st.cfg.write().unwrap();
        let n = c.isos.iter().position(|i| i.share.name == b.name).ok_or_else(ApiErr::not_found)?;
        c.isos.remove(n)
    };
    st.dav.lock().unwrap().clear();
    st.zip_jobs.lock().unwrap().clear();
    if i.owned {
        let mnt = i.share.path.clone();
        tokio::task::spawn_blocking(move || {
            let mut cur = RECORDS.lock().unwrap();
            let mut err = None;
            cur.retain(|r| {
                if r.mount != mnt {
                    return true;
                }
                for _ in 0..3 {
                    match unmount(r) {
                        Ok(()) => return false,
                        Err(e) => err = Some(e),
                    }
                    std::thread::sleep(Duration::from_millis(500));
                }
                true
            });
            save_records(&cur);
            // 退不掉也已經不再分享；結束或下次啟動時會再試
            if let Some(e) = err {
                crate::diag::error(format!("退出 ISO：{e}"));
            }
        })
        .await
        .map_err(|e| ApiErr::internal(e.to_string()))?;
    }
    st.monitor.log(&w, "退出 ISO", b.name);
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn access_follows_source_share() {
        let sh = |name: &str, private: bool| Share { name: name.into(), path: "/x/a".into(), guest: !private, private, members: if private { vec!["amy".into()] } else { vec![] } };
        let mut c = Config { shares: vec![sh("A", false)], ..Default::default() };
        c.isos.push(Iso { share: Share { name: "i".into(), path: "/".into(), guest: false, private: true, members: vec![] }, src: "/x/a/i.iso".into(), from: "A".into(), from_path: "/x/a".into(), owned: false, volume: 0 });
        sync_access(&mut c);
        assert!(c.isos[0].share.guest && !c.isos[0].share.private);
        c.shares = vec![sh("改名", true)];
        sync_access(&mut c);
        assert!(!c.isos[0].share.guest && c.isos[0].share.private && c.isos[0].share.members == ["amy"]);
        c.shares.clear();
        sync_access(&mut c);
        assert!(!c.isos[0].share.guest && c.isos[0].share.private && c.isos[0].share.members.is_empty());
    }
}
