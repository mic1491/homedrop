//! 找使用者自己裝的 FFmpeg。HomeDrop 不內附、也不會自己下載。
//!
//! Mac 從 Finder 打開的 App 拿不到終端機的 PATH，Windows 剛裝好時 PATH 也還沒更新，
//! 所以除了 PATH，也找常見的安裝位置。

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const EXE: &str = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
/// 沒找到時，隔多久再找一次（裝好後不用重開 HomeDrop）
const RETRY: Duration = Duration::from_secs(30);

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Found {
    pub path: PathBuf,
    pub version: String,
    /// 能不能解 HEVC（iPhone 的照片和影片）
    pub hevc: bool,
}

static STATE: Mutex<Option<(Instant, Option<Found>)>> = Mutex::new(None);

/// 會執行外部程式，不要在非同步的執行緒直接呼叫
pub fn get(recheck: bool) -> Option<Found> {
    let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let known = s.as_ref().is_some_and(|(t, f)| match f {
        Some(f) => f.path.is_file(),
        None => t.elapsed() < RETRY,
    });
    if !known || recheck {
        let old = s.take();
        let new = find(&dirs());
        let had = old.as_ref().and_then(|o| o.1.as_ref());
        match &new {
            Some(f) if had != Some(f) => crate::diag::info(format!("找到 FFmpeg {}：{}", f.version, f.path.display())),
            None if had.is_some() => crate::diag::warn("FFmpeg 不見了，影片縮圖等功能會受影響"),
            _ => {}
        }
        // 之前因為沒有 FFmpeg 而做不出來的縮圖，馬上可以再試
        if new.is_some() && (recheck || old.is_some_and(|o| o.1.is_none())) {
            crate::media::forget_failures();
        }
        *s = Some((Instant::now(), new));
    }
    s.as_ref().and_then(|x| x.1.clone())
}

pub fn path() -> Option<PathBuf> {
    get(false).map(|f| f.path)
}

fn dirs() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    if cfg!(windows) {
        // 只找一般使用者不能替別人放檔案的地方。C:\ffmpeg、ProgramData 這類誰都能建立，
        // 所以不直接找；使用者或安裝程式把它加進 PATH 才算
        v.extend(registry_path());
        let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
        for base in [env("LOCALAPPDATA").map(|p| p.join("Microsoft")), env("ProgramFiles")].into_iter().flatten() {
            let w = base.join("WinGet");
            v.push(w.join("Links"));
            v.extend(winget(&w.join("Packages")));
        }
        v.extend(env("USERPROFILE").map(|p| p.join("scoop").join("shims")));
        v.extend(env("ProgramFiles").map(|p| p.join("ffmpeg").join("bin")));
    } else {
        v.extend(["/opt/homebrew/bin", "/usr/local/bin", "/opt/local/bin", "/usr/bin"].map(PathBuf::from));
    }
    // 相對路徑會跟著目前資料夾變，可能執行到別人放的檔案
    v.retain(|d| d.is_absolute());
    let mut seen = std::collections::HashSet::new();
    v.retain(|d| seen.insert(d.clone()));
    v
}

/// 剛裝好的程式只更新登錄裡的 PATH，已經開著的 HomeDrop 拿不到，所以直接讀
fn registry_path() -> Vec<PathBuf> {
    let reg = std::env::var_os("SystemRoot").map(|r| PathBuf::from(r).join("System32").join("reg.exe"));
    let Some(reg) = reg else { return Vec::new() };
    [r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Environment", r"HKCU\Environment"]
        .iter()
        .filter_map(|k| output(&reg, &["query", k, "/v", "Path"]))
        .flat_map(|s| parse_reg(&s, |n| std::env::var(n).ok()))
        .collect()
}

/// reg query 的一行：「    Path    REG_EXPAND_SZ    %SystemRoot%;C:\...」
fn parse_reg(text: &str, var: impl Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    let line = text.lines().find_map(|l| l.split_once("REG_EXPAND_SZ").or_else(|| l.split_once("REG_SZ")));
    let Some((_, v)) = line else { return Vec::new() };
    v.trim()
        .split(';')
        .map(|d| d.trim().trim_matches('"'))
        .filter(|d| !d.is_empty())
        .map(|d| {
            // 展開 %名稱%，不認得的照原樣留著
            let mut out = String::new();
            let mut rest = d;
            while let Some((a, b)) = rest.split_once('%') {
                out.push_str(a);
                match b.split_once('%').and_then(|(n, r)| Some((var(n)?, r))) {
                    Some((val, r)) => {
                        out.push_str(&val);
                        rest = r;
                    }
                    None => {
                        out.push('%');
                        rest = b;
                    }
                }
            }
            PathBuf::from(out + rest)
        })
        .collect()
}

/// winget 的可攜版：Packages\Gyan.FFmpeg_…\ffmpeg-8.0-full_build\bin
fn winget(packages: &Path) -> Vec<PathBuf> {
    let list = |d: &Path| std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).collect::<Vec<_>>();
    list(packages)
        .into_iter()
        .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase().contains("ffmpeg")))
        .flat_map(|p| list(&p))
        .map(|p| p.join("bin"))
        .collect()
}

/// 第一個真的能執行的；有能解 HEVC 的就優先
fn find(dirs: &[PathBuf]) -> Option<Found> {
    let mut plain = None;
    for p in dirs.iter().map(|d| d.join(EXE)).filter(|p| p.is_file()) {
        let Some(f) = probe(&p) else { continue };
        if f.hevc {
            return Some(f);
        }
        plain = plain.or(Some(f));
    }
    plain
}

fn probe(p: &Path) -> Option<Found> {
    let v = output(p, &["-version"])?;
    let version = v.strip_prefix("ffmpeg version ")?.split_whitespace().next()?.chars().take(40).collect();
    let hevc = output(p, &["-v", "quiet", "-h", "decoder=hevc"]).is_some_and(|s| s.contains("Decoder hevc"));
    Some(Found { path: p.to_path_buf(), version, hevc })
}

/// 執行並讀出文字，最多等 8 秒（第一次執行時防毒軟體可能要掃描）
fn output(p: &Path, args: &[&str]) -> Option<String> {
    let mut c = Command::new(p);
    crate::desktop::no_window(&mut c);
    let mut child = c.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    // 另一個執行緒一直讀，不會因為輸出太多而互等
    let out = child.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = out.take(256 * 1024).read_to_end(&mut b);
        let _ = tx.send(b);
    });
    let got = rx.recv_timeout(Duration::from_secs(8));
    // 輸出完就該結束了；沒結束的不等，直接中止
    let end = Instant::now() + Duration::from_secs(if got.is_ok() { 2 } else { 0 });
    let ok = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s.success(),
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };
    got.ok().filter(|_| ok).map(|b| String::from_utf8_lossy(&b).into_owned())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn fake(root: &Path, name: &str, script: &str) -> PathBuf {
        let d = root.join(name);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("ffmpeg"), format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(d.join("ffmpeg"), std::fs::Permissions::from_mode(0o755)).unwrap();
        d
    }

    #[test]
    fn picks_a_working_one() {
        let r = std::env::temp_dir().join(format!("hd-ff-{}", crate::config::random_hex(6)));
        let broken = fake(&r, "broken", "exit 1");
        let other = fake(&r, "other", "echo hello");
        let plain = fake(&r, "plain", "[ \"$1\" = -version ] && echo 'ffmpeg version 5.1 Copyright'; exit 0");
        let full = fake(&r, "full", "[ \"$1\" = -version ] && echo 'ffmpeg version 8.0-full Copyright' || echo 'Decoder hevc [HEVC]:'");
        let none = r.join("none");
        assert_eq!(find(&[none.clone(), broken.clone(), other]), None);
        assert_eq!(find(&[broken.clone(), plain.clone()]).map(|f| (f.version, f.hevc)), Some(("5.1".into(), false)));
        assert_eq!(find(&[none, broken, plain, full.clone()]), Some(Found { path: full.join("ffmpeg"), version: "8.0-full".into(), hevc: true }));
        // 輸出完、關掉輸出後賴著不走：要放棄，不能一直等
        let stuck = fake(&r, "stuck", "echo 'ffmpeg version 9'; exec sleep 60 >&- 2>&-");
        let t = Instant::now();
        assert_eq!(find(&[stuck]), None);
        assert!(t.elapsed() < Duration::from_secs(6));
        std::fs::remove_dir_all(&r).unwrap();
    }

    #[test]
    fn reads_registry_path() {
        let var = |n: &str| (n == "SystemRoot").then(|| r"C:\Windows".to_string());
        let t = "\r\nHKEY_LOCAL_MACHINE\\SYSTEM\r\n    Path    REG_EXPAND_SZ    %SystemRoot%\\system32;;\"C:\\Program Files\\ffmpeg\\bin\";%Nope%\\x;D:\\100%\r\n\r\n";
        let want = [r"C:\Windows\system32", r"C:\Program Files\ffmpeg\bin", r"%Nope%\x", r"D:\100%"];
        assert_eq!(parse_reg(t, var), want.map(PathBuf::from));
        assert!(parse_reg("ERROR: not found", var).is_empty());
    }

    #[test]
    fn only_absolute_dirs_and_winget() {
        assert!(dirs().iter().all(|d| d.is_absolute()));
        let r = std::env::temp_dir().join(format!("hd-wg-{}", crate::config::random_hex(6)));
        let b = r.join("Gyan.FFmpeg_x").join("ffmpeg-8.0-full_build").join("bin");
        std::fs::create_dir_all(&b).unwrap();
        std::fs::create_dir_all(r.join("Other.App_x").join("y")).unwrap();
        assert_eq!(winget(&r), vec![b]);
        std::fs::remove_dir_all(&r).unwrap();
    }
}
