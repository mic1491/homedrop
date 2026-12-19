//! HomeDrop Pro 授權碼。
//!
//! 格式：HDPRO-<資料>.<簽章>（base64url）。資料是 JSON：{"e": 信箱, "i": 發行時間, "x": 到期時間(可省略), "id": 編號}
//! 用 Ed25519 簽章：App 內只放「公鑰」，只能驗證、不能產生；產生授權碼要用開發者另外保管的「私鑰」。
//! 驗證完全離線，不需要連網。

use base64::Engine;
use ring::signature::{self, Ed25519KeyPair, KeyPair};
use serde::{Deserialize, Serialize};

/// 驗證用公鑰（對應的私鑰由開發者離線保管，不在程式碼裡）
const PUBLIC_KEY: &str = "k8YU3vvfHo2GNpKl_ksIee4dFtV0xLIJ2yuKllRGGAI";

const PREFIX: &str = "HDPRO-";

/// 已作廢的授權編號（外流時加進來，下一版起就不能用）
const REVOKED: &[&str] = &[];

/// 放在 App 旁邊、會被自動啟用的授權檔名稱
pub const AUTO_FILE: &str = "homedrop-license.txt";

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Claims {
    /// 購買者信箱
    pub e: String,
    /// 發行時間（Unix 秒）
    pub i: u64,
    /// 到期時間（訂閱用）；沒有 = 永久
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<u64>,
    /// 授權編號
    pub id: String,
}

fn b64() -> base64::engine::GeneralPurpose {
    base64::engine::general_purpose::URL_SAFE_NO_PAD
}

/// 驗證授權碼；回傳授權內容或錯誤原因
pub fn verify(key: &str) -> Result<Claims, String> {
    let key: String = key.chars().filter(|c| !c.is_whitespace()).collect();
    let body = key.strip_prefix(PREFIX).ok_or("這不是 HomeDrop Pro 授權碼")?;
    let (data, sig) = body.split_once('.').ok_or("授權碼格式不正確")?;
    let data_bytes = b64().decode(data).map_err(|_| "授權碼格式不正確")?;
    let sig_bytes = b64().decode(sig).map_err(|_| "授權碼格式不正確")?;
    let pk = b64().decode(PUBLIC_KEY).map_err(|_| "程式內的公鑰損壞")?;
    signature::UnparsedPublicKey::new(&signature::ED25519, pk)
        .verify(&data_bytes, &sig_bytes)
        .map_err(|_| "授權碼無效（可能打錯或被竄改）")?;
    let c: Claims = serde_json::from_slice(&data_bytes).map_err(|_| "授權碼內容損壞")?;
    if REVOKED.contains(&c.id.as_str()) {
        return Err("這組授權碼已經被停用".into());
    }
    if c.x.is_some_and(|x| x < crate::monitor::now_secs()) {
        return Err("這組授權碼已經到期".into());
    }
    Ok(c)
}

/// 目前有沒有有效的 Pro 授權
pub fn active(cfg: &crate::config::Config) -> Option<Claims> {
    cfg.license.as_deref().and_then(|k| verify(k).ok())
}

/// 還沒啟用 Pro 時，找 App 旁邊的授權檔自動啟用：
/// Windows／Linux：執行檔同一個資料夾；Mac：HomeDrop.app 裡的 Resources，或 .app 旁邊。
pub fn auto_activate(st: &crate::state::AppState) {
    if active(&st.cfg.read().unwrap()).is_some() {
        return;
    }
    let Ok(exe) = std::env::current_exe() else { return };
    let Some(dir) = exe.parent() else { return };
    let mut places = vec![dir.join(AUTO_FILE), dir.join("../Resources").join(AUTO_FILE)];
    if let Some(app_parent) = dir.parent().and_then(|c| c.parent()).and_then(|a| a.parent()) {
        places.push(app_parent.join(AUTO_FILE)); // HomeDrop.app 旁邊
    }
    for p in places {
        let Ok(text) = std::fs::read_to_string(&p) else { continue };
        let Some(code) = text.split_whitespace().find(|w| w.starts_with(PREFIX)) else { continue };
        match verify(code) {
            Ok(c) => {
                let code = code.to_string();
                if st.update(|cfg| { cfg.license = Some(code.clone()); Ok(()) }).is_ok() {
                    crate::diag::info(format!("已從授權檔自動啟用 HomeDrop Pro（授權 {}）", c.id));
                }
                return;
            }
            Err(e) => crate::diag::warn(format!("授權檔 {} 無效：{e}", p.display())),
        }
    }
}

// ───────── 開發者工具（產生金鑰、發授權碼）：需要私鑰，一般使用者用不到 ─────────

/// homedrop license-keygen <資料夾>：產生一組新的簽章金鑰
pub fn cli_keygen(dir: &str) -> Result<(), String> {
    let rng = ring::rand::SystemRandom::new();
    let pk8 = Ed25519KeyPair::generate_pkcs8(&rng).map_err(|_| "產生金鑰失敗")?;
    let kp = Ed25519KeyPair::from_pkcs8(pk8.as_ref()).map_err(|_| "金鑰格式錯誤")?;
    let dir = std::path::Path::new(dir);
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let priv_path = dir.join("homedrop-license-private.pk8");
    if priv_path.exists() {
        return Err(format!("{} 已存在，不會覆蓋（覆蓋會讓已賣出的授權碼全部失效）", priv_path.display()));
    }
    std::fs::write(&priv_path, pk8.as_ref()).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&priv_path, std::fs::Permissions::from_mode(0o600));
    }
    let public = b64().encode(kp.public_key().as_ref());
    std::fs::write(dir.join("homedrop-license-public.txt"), &public).map_err(|e| e.to_string())?;
    println!("私鑰：{}（請備份，絕對不要放進 git）", priv_path.display());
    println!("公鑰：{public}");
    Ok(())
}

/// homedrop license-issue --key 私鑰檔 --email 信箱 [--days 天數]
pub fn cli_issue(key_path: &str, email: &str, days: Option<u64>) -> Result<String, String> {
    let pk8 = std::fs::read(key_path).map_err(|e| format!("讀不到私鑰：{e}"))?;
    let kp = Ed25519KeyPair::from_pkcs8(&pk8).map_err(|_| "私鑰格式錯誤")?;
    let now = crate::monitor::now_secs();
    let c = Claims {
        e: email.trim().to_string(),
        i: now,
        x: days.map(|d| now + d * 86400),
        id: crate::config::random_hex(6),
    };
    let data = serde_json::to_vec(&c).map_err(|e| e.to_string())?;
    let sig = kp.sign(&data);
    Ok(format!("{PREFIX}{}.{}", b64().encode(&data), b64().encode(sig.as_ref())))
}
