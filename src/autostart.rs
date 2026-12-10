//! 開機（登入）自動啟動。
//! macOS：LaunchAgent，當機會自動重啟（KeepAlive）。
//! Windows：HKCU\…\Run 登錄值。Linux：~/.config/autostart。

use std::path::PathBuf;

fn exe() -> std::io::Result<PathBuf> {
    std::env::current_exe()
}

#[cfg(target_os = "macos")]
mod imp {
    use super::*;
    const LABEL: &str = "com.homedrop.server";

    fn plist() -> PathBuf {
        dirs::home_dir().unwrap_or_default().join("Library/LaunchAgents").join(format!("{LABEL}.plist"))
    }

    fn xml(s: &str) -> String {
        s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
    }

    pub fn is_enabled() -> bool {
        plist().exists()
    }

    pub fn set(on: bool) -> std::io::Result<()> {
        let p = plist();
        if !on {
            if p.exists() {
                std::fs::remove_file(&p)?;
            }
            return Ok(());
        }
        let log = crate::config::config_dir().join("homedrop-stderr.log");
        let body = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>{LABEL}</string>
  <key>ProgramArguments</key>
  <array><string>{}</string><string>--background</string></array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
  <key>ThrottleInterval</key><integer>10</integer>
  <key>ProcessType</key><string>Standard</string>
  <key>StandardOutPath</key><string>{}</string>
  <key>StandardErrorPath</key><string>{}</string>
</dict>
</plist>
"#,
            xml(&exe()?.to_string_lossy()),
            xml(&log.to_string_lossy()),
            xml(&log.to_string_lossy()),
        );
        std::fs::create_dir_all(p.parent().unwrap())?;
        std::fs::write(&p, body)
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::process::Command;
    const KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

    fn reg(args: &[&str]) -> std::io::Result<bool> {
        let mut c = Command::new("reg");
        c.args(args);
        crate::desktop::no_window(&mut c);
        Ok(c.output()?.status.success())
    }

    pub fn is_enabled() -> bool {
        reg(&["query", KEY, "/v", "HomeDrop"]).unwrap_or(false)
    }

    pub fn set(on: bool) -> std::io::Result<()> {
        if on {
            let v = format!("\"{}\" --background", exe()?.display());
            reg(&["add", KEY, "/v", "HomeDrop", "/t", "REG_SZ", "/d", &v, "/f"])?;
        } else if is_enabled() {
            reg(&["delete", KEY, "/v", "HomeDrop", "/f"])?;
        }
        Ok(())
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod imp {
    use super::*;
    fn file() -> PathBuf {
        dirs::config_dir().unwrap_or_default().join("autostart/homedrop.desktop")
    }
    pub fn is_enabled() -> bool {
        file().exists()
    }
    pub fn set(on: bool) -> std::io::Result<()> {
        let f = file();
        if !on {
            let _ = std::fs::remove_file(&f);
            return Ok(());
        }
        std::fs::create_dir_all(f.parent().unwrap())?;
        std::fs::write(
            &f,
            format!("[Desktop Entry]\nType=Application\nName=HomeDrop\nExec=\"{}\" --background\n", exe()?.display()),
        )
    }
}

pub use imp::{is_enabled, set};
