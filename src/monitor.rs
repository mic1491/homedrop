//! 連線管理與活動紀錄。
//!
//! - 每個請求經過 `track` 中介層：記下是哪台裝置（IP + 裝置種類）、誰、在傳什麼、傳了多少
//! - 被封鎖的 IP 直接拒絕；正在傳輸的連線會被中斷
//! - 訪客可限制同時裝置數與每台速度
//! - 活動紀錄：上傳、刪除、還原、改名、登入… 寫進 activity.log（JSON Lines，超過 5 MB 自動輪替）

use crate::auth::Ident;
use crate::state::AppState;
use axum::body::Body;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use futures_util::StreamExt;
use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::io::Write;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// 超過這段時間沒動靜就算離線；再久一點就從清單移除
const ONLINE: Duration = Duration::from_secs(90);
const FORGET: Duration = Duration::from_secs(3600);

pub fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// 從 User-Agent 判斷是什麼裝置
pub fn device_label(ua: &str) -> String {
    let u = ua.to_lowercase();
    if u.contains("webdavfs") || u.contains("webdavlib") {
        return "Mac（Finder）".into();
    }
    if u.contains("microsoft-webdav") || u.contains("davclnt") {
        return "Windows（檔案總管）".into();
    }
    let os = if u.contains("iphone") {
        "iPhone"
    } else if u.contains("ipad") {
        "iPad"
    } else if u.contains("android") {
        "Android"
    } else if u.contains("windows") {
        "Windows"
    } else if u.contains("macintosh") || u.contains("mac os") {
        "Mac"
    } else if u.contains("linux") {
        "Linux"
    } else if u.contains("curl") || u.contains("python") || u.contains("wget") {
        "程式 / 指令"
    } else {
        "其他裝置"
    };
    os.into()
}

/// 簡單的令牌桶限速（每台裝置一個，上傳下載共用）
pub struct Limiter {
    bytes_per_sec: f64,
    state: Mutex<(Instant, f64)>,
}

impl Limiter {
    fn new(bytes_per_sec: f64) -> Self {
        Limiter { bytes_per_sec, state: Mutex::new((Instant::now(), bytes_per_sec)) }
    }
    /// 取得 n 個位元組的額度，不夠就回傳要等多久
    fn take(&self, n: usize) -> Duration {
        let mut s = self.state.lock().unwrap();
        let now = Instant::now();
        let refill = now.duration_since(s.0).as_secs_f64() * self.bytes_per_sec;
        s.0 = now;
        s.1 = (s.1 + refill).min(self.bytes_per_sec); // 最多累積 1 秒
        s.1 -= n as f64;
        if s.1 >= 0.0 { Duration::ZERO } else { Duration::from_secs_f64(-s.1 / self.bytes_per_sec) }
    }
}

pub struct Device {
    pub ip: IpAddr,
    pub label: String,
    pub user: String,
    pub guest: bool,
    pub first_seen: u64,
    pub last_seen: Instant,
    pub requests: u64,
    pub up: Arc<AtomicU64>,
    pub down: Arc<AtomicU64>,
    /// 被封鎖時設為 true，正在進行的傳輸會被中斷
    pub cut: Arc<AtomicBool>,
    pub limiter: Option<Arc<Limiter>>,
}

pub struct Transfer {
    pub device: String,
    pub name: String,
    /// "up" / "down"
    pub dir: &'static str,
    pub total: Option<u64>,
    pub up: Arc<AtomicU64>,
    pub down: Arc<AtomicU64>,
    pub started: u64,
}

#[derive(Clone, Serialize)]
pub struct Activity {
    pub t: u64,
    pub user: String,
    pub ip: String,
    pub device: String,
    pub action: String,
    pub detail: String,
}

#[derive(Default)]
pub struct Monitor {
    pub devices: Mutex<HashMap<String, Device>>,
    pub transfers: Mutex<HashMap<u64, Transfer>>,
    next_id: AtomicU64,
    pub recent: Mutex<VecDeque<Activity>>,
    log_lock: Mutex<()>,
}

/// 傳輸結束（回應本體送完或連線中斷）時移除
struct TransferGuard {
    st: Arc<AppState>,
    id: u64,
}
impl Drop for TransferGuard {
    fn drop(&mut self) {
        self.st.monitor.transfers.lock().unwrap().remove(&self.id);
    }
}

fn device_key(ip: IpAddr, label: &str) -> String {
    format!("{ip}|{label}")
}

/// 這個請求是不是「傳檔案」：要列在連線管理的傳輸清單裡
fn transfer_info(req: &Request) -> Option<(String, &'static str)> {
    let path = req.uri().path();
    let decoded = || percent_encoding::percent_decode_str(path).decode_utf8_lossy().into_owned();
    let last = |p: &str| p.trim_end_matches('/').rsplit('/').next().unwrap_or("").to_string();
    let m = req.method().as_str();
    if path.starts_with("/f/") && m == "GET" {
        return Some((last(&decoded()), "down"));
    }
    if path.starts_with("/api/zip/") && m == "GET" {
        return Some((last(&decoded()), "down"));
    }
    if path.starts_with("/dav/") && (m == "GET" || m == "PUT") {
        let n = last(&decoded());
        if n.starts_with("._") || n == ".DS_Store" {
            return None; // Finder 的隱藏檔不列
        }
        return Some((n, if m == "PUT" { "up" } else { "down" }));
    }
    if path == "/api/upload" && m == "PUT" {
        let q = req.uri().query().unwrap_or("");
        let name = q
            .split('&')
            .find_map(|kv| kv.strip_prefix("name="))
            .map(|v| percent_encoding::percent_decode_str(&v.replace('+', " ")).decode_utf8_lossy().into_owned())
            .unwrap_or_default();
        return Some((name.rsplit('/').next().unwrap_or("").to_string(), "up"));
    }
    if path.starts_with("/api/r/") && path.ends_with("/upload") && m == "PUT" {
        let q = req.uri().query().unwrap_or("");
        let name = q
            .split('&')
            .find_map(|kv| kv.strip_prefix("name="))
            .map(|v| percent_encoding::percent_decode_str(&v.replace('+', " ")).decode_utf8_lossy().into_owned())
            .unwrap_or_default();
        return Some((format!("（收件）{}", name.rsplit('/').next().unwrap_or("")), "up"));
    }
    if path == "/api/webbackup" && m == "PUT" {
        let q = req.uri().query().unwrap_or("");
        let name = q
            .split('&')
            .find_map(|kv| kv.strip_prefix("name="))
            .map(|v| percent_encoding::percent_decode_str(&v.replace('+', " ")).decode_utf8_lossy().into_owned())
            .unwrap_or_default();
        return Some((format!("（備份照片）{}", name.rsplit('/').next().unwrap_or("")), "up"));
    }
    if path == "/api/backup" && m == "PUT" {
        return Some(("（手機自動備份）".into(), "up"));
    }
    if path.starts_with("/s/") && path.contains("/f/") && m == "GET" {
        return Some((last(&decoded()), "down"));
    }
    if path == "/api/upload-batch" && m == "PUT" {
        return Some(("（多個小檔案）".into(), "up"));
    }
    None
}

/// 計數（必要時限速、被封鎖時中斷）的資料流
fn counted(
    body: Body,
    counter: Arc<AtomicU64>,
    extra: Option<Arc<AtomicU64>>,
    cut: Arc<AtomicBool>,
    limiter: Option<Arc<Limiter>>,
    guard: Option<TransferGuard>,
) -> Body {
    let stream = body.into_data_stream().then(move |chunk| {
        let (counter, extra, cut, limiter) = (counter.clone(), extra.clone(), cut.clone(), limiter.clone());
        let _keep = &guard;
        async move {
            if cut.load(Ordering::Relaxed) {
                return Err(axum::Error::new(std::io::Error::other("此裝置已被封鎖")));
            }
            let c = chunk?;
            if let Some(l) = &limiter {
                let wait = l.take(c.len());
                if !wait.is_zero() {
                    tokio::time::sleep(wait).await;
                }
            }
            counter.fetch_add(c.len() as u64, Ordering::Relaxed);
            if let Some(e) = &extra {
                e.fetch_add(c.len() as u64, Ordering::Relaxed);
            }
            Ok::<_, axum::Error>(c)
        }
    });
    // guard 要跟著資料流活到最後：放進一個空的 map 裡讓 closure 擁有它
    Body::from_stream(stream)
}

/// 中介層：辨識裝置、封鎖、訪客限制、傳輸計數
pub async fn track(State(st): State<Arc<AppState>>, mut req: Request, next: Next) -> Response {
    let peer = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0)
        .unwrap_or_else(|| SocketAddr::from(([127, 0, 0, 1], 0)));
    let ip = peer.ip();
    let ua = req.headers().get(header::USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or("");
    let label = device_label(ua);

    // 1. 封鎖名單（本機永遠不擋，避免把自己鎖在外面）
    let blocked = !ip.is_loopback() && st.cfg.read().unwrap().blocked.iter().any(|b| b.ip == ip.to_string());
    if blocked {
        return (StatusCode::FORBIDDEN, "此裝置已被管理員封鎖").into_response();
    }

    // 2. 辨識身分（結果放進 extensions，handler 不用再算一次）
    let st2 = st.clone();
    let headers = req.headers().clone();
    let ident = if crate::auth::has_basic(&headers) {
        // Basic Auth 第一次要跑慢雜湊：放到 blocking 執行緒，不卡住其他連線
        tokio::task::spawn_blocking(move || crate::auth::identify(&st2, &headers, peer)).await.unwrap_or_else(|_| Ident::anonymous())
    } else {
        crate::auth::identify(&st, &headers, peer)
    };

    // 3. 訪客限制
    let (max_guests, guest_rate) = {
        let c = st.cfg.read().unwrap();
        (c.guest_max_devices, c.guest_speed_mbps)
    };
    let key = device_key(ip, &label);
    let (cut, limiter, dev_up, dev_down) = {
        let mut devs = st.monitor.devices.lock().unwrap();
        devs.retain(|_, d| d.last_seen.elapsed() < FORGET);
        if ident.guest && max_guests > 0 && !devs.contains_key(&key) {
            let online_guests = devs.values().filter(|d| d.guest && d.last_seen.elapsed() < ONLINE).count();
            if online_guests >= max_guests as usize {
                return (StatusCode::TOO_MANY_REQUESTS, "訪客人數已滿，請稍後再試").into_response();
            }
        }
        let d = devs.entry(key.clone()).or_insert_with(|| Device {
            ip,
            label: label.clone(),
            user: String::new(),
            guest: false,
            first_seen: now_secs(),
            last_seen: Instant::now(),
            requests: 0,
            up: Arc::default(),
            down: Arc::default(),
            cut: Arc::default(),
            limiter: None,
        });
        d.last_seen = Instant::now();
        d.requests += 1;
        if !ident.name.is_empty() {
            d.user = ident.name.clone();
        }
        d.guest = ident.guest;
        d.cut.store(false, Ordering::Relaxed);
        // 只限制訪客；速度設定改了就換新的限速器
        let want = (ident.guest && guest_rate > 0.0).then(|| guest_rate * 1_000_000.0);
        match (&d.limiter, want) {
            (Some(l), Some(w)) if (l.bytes_per_sec - w).abs() < 1.0 => {}
            (_, Some(w)) => d.limiter = Some(Arc::new(Limiter::new(w))),
            (_, None) => d.limiter = None,
        }
        (d.cut.clone(), d.limiter.clone(), d.up.clone(), d.down.clone())
    };
    req.extensions_mut().insert(ident);

    // 4. 傳輸清單
    let guard = transfer_info(&req).map(|(name, dir)| {
        let id = st.monitor.next_id.fetch_add(1, Ordering::Relaxed);
        let total = if dir == "up" {
            req.headers().get(header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok())
        } else {
            None
        };
        let t = Transfer {
            device: key.clone(),
            name,
            dir,
            total,
            up: Arc::default(),
            down: Arc::default(),
            started: now_secs(),
        };
        let (tu, td) = (t.up.clone(), t.down.clone());
        st.monitor.transfers.lock().unwrap().insert(id, t);
        (TransferGuard { st: st.clone(), id }, tu, td, id)
    });

    let (guard, t_up, t_down, tid) = match guard {
        Some((g, u, d, id)) => (Some(g), Some(u), Some(d), Some(id)),
        None => (None, None, None, None),
    };

    // 上傳的資料流：計數＋限速＋可中斷
    let (parts, body) = req.into_parts();
    let body = counted(body, dev_up, t_up, cut.clone(), limiter.clone(), None);
    let (m, path) = (parts.method.clone(), parts.uri.path().to_string());
    let resp = next.run(Request::from_parts(parts, body)).await;
    if resp.status().is_server_error() {
        crate::diag::warn(format!("{m} {path} → {}（{} {}）", resp.status(), label, ip));
    }

    // 下載的資料流；傳輸紀錄跟著它活到送完為止
    if let (Some(id), Some(len)) = (tid, resp.headers().get(header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok())) {
        if let Some(t) = st.monitor.transfers.lock().unwrap().get_mut(&id) {
            if t.dir == "down" {
                t.total = Some(len);
            }
        }
    }
    let (parts, body) = resp.into_parts();
    Response::from_parts(parts, counted(body, dev_down, t_down, cut, limiter, guard))
}

// ───────── 活動紀錄 ─────────

fn log_path() -> std::path::PathBuf {
    crate::config::config_dir().join("activity.log")
}

impl Monitor {
    pub fn log(&self, who: &Ident, action: &str, detail: impl Into<String>) {
        let a = Activity {
            t: now_secs(),
            user: if who.name.is_empty() { "（未登入）".into() } else { who.name.clone() },
            ip: who.ip.map(|i| i.to_string()).unwrap_or_default(),
            device: who.device.clone(),
            action: action.into(),
            detail: detail.into(),
        };
        {
            let mut r = self.recent.lock().unwrap();
            r.push_back(a.clone());
            while r.len() > 2000 {
                r.pop_front();
            }
        }
        let _g = self.log_lock.lock().unwrap();
        let p = log_path();
        // 超過 5 MB 輪替成 activity.1.log
        if std::fs::metadata(&p).is_ok_and(|m| m.len() > 5 * 1024 * 1024) {
            let _ = std::fs::rename(&p, p.with_extension("1.log"));
        }
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
            if let Ok(line) = serde_json::to_string(&a) {
                let _ = writeln!(f, "{line}");
            }
        }
    }

    /// 啟動時把最近的紀錄讀回記憶體
    pub fn load_recent(&self) {
        let mut items: Vec<Activity> = Vec::new();
        for p in [log_path().with_extension("1.log"), log_path()] {
            if let Ok(s) = std::fs::read_to_string(&p) {
                items.extend(s.lines().filter_map(|l| serde_json::from_str::<ActivityIn>(l).ok()).map(Into::into));
            }
        }
        let skip = items.len().saturating_sub(2000);
        self.recent.lock().unwrap().extend(items.into_iter().skip(skip));
    }

    /// 給連線管理頁面用的快照
    pub fn snapshot(&self) -> serde_json::Value {
        let devs = self.devices.lock().unwrap();
        let trans = self.transfers.lock().unwrap();
        let mut list: Vec<serde_json::Value> = devs
            .iter()
            .map(|(k, d)| {
                let ts: Vec<serde_json::Value> = trans
                    .values()
                    .filter(|t| &t.device == k)
                    .map(|t| {
                        let done = if t.dir == "up" { t.up.load(Ordering::Relaxed) } else { t.down.load(Ordering::Relaxed) };
                        serde_json::json!({ "name": t.name, "dir": t.dir, "done": done, "total": t.total, "started": t.started })
                    })
                    // 只列真的在傳東西的（縮圖之類一下就結束的不列）
                    .filter(|v| v["done"].as_u64().unwrap_or(0) > 0 || v["total"].as_u64().unwrap_or(0) > 1_000_000)
                    .collect();
                serde_json::json!({
                    "id": k,
                    "ip": d.ip.to_string(),
                    "label": d.label,
                    "user": d.user,
                    "guest": d.guest,
                    "local": d.ip.is_loopback(),
                    "online": d.last_seen.elapsed() < ONLINE,
                    "idle_secs": d.last_seen.elapsed().as_secs(),
                    "first_seen": d.first_seen,
                    "requests": d.requests,
                    "up": d.up.load(Ordering::Relaxed),
                    "down": d.down.load(Ordering::Relaxed),
                    "limited": d.limiter.is_some(),
                    "transfers": ts,
                })
            })
            .collect();
        list.sort_by_key(|v| (!v["online"].as_bool().unwrap_or(false), v["idle_secs"].as_u64().unwrap_or(0)));
        serde_json::json!({ "devices": list, "now": now_secs() })
    }

    /// 封鎖某個 IP：立刻中斷它正在進行的傳輸
    pub fn cut_ip(&self, ip: &str) {
        for d in self.devices.lock().unwrap().values() {
            if d.ip.to_string() == ip {
                d.cut.store(true, Ordering::Relaxed);
            }
        }
    }
}

#[derive(serde::Deserialize)]
struct ActivityIn {
    t: u64,
    user: String,
    ip: String,
    device: String,
    action: String,
    detail: String,
}
impl From<ActivityIn> for Activity {
    fn from(a: ActivityIn) -> Self {
        Activity { t: a.t, user: a.user, ip: a.ip, device: a.device, action: a.action, detail: a.detail }
    }
}
