//! 設定檔：JSON，存在使用者設定資料夾，原子寫入（先寫暫存檔再改名）避免當機時壞檔。

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// 可管理帳號與設定
    Admin,
    /// 可上傳、改名、刪除
    Editor,
    /// 只能瀏覽與下載
    Viewer,
}

impl Role {
    pub fn can_write(self) -> bool {
        matches!(self, Role::Admin | Role::Editor)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct User {
    pub name: String,
    /// hex(pbkdf2-sha256)
    pub hash: String,
    /// hex
    pub salt: String,
    pub role: Role,
    /// 改密碼時 +1，讓舊的登入失效
    #[serde(default)]
    pub ver: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Share {
    pub name: String,
    pub path: PathBuf,
    /// 訪客（Guest）是否看得到這個分享
    #[serde(default = "yes")]
    pub guest: bool,
    #[serde(default)]
    pub private: bool,
    #[serde(default)]
    pub members: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Guest {
    pub enabled: bool,
    /// 訪客可上傳新檔案（不能刪除、改名）
    #[serde(default)]
    pub upload: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Config {
    #[serde(default = "default_port")]
    pub port: u16,
    /// 在區網廣播的名稱，例如 homedrop → http://homedrop.local:8090
    #[serde(default = "default_name")]
    pub name: String,
    #[serde(default)]
    pub shares: Vec<Share>,
    #[serde(default)]
    pub users: Vec<User>,
    #[serde(default = "default_guest")]
    pub guest: Guest,
    /// 從本機（127.0.0.1）開啟時自動擁有管理員權限
    #[serde(default = "yes")]
    pub local_admin: bool,
    /// 隱藏 .DS_Store、._xxx、Thumbs.db 這類系統檔
    #[serde(default = "yes")]
    pub hide_system_files: bool,
    /// QR Code 與分享網址改用 名稱.local（IP 變了也能連）
    #[serde(default)]
    pub prefer_mdns: bool,
    /// 每天檢查一次 GitHub 上有沒有新版本
    #[serde(default = "yes")]
    pub check_updates: bool,
    /// 有新版時："notify" 只通知、"click" 按一下就更新、"auto" 自動更新
    #[serde(default = "notify_mode")]
    pub update_mode: String,
    /// HTTPS（安全連線）
    #[serde(default)]
    pub https: bool,
    /// HTTPS 連接埠（0 = 一般連接埠 + 1）
    #[serde(default)]
    pub https_port: u16,
    /// HomeDrop Pro 授權碼
    #[serde(default)]
    pub license: Option<String>,
    #[serde(default)]
    pub remember_google: bool,
    /// 相簿分享連結
    #[serde(default)]
    pub links: Vec<crate::photos::Link>,
    /// 手機自動備份
    #[serde(default)]
    pub backup: crate::photos::BackupCfg,
    #[serde(default)]
    pub backup_devices: Vec<crate::photos::BackupDevice>,
    /// 資料夾同步：發給別台的配對（被同步端）
    #[serde(default)]
    pub sync_keys: Vec<crate::sync::SyncKey>,
    /// 資料夾同步：這台主動同步的工作
    #[serde(default)]
    pub sync_jobs: Vec<crate::sync::SyncJob>,
    #[serde(default)]
    pub drive_jobs: Vec<crate::drivebackup::DriveJob>,
    /// 封鎖的裝置
    #[serde(default)]
    pub blocked: Vec<Blocked>,
    /// 訪客最多同時幾台裝置（0 = 不限）
    #[serde(default)]
    pub guest_max_devices: u32,
    /// 訪客每台裝置速度上限 MB/s（0 = 不限）
    #[serde(default)]
    pub guest_speed_mbps: f64,
    /// 垃圾桶保留天數（0 = 不自動清）
    #[serde(default = "default_trash_days")]
    pub trash_days: u32,
    /// 傳輸中防止電腦睡眠
    #[serde(default = "yes")]
    pub prevent_sleep: bool,
    /// 桌面小雲朵
    #[serde(default)]
    pub puff: crate::puff::Cfg,
    /// 一直保持喚醒（當家用 NAS 用）：不管有沒有在傳檔，電腦都不睡眠
    #[serde(default)]
    pub always_awake: bool,
    /// 目前打開的 ISO（不存檔，HomeDrop 結束就退出）
    #[serde(skip)]
    pub isos: Vec<crate::iso::Iso>,
    /// 登入 cookie 的簽章金鑰（hex），首次啟動自動產生
    #[serde(default)]
    pub secret: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Blocked {
    pub ip: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub since: u64,
}

fn default_trash_days() -> u32 {
    30
}

fn yes() -> bool {
    true
}
fn default_port() -> u16 {
    8090
}
fn default_name() -> String {
    "homedrop".into()
}
fn default_guest() -> Guest {
    Guest { enabled: false, upload: false }
}

impl Default for Config {
    fn default() -> Self {
        serde_json::from_str("{}").unwrap()
    }
}

pub fn config_dir() -> PathBuf {
    if let Ok(p) = std::env::var("HOMEDROP_HOME") {
        return PathBuf::from(p);
    }
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("HomeDrop")
}

pub fn config_path() -> PathBuf {
    config_dir().join("config.json")
}

pub fn random_hex(n: usize) -> String {
    let mut b = vec![0u8; n];
    getrandom::fill(&mut b).expect("系統亂數不可用");
    hex::encode(b)
}

impl Config {
    pub fn https_port(&self) -> u16 {
        if self.https_port != 0 { self.https_port } else { self.port.saturating_add(1) }
    }

    pub fn load_or_create() -> std::io::Result<Config> {
        let path = config_path();
        let mut cfg: Config = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("設定檔格式錯誤 {}: {e}", path.display()),
                )
            })?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Config::default(),
            Err(e) => return Err(e),
        };
        let mut dirty = !path.exists();
        if cfg.secret.len() < 32 {
            cfg.secret = random_hex(32);
            dirty = true;
        }
        if cfg.shares.is_empty() {
            // 第一次啟動：預設分享「公用」資料夾
            let base = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
            let dir = base.join("HomeDrop");
            let _ = std::fs::create_dir_all(&dir);
            cfg.shares.push(Share { name: "HomeDrop".into(), path: dir, guest: true, private: false, members: vec![] });
            dirty = true;
        }
        if dirty {
            cfg.save()?;
        }
        Ok(cfg)
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path = config_path();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        restrict_perms(&tmp);
        std::fs::rename(&tmp, &path)
    }

    pub fn share(&self, name: &str) -> Option<&Share> {
        self.shares.iter().find(|s| s.name == name).or_else(|| self.isos.iter().find(|i| i.share.name == name && i.alive()).map(|i| &i.share))
    }

    /// 是不是打開中的 ISO（唯讀）
    pub fn is_iso(&self, name: &str) -> bool {
        !self.shares.iter().any(|s| s.name == name) && self.isos.iter().any(|i| i.share.name == name)
    }

    pub fn user(&self, name: &str) -> Option<&User> {
        self.users.iter().find(|u| u.name == name)
    }
}

#[cfg(unix)]
fn restrict_perms(p: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o600));
}
#[cfg(not(unix))]
fn restrict_perms(_p: &Path) {}

fn notify_mode() -> String {
    "notify".into()
}
