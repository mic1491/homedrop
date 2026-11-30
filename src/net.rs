//! 區網資訊：找出本機 IP、目前 Wi-Fi 名稱、Bonjour/mDNS 廣播（http://名稱.local）。

use std::net::{IpAddr, Ipv4Addr};
use std::process::Command;

fn is_private(ip: &Ipv4Addr) -> bool {
    ip.is_private() && !ip.is_link_local()
}

/// 區網 IPv4，192.168.x 優先（家用 Wi-Fi 最常見）
pub fn lan_ips() -> Vec<Ipv4Addr> {
    let mut v: Vec<(u8, Ipv4Addr)> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter(|i| !i.is_loopback())
        .filter(|i| {
            let n = i.name.to_lowercase();
            // 略過虛擬網卡（Docker、VM、VPN）
            !["docker", "veth", "vmnet", "vbox", "utun", "bridge", "virbr", "vethernet", "llw", "awdl"]
                .iter()
                .any(|p| n.starts_with(p))
        })
        .filter_map(|i| match i.ip() {
            IpAddr::V4(ip) if is_private(&ip) => {
                let o = ip.octets();
                let rank = if o[0] == 192 { 0 } else if o[0] == 10 { 1 } else { 2 };
                Some((rank, ip))
            }
            _ => None,
        })
        .collect();
    v.sort();
    v.dedup_by_key(|x| x.1);
    v.into_iter().map(|x| x.1).collect()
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

/// 啟動 Bonjour 廣播，回傳的 daemon 要保持存活
pub fn start_mdns(name: &str, port: u16) -> Option<mdns_sd::ServiceDaemon> {
    let daemon = mdns_sd::ServiceDaemon::new().ok()?;
    let host = format!("{}.local.", mdns_host(name));
    let ips: Vec<IpAddr> = lan_ips().into_iter().map(IpAddr::V4).collect();
    for (ty, props) in [
        ("_http._tcp.local.", vec![("path", "/")]),
        ("_webdav._tcp.local.", vec![("path", "/dav/")]),
    ] {
        match mdns_sd::ServiceInfo::new(ty, name, &host, &ips[..], port, &props[..]) {
            Ok(info) => {
                if let Err(e) = daemon.register(info.enable_addr_auto()) {
                    eprintln!("mDNS 註冊失敗 {ty}: {e}");
                }
            }
            Err(e) => eprintln!("mDNS 設定錯誤 {ty}: {e}"),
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
