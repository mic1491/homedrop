//! 有檔案在傳輸時，防止伺服器電腦進入睡眠；傳完 1 分鐘後恢復。
//! 螢幕照樣會關，只是系統不會睡著。
//! macOS：caffeinate -i；Windows：SetThreadExecutionState；Linux：systemd-inhibit。

use crate::state::AppState;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const GRACE: Duration = Duration::from_secs(60);

pub fn spawn(st: Arc<AppState>) {
    tokio::spawn(async move {
        let mut hold = Holder::new();
        let mut last_active = Instant::now() - GRACE;
        let mut tick = tokio::time::interval(Duration::from_secs(5));
        loop {
            tick.tick().await;
            let (enabled, always) = { let c = st.cfg.read().unwrap(); (c.prevent_sleep, c.always_awake) };
            if st.active.load(Ordering::Relaxed) > 0 {
                last_active = Instant::now();
            }
            let want = always || (enabled && last_active.elapsed() < GRACE);
            if want != hold.on {
                hold.set(want);
            }
        }
    });
}

pub fn is_holding(st: &AppState) -> bool {
    st.active.load(Ordering::Relaxed) > 0
}

#[cfg(not(windows))]
struct Holder {
    on: bool,
    child: Option<std::process::Child>,
}

#[cfg(not(windows))]
impl Holder {
    fn new() -> Self {
        Holder { on: false, child: None }
    }
    fn set(&mut self, on: bool) {
        self.on = on;
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        if !on {
            return;
        }
        let pid = std::process::id().to_string();
        let mut cmd = if cfg!(target_os = "macos") {
            // -w：HomeDrop 結束時 caffeinate 也跟著結束
            let mut c = std::process::Command::new("/usr/bin/caffeinate");
            c.args(["-i", "-w", &pid]);
            c
        } else {
            let mut c = std::process::Command::new("systemd-inhibit");
            c.args(["--what=sleep", "--who=HomeDrop", "--why=檔案傳輸中", "sleep", "infinity"]);
            c
        };
        cmd.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        match cmd.spawn() {
            Ok(c) => self.child = Some(c),
            Err(e) => crate::diag::error(format!("無法防止睡眠：{e}")),
        }
    }
}

#[cfg(not(windows))]
impl Drop for Holder {
    fn drop(&mut self) {
        self.set(false);
    }
}

/// Windows 的設定是「每個執行緒」各自的，所以用一條專屬執行緒持有它
#[cfg(windows)]
struct Holder {
    on: bool,
    tx: std::sync::mpsc::Sender<bool>,
}

#[cfg(windows)]
impl Holder {
    fn new() -> Self {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn SetThreadExecutionState(flags: u32) -> u32;
        }
        const ES_CONTINUOUS: u32 = 0x8000_0000;
        const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;
        let (tx, rx) = std::sync::mpsc::channel::<bool>();
        std::thread::spawn(move || {
            for on in rx {
                let flags = if on { ES_CONTINUOUS | ES_SYSTEM_REQUIRED } else { ES_CONTINUOUS };
                unsafe { SetThreadExecutionState(flags) };
            }
        });
        Holder { on: false, tx }
    }
    fn set(&mut self, on: bool) {
        self.on = on;
        let _ = self.tx.send(on);
    }
}
