//! HomeDrop Pro 授權碼。
//!
//! 格式：HDPRO-<資料>.<簽章>（base64url）。資料是 JSON：{"e": 信箱, "i": 發行時間, "x": 到期時間(可省略), "id": 編號}
//! 用 Ed25519 簽章：App 內只放「公鑰」，只能驗證、不能產生；產生授權碼要用開發者另外保管的「私鑰」。
//! HDPRO 簽章驗證完全離線；Gumroad 購買碼使用官方 HTTPS API 驗證。

use base64::Engine;
use ring::signature::{self, Ed25519KeyPair, KeyPair};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, sync::{Mutex, OnceLock}, time::{Duration, Instant}};

const GUMROAD_PRODUCT: &str = "f0MQuaWb0pkjZvZI8ZDixg==";
const GUMROAD_VERIFY: &str = "https://api.gumroad.com/v2/licenses/verify";
const ONLINE_GRACE: Duration = Duration::from_secs(24 * 3600);
const REFRESH_INTERVAL: Duration = Duration::from_secs(300);

#[derive(Clone)]
struct OnlineGrant { claims: Claims, verified: Instant }
type OnlineCache = HashMap<[u8; 32], OnlineGrant>;
static ONLINE: OnceLock<Mutex<OnlineCache>> = OnceLock::new();
fn online_cache() -> &'static Mutex<OnlineCache> {
    ONLINE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn key_hash(key: &str) -> [u8; 32] {
    ring::digest::digest(&ring::digest::SHA256, key.as_bytes()).as_ref().try_into().unwrap()
}

/// Gumroad 現行格式：四段各八個十六進位字元，接受複製時的空白與小寫。
pub fn gumroad_key(key: &str) -> Option<String> {
    let k: String = key.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_ascii_uppercase();
    let parts: Vec<_> = k.split('-').collect();
    (parts.len() == 4 && parts.iter().all(|p| p.len() == 8 && p.bytes().all(|c| c.is_ascii_hexdigit()))).then_some(k)
}

#[derive(Debug, PartialEq)]
enum OnlineError { Invalid, Unavailable }
impl OnlineError {
    fn message(&self) -> &'static str {
        match self {
            Self::Invalid => "Gumroad 授權碼無效、已停用或訂單已退款／爭議中。請核對購買收據。",
            Self::Unavailable => "暫時無法連上 Gumroad 驗證授權。請確認網路後重試；免費功能不受影響。",
        }
    }
}

/// 僅接受符合此商品與此授權碼的已付款有效回應；不信任本機設定內的聲明。
fn parse_purchase_with_mode(v: &serde_json::Value, key: &str, allow_test: bool) -> Result<Claims, OnlineError> {
    let p = v.get("purchase").ok_or(OnlineError::Invalid)?;
    if v.get("success").and_then(|x| x.as_bool()) != Some(true)
        || p.get("product_id").and_then(|x| x.as_str()) != Some(GUMROAD_PRODUCT)
        || p.get("license_key").and_then(|x| x.as_str()).and_then(gumroad_key).as_deref() != Some(key)
        || !(p.get("test").and_then(|x| x.as_bool()) == Some(false)
            || (allow_test && p.get("test").and_then(|x| x.as_bool()) == Some(true)))
        || p.get("refunded").and_then(|x| x.as_bool()) != Some(false)
        || p.get("chargebacked").and_then(|x| x.as_bool()) != Some(false)
        || !(p.get("disputed").and_then(|x| x.as_bool()) == Some(false)
            || (p.get("disputed").and_then(|x| x.as_bool()) == Some(true)
                && p.get("dispute_won").and_then(|x| x.as_bool()) == Some(true)))
    { return Err(OnlineError::Invalid); }
    let email = p.get("email").and_then(|x| x.as_str()).filter(|x| !x.is_empty() && x.len() <= 320).ok_or(OnlineError::Invalid)?;
    let id = p.get("sale_id").and_then(|x| x.as_str()).filter(|x| !x.is_empty() && x.len() <= 128).ok_or(OnlineError::Invalid)?;
    Ok(Claims { e: email.to_owned(), i: crate::monitor::now_secs(), x: None, id: id.to_owned() })
}

#[cfg(test)]
fn parse_purchase(v: &serde_json::Value, key: &str) -> Result<Claims, OnlineError> {
    parse_purchase_with_mode(v, key, false)
}

fn online_request_mode(key: &str, allow_test: bool) -> Result<Claims, OnlineError> {
    use std::io::Read;
    let a = ureq::AgentBuilder::new()
        .redirects(0).try_proxy_from_env(true).timeout_connect(Duration::from_secs(5))
        .timeout(Duration::from_secs(12)).build();
    let r = a.post(GUMROAD_VERIFY).send_form(&[
        ("product_id", GUMROAD_PRODUCT), ("license_key", key), ("increment_uses_count", "false")
    ]);
    let r = match r {
        Ok(r) => r,
        Err(ureq::Error::Status(400 | 404, _)) => return Err(OnlineError::Invalid),
        Err(e) => { #[cfg(test)] eprintln!("Gumroad transport failure: {e}"); let _ = e; return Err(OnlineError::Unavailable); },
    };
    if r.status() != 200 { return Err(OnlineError::Unavailable); }
    let mut bytes = Vec::new();
    r.into_reader().take(1024 * 1024 + 1).read_to_end(&mut bytes).map_err(|_| OnlineError::Unavailable)?;
    if bytes.len() > 1024 * 1024 { return Err(OnlineError::Unavailable); }
    let v = serde_json::from_slice(&bytes).map_err(|_| OnlineError::Unavailable)?;
    parse_purchase_with_mode(&v, key, allow_test)
}

fn online_request(key: &str) -> Result<Claims, OnlineError> {
    online_request_mode(key, false)
}

fn apply_online_result(key: &str, result: Result<Claims, OnlineError>) -> Result<Claims, OnlineError> {
    let h = key_hash(key);
    let mut cache = online_cache().lock().unwrap();
    cache.retain(|_, g| g.verified.elapsed() < ONLINE_GRACE);
    match result {
        Ok(c) => {
            if cache.len() >= 16 && !cache.contains_key(&h) { cache.clear(); }
            cache.insert(h, OnlineGrant { claims: c.clone(), verified: Instant::now() });
            Ok(c)
        }
        Err(e) => {
            if e == OnlineError::Invalid { cache.remove(&h); }
            Err(e)
        }
    }
}

fn cached(key: &str) -> Option<Claims> {
    online_cache().lock().unwrap().get(&key_hash(key))
        .filter(|g| g.verified.elapsed() < ONLINE_GRACE).map(|g| g.claims.clone())
}

/// Gumroad 每次啟動重新驗證；驗證後當次執行遇到斷線可暫用最多 24 小時。
/// 正式拒絕（例如退款）的結果即刻清除狀態，不增加使用次數。
pub fn verify_activation(key: &str) -> Result<Claims, String> {
    if let Some(k) = gumroad_key(key) {
        apply_online_result(&k, online_request(&k)).map_err(|e| e.message().to_owned())
    } else { verify(key) }
}

pub fn spawn_online_refresh(st: std::sync::Arc<crate::state::AppState>) {
    tokio::spawn(async move {
        loop {
            let k = st.cfg.read().unwrap().license.as_deref().and_then(gumroad_key);
            if let Some(k) = k {
                let _ = tokio::task::spawn_blocking(move || {
                    let result = online_request(&k);
                    let _ = apply_online_result(&k, result);
                }).await;
            }
            tokio::time::sleep(REFRESH_INTERVAL).await;
        }
    });
}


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
    cfg.license.as_deref().and_then(|k| {
        if let Some(k) = gumroad_key(k) { cached(&k) } else { verify(k).ok() }
    })
}

/// 還沒啟用 Pro 時，找 App 旁邊的授權檔自動啟用：
/// Windows／Linux：執行檔同一個資料夾；Mac：HomeDrop.app 裡的 Resources，或 .app 旁邊。
pub fn auto_activate(st: &crate::state::AppState) {
    if { let c = st.cfg.read().unwrap(); active(&c).is_some() || c.license.as_deref().and_then(gumroad_key).is_some() } {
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

#[cfg(test)]
mod gumroad_tests {
    use super::*;
    use serde_json::json;
    const KEY: &str = "AAAAAAAA-BBBBBBBB-CCCCCCCC-DDDDDDDD";
    fn purchase() -> serde_json::Value {
        json!({"success": true, "purchase": {
            "product_id": GUMROAD_PRODUCT, "license_key": KEY, "email":"buyer@example.invalid",
            "sale_id":"test-sale", "test":false, "refunded":false,"chargebacked":false,"disputed":false,"dispute_won":false
        }})
    }
    #[test]
    fn gumroad_normalization() {
        assert_eq!(gumroad_key(" aaaaaaaa-bbbbbbbb-cccccccc-dddddddd "), Some(KEY.into()));
        assert!(gumroad_key("HDPRO-foobar").is_none());
        assert!(gumroad_key("AAAAAAAA-BBBBBBBB-CCCCCCCC-DDDDDDDZ").is_none());
    }
    #[test]
    fn gumroad_invalid_purchase_denied() {
        assert!(parse_purchase(&purchase(), KEY).is_ok());
        for field in ["test", "refunded", "chargebacked", "disputed"] {
            let mut v = purchase(); v["purchase"][field] = json!(true);
            assert_eq!(parse_purchase(&v, KEY).unwrap_err(), OnlineError::Invalid);
        }
        let mut v = purchase(); v["purchase"]["product_id"] = json!("wrong");
        assert!(parse_purchase(&v, KEY).is_err());
        let mut v = purchase(); v["purchase"]["license_key"] = json!("00000000-00000000-00000000-00000000");
        assert!(parse_purchase(&v, KEY).is_err());
        let mut v = purchase(); v["purchase"].as_object_mut().unwrap().remove("refunded");
        assert!(parse_purchase(&v, KEY).is_err());
    }
    #[test]
    #[ignore = "requires a real creator test-order key in the environment"]
    fn gumroad_live_test_order() {
        let key = std::env::var("HOMEDROP_GUMROAD_TEST_KEY").expect("test key required");
        let key = gumroad_key(&key).expect("bad test key format");
        assert!(online_request_mode(&key, true).is_ok(), "creator test order was not accepted by Gumroad");
        assert!(matches!(online_request(&key), Err(OnlineError::Invalid)), "production verification must reject test orders");
    }
    #[test]
    fn gumroad_session_cache_not_a_local_claim() {
        let mut cfg = crate::config::Config::default();
        cfg.license = Some(KEY.into());
        assert!(active(&cfg).is_none());
        apply_online_result(KEY, parse_purchase(&purchase(), KEY)).unwrap();
        assert!(active(&cfg).is_some());
        let _ = apply_online_result(KEY, Err(OnlineError::Unavailable));
        assert!(active(&cfg).is_some());
        let _ = apply_online_result(KEY, Err(OnlineError::Invalid));
        assert!(active(&cfg).is_none());
        apply_online_result(KEY, parse_purchase(&purchase(), KEY)).unwrap();
        online_cache().lock().unwrap().get_mut(&key_hash(KEY)).unwrap().verified -= ONLINE_GRACE;
        assert!(active(&cfg).is_none());
    }
}
