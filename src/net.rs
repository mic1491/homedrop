//! 區網資訊：找出本機 IP、目前 Wi-Fi 名稱、Bonjour/mDNS 廣播（http://名稱.local）。

use std::net::{IpAddr, Ipv4Addr};
use std::process::Command;

fn is_private(ip: &Ipv4Addr) -> bool {
    ip.is_private() && !ip.is_link_local()
}

/// 一張可以讓手機連進來的網卡
#[derive(Clone, Debug, serde::Serialize)]
pub struct Nic {
    /// 系統裡的名稱（en0、Wi-Fi、乙太網路…）
    pub name: String,
    /// 給人看的種類：Wi-Fi / 有線網路 / 其他
    pub kind: String,
    pub ip: Ipv4Addr,
    /// 路由器看到的 MAC 位址（Mac 的「私人 Wi-Fi 位址」也會正確顯示）
    pub mac: Option<String>,
    /// MAC 是隨機產生的私人位址（設定路由器保留 IP 時要改成「固定」）
    pub private_mac: bool,
    /// 這張網卡是預設路由（上網走的那張）
    pub default_route: bool,
}

/// 虛擬網卡與 VPN：手機連不到，不顯示
fn is_virtual(name: &str) -> bool {
    let n = name.to_lowercase();
    const PREFIX: &[&str] = &[
        "docker", "veth", "vmnet", "vboxnet", "utun", "tun", "tap", "ppp", "ipsec", "gif", "stf", "bridge", "virbr",
        "llw", "awdl", "anpi", "ap1", "wg", "zt", "tailscale",
    ];
    // lo / lo0 是本機回環；不能用前綴比對，否則會誤殺 Windows 的「Local Area Connection」
    if n == "lo" || (n.starts_with("lo") && n[2..].chars().all(|c| c.is_ascii_digit())) {
        return true;
    }
    const CONTAINS: &[&str] = &[
        "vethernet", "vmware", "virtualbox", "hyper-v", "tailscale", "zerotier", "wireguard", "vpn", "loopback",
        "bluetooth", "藍牙", "npcap", "teredo", "isatap", "openvpn", "fortinet", "cisco", "parallels",
    ];
    PREFIX.iter().any(|p| n.starts_with(p)) || CONTAINS.iter().any(|c| n.contains(c))
}

/// 上網走的那個 IP（不會真的送出封包，只是問系統路由表）
fn default_route_ip() -> Option<Ipv4Addr> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("8.8.8.8:80").ok()?;
    match s.local_addr().ok()?.ip() {
        IpAddr::V4(ip) => Some(ip),
        _ => None,
    }
}

/// macOS：裝置名稱 → 「Wi-Fi」「Ethernet」這類硬體埠名稱（快取 5 分鐘，避免一直執行系統指令）
#[cfg(target_os = "macos")]
fn port_names() -> std::collections::HashMap<String, String> {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    static CACHE: Mutex<Option<(Instant, std::collections::HashMap<String, String>)>> = Mutex::new(None);
    if let Some((t, m)) = CACHE.lock().unwrap().as_ref() {
        if t.elapsed() < Duration::from_secs(300) {
            return m.clone();
        }
    }
    let m = read_port_names();
    *CACHE.lock().unwrap() = Some((Instant::now(), m.clone()));
    m
}

#[cfg(target_os = "macos")]
fn read_port_names() -> std::collections::HashMap<String, String> {
    let mut m = std::collections::HashMap::new();
    if let Some(out) = run("/usr/sbin/networksetup", &["-listallhardwareports"]) {
        let mut port = None;
        for l in out.lines() {
            if let Some(p) = l.strip_prefix("Hardware Port: ") {
                port = Some(p.trim().to_string());
            } else if let Some(d) = l.strip_prefix("Device: ") {
                if let Some(p) = port.take() {
                    m.insert(d.trim().to_string(), p);
                }
            }
        }
    }
    m
}
#[cfg(not(target_os = "macos"))]
fn port_names() -> std::collections::HashMap<String, String> {
    Default::default()
}

fn kind_of(name: &str, port: Option<&String>) -> String {
    let s = port.map(|p| p.to_lowercase()).unwrap_or_else(|| name.to_lowercase());
    if s.contains("wi-fi") || s.contains("wifi") || s.contains("wlan") || s.contains("wireless") || s.contains("無線") {
        "Wi-Fi".into()
    } else if s.contains("ethernet") || s.contains("乙太") || s.contains("thunderbolt") || s.contains("usb") || s.starts_with("eth") || s.starts_with("en") {
        "有線網路".into()
    } else {
        port.cloned().unwrap_or_else(|| name.to_string())
    }
}

/// 手機可能連得到的網卡，最佳的排第一：
/// 預設路由 > Wi-Fi / 有線網路 > 其他；192.168.x 優先；排除 VPN 與虛擬網卡
pub fn lan_nics() -> Vec<Nic> {
    let def = default_route_ip();
    let ports = port_names();
    let mut v: Vec<Nic> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter(|i| !i.is_loopback() && !is_virtual(&i.name))
        .filter_map(|i| match i.ip() {
            IpAddr::V4(ip) if is_private(&ip) => Some((i.name, ip)),
            _ => None,
        })
        .map(|(name, ip)| {
            let port = ports.get(&name);
            if port.is_some_and(|p| is_virtual(p)) {
                return None;
            }
            let mac = mac_address::mac_address_by_name(&name).ok().flatten().map(|m| m.bytes());
            Some(Nic {
                kind: kind_of(&name, port),
                private_mac: mac.is_some_and(|b| b[0] & 0x02 != 0),
                mac: mac.map(|b| b.iter().map(|x| format!("{x:02X}")).collect::<Vec<_>>().join(":")),
                default_route: Some(ip) == def,
                name,
                ip,
            })
        })
        .flatten()
        .collect();
    let rank = |n: &Nic| {
        let o = n.ip.octets();
        (
            !n.default_route,
            !(n.kind == "Wi-Fi" || n.kind == "有線網路"),
            if o[0] == 192 { 0 } else if o[0] == 10 { 1 } else { 2 },
        )
    };
    v.sort_by_key(|n| rank(n));
    v.dedup_by_key(|n| n.ip);
    v
}

/// 區網 IPv4，最可能讓手機連得到的排第一
pub fn lan_ips() -> Vec<Ipv4Addr> {
    lan_nics().into_iter().map(|n| n.ip).collect()
}

pub fn mdns_host(name: &str) -> String {
    let s: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let s = s.trim_matches('-').to_string();
    if s.is_empty() { "homedrop".into() } else { s }
}

/// 這台 HomeDrop 的固定識別碼（給「附近的 HomeDrop」分辨自己）
pub fn server_id(secret: &str) -> String {
    let d = ring::digest::digest(&ring::digest::SHA256, format!("homedrop-id:{secret}").as_bytes());
    d.as_ref()[..6].iter().map(|b| format!("{b:02x}")).collect()
}

/// 附近的 HomeDrop（Bonjour 搜尋 _homedrop._tcp，約 1.5 秒）
#[derive(serde::Serialize, Clone)]
pub struct Nearby {
    pub id: String,
    pub name: String,
    pub host: String,
    pub ip: String,
    pub port: u16,
    pub version: String,
}

pub fn browse_nearby(wait: std::time::Duration) -> Vec<Nearby> {
    let Ok(d) = mdns_sd::ServiceDaemon::new() else { return vec![] };
    let Ok(rx) = d.browse("_homedrop._tcp.local.") else { let _ = d.shutdown(); return vec![] };
    let end = std::time::Instant::now() + wait;
    let mut out: Vec<Nearby> = Vec::new();
    while let Some(left) = end.checked_duration_since(std::time::Instant::now()) {
        match rx.recv_timeout(left) {
            Ok(mdns_sd::ServiceEvent::ServiceResolved(s)) => {
                let prop = |k: &str| s.get_property_val_str(k).unwrap_or("").to_string();
                let mut v4: Vec<Ipv4Addr> = s.get_addresses_v4().into_iter().collect();
                v4.sort_by_key(|ip| !ip.is_private());
                let Some(ip) = v4.first() else { continue };
                let id = prop("id");
                let name = s.get_fullname().split("._homedrop").next().unwrap_or("").replace("\\032", " ").to_string();
                let n = Nearby { id: id.clone(), name: if prop("n").is_empty() { name } else { prop("n") }, host: s.get_hostname().trim_end_matches('.').to_string(), ip: ip.to_string(), port: s.get_port(), version: prop("v") };
                if let Some(o) = out.iter_mut().find(|o| !id.is_empty() && o.id == id) { *o = n } else { out.push(n) }
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
    let _ = d.stop_browse("_homedrop._tcp.local.");
    let _ = d.shutdown();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// 啟動 Bonjour 廣播，回傳的 daemon 要保持存活
pub fn start_mdns(name: &str, port: u16, id: &str) -> Option<mdns_sd::ServiceDaemon> {
    let daemon = mdns_sd::ServiceDaemon::new().ok()?;
    let host = format!("{}.local.", mdns_host(name));
    let ips: Vec<IpAddr> = lan_ips().into_iter().map(IpAddr::V4).collect();
    for (ty, props) in [
        ("_http._tcp.local.", vec![("path", "/")]),
        ("_webdav._tcp.local.", vec![("path", "/dav/")]),
        ("_homedrop._tcp.local.", vec![("id", id), ("v", env!("CARGO_PKG_VERSION")), ("n", name)]),
    ] {
        match mdns_sd::ServiceInfo::new(ty, name, &host, &ips[..], port, &props[..]) {
            Ok(info) => {
                if let Err(e) = daemon.register(info.enable_addr_auto()) {
                    crate::diag::error(format!("mDNS 註冊失敗 {ty}: {e}"));
                }
            }
            Err(e) => crate::diag::error(format!("mDNS 設定錯誤 {ty}: {e}")),
        }
    }
    Some(daemon)
}

fn run(cmd: &str, args: &[&str]) -> Option<String> {
    let mut c = Command::new(cmd);
    c.args(args);
    crate::desktop::no_window(&mut c);
    let out = c.output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// 目前連線的 Wi-Fi 名稱（盡力而為，拿不到就回 None）
pub fn wifi_name() -> Option<String> {
    let found = if cfg!(target_os = "macos") {
        run("/usr/sbin/ipconfig", &["getsummary", "en0"]).and_then(|s| {
            s.lines()
                .map(str::trim)
                .find_map(|l| l.strip_prefix("SSID : ").map(|v| v.trim().to_string()))
        })
    } else if cfg!(windows) {
        run("netsh", &["wlan", "show", "interfaces"]).and_then(|s| {
            s.lines().map(str::trim).find_map(|l| {
                let (k, v) = l.split_once(':')?;
                (k.trim() == "SSID").then(|| v.trim().to_string())
            })
        })
    } else {
        run("iwgetid", &["-r"]).map(|s| s.trim().to_string())
    };
    // macOS 15 沒有定位權限時會回 <redacted>
    found.filter(|s| !s.is_empty() && !s.contains("redacted"))
}

// ───────── 外網 IP（按了才查）─────────

/// Amazon 的查 IP 服務：只回傳一行 IP。對方只會看到這條連線本身，不帶帳號、檔案或裝置資料
const WAN_IP_URL: &str = "https://checkip.amazonaws.com/";

pub fn wan_ip() -> Result<Ipv4Addr, String> {
    wan_ip_from(WAN_IP_URL)
}

fn wan_ip_from(url: &str) -> Result<Ipv4Addr, String> {
    use std::io::Read;
    let res = ureq::AgentBuilder::new()
        .timeout(std::time::Duration::from_secs(8))
        .redirects(0)
        .user_agent("HomeDrop")
        .build()
        .get(url)
        .call()
        .map_err(|e| {
            crate::diag::warn(format!("查詢外網 IP 失敗：{e}"));
            "查不到外網 IP，請確認這台電腦能上網，再試一次"
        })?;
    let mut s = String::new();
    // 回來的不是 IP（例如要先登入的 Wi-Fi 頁面）就當作查不到
    let _ = res.into_reader().take(64).read_to_string(&mut s);
    s.trim().parse().map_err(|_| "查到的內容不是 IP，這個網路可能要先登入才能上網".to_string())
}

// ───────── Tailscale（出門在外也能連）─────────

/// Tailscale 的位址範圍 100.64.0.0/10
pub fn is_tailscale(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => v.octets()[0] == 100 && (v.octets()[1] & 0xC0) == 64,
        IpAddr::V6(v) => v.segments()[0] == 0xfd7a && v.segments()[1] == 0x115c && v.segments()[2] == 0xa1e0,
        }
}

#[derive(Clone, Debug, serde::Serialize, Default)]
pub struct Tailnet {
    /// 這台電腦在 Tailscale 裡的 IP（100.x.y.z）
    pub ip: Option<Ipv4Addr>,
    /// MagicDNS 名稱，例如 my-mac.tail1234.ts.net
    pub dns: Option<String>,
    /// 有裝 Tailscale（找得到程式）
    pub installed: bool,
}

fn tailscale_cli() -> Option<std::path::PathBuf> {
    let mut c: Vec<std::path::PathBuf> = Vec::new();
    if cfg!(target_os = "macos") {
        c.push("/Applications/Tailscale.app/Contents/MacOS/Tailscale".into());
        c.push("/opt/homebrew/bin/tailscale".into());
        c.push("/usr/local/bin/tailscale".into());
    } else if cfg!(windows) {
        for base in [std::env::var("ProgramFiles").ok(), std::env::var("ProgramFiles(x86)").ok()].into_iter().flatten() {
            c.push(std::path::Path::new(&base).join("Tailscale").join("tailscale.exe"));
        }
    } else {
        c.push("/usr/bin/tailscale".into());
        c.push("/usr/local/bin/tailscale".into());
        c.push("/usr/sbin/tailscale".into());
    }
    c.into_iter().find(|p| p.exists())
}

static TS_CACHE: std::sync::Mutex<Option<(std::time::Instant, Tailnet)>> = std::sync::Mutex::new(None);

/// 偵測 Tailscale：先看網卡上有沒有 100.x 的位址，再問 tailscale 程式拿 MagicDNS 名稱。結果記 30 秒
pub fn tailscale() -> Tailnet {
    if let Some((t, v)) = TS_CACHE.lock().unwrap().as_ref() {
        if t.elapsed() < std::time::Duration::from_secs(30) {
            return v.clone();
        }
    }
    let mut out = Tailnet::default();
    out.ip = if_addrs::get_if_addrs().ok().and_then(|v| {
        v.into_iter().find_map(|i| match i.ip() {
            IpAddr::V4(a) if is_tailscale(&IpAddr::V4(a)) => Some(a),
            _ => None,
        })
    });
    if let Some(cli) = tailscale_cli() {
        out.installed = true;
        let mut cmd = Command::new(cli);
        cmd.args(["status", "--json", "--peers=false"]);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // 不跳出命令列視窗
        }
        if let Ok(o) = cmd.output() {
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&o.stdout) {
                let running = v["BackendState"].as_str() == Some("Running");
                if running {
                    out.dns = v["Self"]["DNSName"].as_str().map(|s| s.trim_end_matches('.').to_string()).filter(|s| !s.is_empty());
                    if out.ip.is_none() {
                        out.ip = v["Self"]["TailscaleIPs"].as_array().and_then(|a| a.iter().filter_map(|x| x.as_str()?.parse::<Ipv4Addr>().ok()).next());
                    }
                } else {
                    out.ip = None;
                }
            }
        }
    } else if out.ip.is_some() {
        out.installed = true; // 例如 Mac App Store 版，找不到命令列程式但網卡在
    }
    *TS_CACHE.lock().unwrap() = Some((std::time::Instant::now(), out.clone()));
    out
}

#[cfg(test)]
mod ts_tests {
    use super::*;
    #[test]
    fn wan_ip_reply() {
        use std::io::{Read, Write};
        let ask = |status: &'static str, body: &'static str| {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}/", l.local_addr().unwrap());
            let t = std::thread::spawn(move || {
                let (mut c, _) = l.accept().unwrap();
                let _ = c.read(&mut [0; 2048]);
                let _ = write!(c, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            });
            let r = wan_ip_from(&url);
            t.join().unwrap();
            r
        };
        assert_eq!(ask("200 OK", "203.0.113.7\n"), Ok("203.0.113.7".parse().unwrap()));
        assert!(ask("200 OK", "<html>請先登入</html>").is_err());
        assert!(ask("302 Found", "").is_err());
        assert!(ask("503 Busy", "203.0.113.7").is_err());
    }

    #[test]
    fn tailscale_range() {
        assert!(is_tailscale(&"100.101.2.3".parse().unwrap()));
        assert!(is_tailscale(&"100.64.0.1".parse().unwrap()));
        assert!(!is_tailscale(&"100.128.0.1".parse().unwrap()));
        assert!(!is_tailscale(&"192.168.1.2".parse().unwrap()));
        assert!(is_tailscale(&"fd7a:115c:a1e0::1".parse().unwrap()));
    }
}
