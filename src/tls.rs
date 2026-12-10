//! HTTPS（可選開啟）。
//!
//! 區網 IP 拿不到大家都信任的正式憑證，所以每個 HomeDrop 自己當一個小小的「憑證機構」(CA)：
//! - CA 只產生一次，存在設定資料夾；各裝置安裝一次信任後就不會再有警告
//! - CA 有「名稱限制」：只能替家用網段（10.x、172.16–31.x、192.168.x、127.x）與 .local / localhost 簽憑證，
//!   就算 CA 外洩，也無法拿來冒充銀行或任何網站
//! - 網站憑證每次啟動都重新簽，IP 變了或快到期（397 天）會自動換新，不用重開

use crate::state::AppState;
use axum::Router;
use axum::extract::ConnectInfo;
use rcgen::{
    BasicConstraints, CertificateParams, CidrSubnet, DistinguishedName, DnType, ExtendedKeyUsagePurpose,
    GeneralSubtree, IsCa, Issuer, KeyPair, KeyUsagePurpose, NameConstraints, SanType,
};
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

/// 標記這個請求是從 HTTPS 進來的
#[derive(Clone, Copy)]
pub struct Tls;

fn dir() -> PathBuf {
    crate::config::config_dir().join("ca")
}
pub fn ca_pem_path() -> PathBuf {
    dir().join("HomeDrop-CA.crt")
}
fn ca_key_path() -> PathBuf {
    dir().join("ca-key.pem")
}

/// CA 的參數：每次都用同一組，才能用同一把金鑰重建「簽發者」
fn ca_params(label: &str) -> CertificateParams {
    let mut p = CertificateParams::default();
    let mut dn = DistinguishedName::new();
    dn.push(DnType::OrganizationName, "HomeDrop");
    dn.push(DnType::CommonName, format!("HomeDrop 本機憑證 {label}"));
    p.distinguished_name = dn;
    p.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    p.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign, KeyUsagePurpose::DigitalSignature];
    p.not_before = rcgen::date_time_ymd(2024, 1, 1);
    p.not_after = rcgen::date_time_ymd(2044, 1, 1);
    p.name_constraints = Some(NameConstraints {
        permitted_subtrees: vec![
            GeneralSubtree::DnsName("local".into()),
            GeneralSubtree::DnsName("localhost".into()),
            GeneralSubtree::IpAddress(CidrSubnet::from_v4_prefix([10, 0, 0, 0], 8)),
            GeneralSubtree::IpAddress(CidrSubnet::from_v4_prefix([172, 16, 0, 0], 12)),
            GeneralSubtree::IpAddress(CidrSubnet::from_v4_prefix([192, 168, 0, 0], 16)),
            GeneralSubtree::IpAddress(CidrSubnet::from_v4_prefix([127, 0, 0, 0], 8)),
        ],
        excluded_subtrees: vec![],
    });
    p
}

pub struct Ca {
    key: KeyPair,
    label: String,
    pub pem: String,
}

/// 讀取或第一次建立 CA
pub fn load_or_create_ca() -> std::io::Result<Ca> {
    let label_path = dir().join("label.txt");
    if let (Ok(k), Ok(pem), Ok(label)) = (
        std::fs::read_to_string(ca_key_path()),
        std::fs::read_to_string(ca_pem_path()),
        std::fs::read_to_string(&label_path),
    ) {
        if let Ok(key) = KeyPair::from_pem(&k) {
            return Ok(Ca { key, label: label.trim().into(), pem });
        }
    }
    std::fs::create_dir_all(dir())?;
    let key = KeyPair::generate().map_err(std::io::Error::other)?;
    // 每個安裝都不一樣，避免不同電腦的 HomeDrop 混淆
    let label = crate::config::random_hex(3).to_uppercase();
    let cert = ca_params(&label).self_signed(&key).map_err(std::io::Error::other)?;
    let pem = cert.pem();
    write_private(&ca_key_path(), key.serialize_pem().as_bytes())?;
    std::fs::write(ca_pem_path(), &pem)?;
    std::fs::write(&label_path, &label)?;
    crate::diag::info(format!("已建立本機憑證機構 {label}"));
    Ok(Ca { key, label, pem })
}

fn write_private(p: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    std::fs::write(p, data)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

impl Ca {
    pub fn der(&self) -> Vec<u8> {
        let b64: String = self.pem.lines().filter(|l| !l.starts_with("-----")).collect();
        base64::Engine::decode(&base64::engine::general_purpose::STANDARD, b64).unwrap_or_default()
    }

    /// 替目前的 IP 與 .local 名稱簽一張網站憑證
    fn issue(&self, ips: &[IpAddr], names: &[String]) -> Result<CertifiedKey, String> {
        let mut p = CertificateParams::default();
        let mut dn = DistinguishedName::new();
        dn.push(DnType::CommonName, names.first().cloned().unwrap_or_else(|| "localhost".into()));
        p.distinguished_name = dn;
        p.subject_alt_names = names
            .iter()
            .filter_map(|n| n.clone().try_into().ok().map(SanType::DnsName))
            .chain(ips.iter().map(|ip| SanType::IpAddress(*ip)))
            .collect();
        let now = time::OffsetDateTime::now_utc();
        p.not_before = now - time::Duration::days(1);
        // Apple 規定網站憑證最長 398 天
        p.not_after = now + time::Duration::days(397);
        p.key_usages = vec![KeyUsagePurpose::DigitalSignature, KeyUsagePurpose::KeyEncipherment];
        p.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        let key = KeyPair::generate().map_err(|e| e.to_string())?;
        let issuer = Issuer::new(ca_params(&self.label), &self.key);
        let cert = p.signed_by(&key, &issuer).map_err(|e| e.to_string())?;
        let chain = vec![cert.der().clone()];
        let pk = rustls::pki_types::PrivateKeyDer::try_from(key.serialize_der()).map_err(|e| e.to_string())?;
        let signer = rustls::crypto::ring::sign::any_supported_type(&pk).map_err(|e| e.to_string())?;
        Ok(CertifiedKey::new(chain, signer))
    }
}

/// 可以在執行中換憑證（IP 變了不用重開）
#[derive(Debug)]
struct Resolver(RwLock<Option<Arc<CertifiedKey>>>);

impl ResolvesServerCert for Resolver {
    fn resolve(&self, _hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        self.0.read().unwrap().clone()
    }
}

/// 憑證要涵蓋的位址：所有區網 IP、名稱.local、localhost
fn wanted(st: &AppState) -> (Vec<IpAddr>, Vec<String>) {
    let mut ips: Vec<IpAddr> = crate::net::lan_ips().into_iter().map(IpAddr::V4).collect();
    ips.push(IpAddr::from([127, 0, 0, 1]));
    let host = crate::net::mdns_host(&st.cfg.read().unwrap().name);
    (ips, vec![format!("{host}.local"), "localhost".into()])
}

/// HTTPS 伺服器：開著時這個 handle 存在 AppState，關掉 = abort
pub fn spawn(st: Arc<AppState>, app: Router, port: u16) -> Result<tokio::task::JoinHandle<()>, String> {
    let ca = Arc::new(load_or_create_ca().map_err(|e| format!("無法建立憑證機構：{e}"))?);
    let resolver = Arc::new(Resolver(RwLock::new(None)));
    let (ips, names) = wanted(&st);
    let ck = ca.issue(&ips, &names)?;
    *resolver.0.write().unwrap() = Some(Arc::new(ck));
    #[allow(deprecated)]
    let mut cfg = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .with_no_client_auth()
        .with_cert_resolver(resolver.clone());
    cfg.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(cfg));

    let std_listener = std::net::TcpListener::bind(SocketAddr::from(([0, 0, 0, 0], port)))
        .map_err(|e| format!("HTTPS 連接埠 {port} 無法使用：{e}"))?;
    std_listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    crate::diag::info(format!("HTTPS 已啟動，連接埠 {port}，憑證涵蓋 {}", fmt_names(&ips, &names)));

    let last: Arc<Mutex<(Vec<IpAddr>, Vec<String>, std::time::Instant)>> =
        Arc::new(Mutex::new((ips, names, std::time::Instant::now())));

    Ok(tokio::spawn(async move {
        let listener = match tokio::net::TcpListener::from_std(std_listener) {
            Ok(l) => l,
            Err(e) => {
                crate::diag::error(format!("HTTPS 無法啟動：{e}"));
                return;
            }
        };
        // 每 5 分鐘檢查：IP 變了或憑證用了 300 天就換新
        {
            let (st, ca, resolver, last) = (st.clone(), ca.clone(), resolver.clone(), last.clone());
            tokio::spawn(async move {
                loop {
                    tokio::time::sleep(Duration::from_secs(300)).await;
                    let (ips, names) = wanted(&st);
                    let need = {
                        let l = last.lock().unwrap();
                        l.0 != ips || l.1 != names || l.2.elapsed() > Duration::from_secs(300 * 86400)
                    };
                    if need {
                        match ca.issue(&ips, &names) {
                            Ok(ck) => {
                                *resolver.0.write().unwrap() = Some(Arc::new(ck));
                                crate::diag::info(format!("已更新 HTTPS 憑證：{}", fmt_names(&ips, &names)));
                                *last.lock().unwrap() = (ips, names, std::time::Instant::now());
                            }
                            Err(e) => crate::diag::error(format!("更新 HTTPS 憑證失敗：{e}")),
                        }
                    }
                }
            });
        }
        loop {
            let (tcp, peer) = match listener.accept().await {
                Ok(x) => x,
                Err(e) => {
                    crate::diag::warn(format!("HTTPS 接受連線失敗：{e}"));
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    continue;
                }
            };
            let (acceptor, app) = (acceptor.clone(), app.clone());
            tokio::spawn(async move {
                // 握手失敗通常是裝置還沒信任憑證，屬於正常狀況，不記錯誤
                let Ok(Ok(tls)) = tokio::time::timeout(Duration::from_secs(15), acceptor.accept(tcp)).await else {
                    return;
                };
                let svc = tower::ServiceExt::map_request(app, move |mut req: axum::http::Request<hyper::body::Incoming>| {
                    req.extensions_mut().insert(ConnectInfo(peer));
                    req.extensions_mut().insert(Tls);
                    req
                });
                let svc = hyper_util::service::TowerToHyperService::new(svc);
                let _ = hyper_util::server::conn::auto::Builder::new(hyper_util::rt::TokioExecutor::new())
                    .serve_connection_with_upgrades(hyper_util::rt::TokioIo::new(tls), svc)
                    .await;
            });
        }
    }))
}

fn fmt_names(ips: &[IpAddr], names: &[String]) -> String {
    ips.iter().map(|i| i.to_string()).chain(names.iter().cloned()).collect::<Vec<_>>().join("、")
}

/// iPhone / iPad 用的描述檔（點下載後到「設定」安裝）
pub fn mobileconfig(ca: &Ca) -> String {
    let b64 = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, ca.der());
    let uuid1 = uuidish(&ca.label, 1);
    let uuid2 = uuidish(&ca.label, 2);
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>PayloadContent</key>
  <array>
    <dict>
      <key>PayloadCertificateFileName</key><string>HomeDrop-CA.cer</string>
      <key>PayloadContent</key><data>{b64}</data>
      <key>PayloadDescription</key><string>讓這台裝置信任 HomeDrop 的安全連線（只能用於家用網路位址）</string>
      <key>PayloadDisplayName</key><string>HomeDrop 本機憑證 {label}</string>
      <key>PayloadIdentifier</key><string>com.homedrop.ca.{label}.cert</string>
      <key>PayloadType</key><string>com.apple.security.root</string>
      <key>PayloadUUID</key><string>{uuid1}</string>
      <key>PayloadVersion</key><integer>1</integer>
    </dict>
  </array>
  <key>PayloadDisplayName</key><string>HomeDrop 安全連線</string>
  <key>PayloadIdentifier</key><string>com.homedrop.ca.{label}</string>
  <key>PayloadOrganization</key><string>HomeDrop</string>
  <key>PayloadRemovalDisallowed</key><false/>
  <key>PayloadType</key><string>Configuration</string>
  <key>PayloadUUID</key><string>{uuid2}</string>
  <key>PayloadVersion</key><integer>1</integer>
</dict>
</plist>
"#,
        label = ca.label
    )
}

fn uuidish(label: &str, n: u8) -> String {
    use sha2::Digest;
    let h = hex::encode(sha2::Sha256::digest(format!("homedrop-{label}-{n}")));
    format!("{}-{}-4{}-a{}-{}", &h[0..8], &h[8..12], &h[13..16], &h[17..20], &h[20..32]).to_uppercase()
}

/// 讓「這台電腦」信任 CA（會跳出系統的密碼 / 確認視窗）
pub fn trust_on_this_computer() -> Result<(), String> {
    let pem = ca_pem_path();
    let out = if cfg!(target_os = "macos") {
        let kc = dirs::home_dir().unwrap_or_default().join("Library/Keychains/login.keychain-db");
        std::process::Command::new("/usr/bin/security")
            .args(["add-trusted-cert", "-r", "trustRoot", "-p", "ssl", "-k"])
            .arg(&kc)
            .arg(&pem)
            .output()
    } else if cfg!(windows) {
        let mut c = std::process::Command::new("certutil");
        c.args(["-user", "-addstore", "Root"]).arg(&pem);
        crate::desktop::no_window(&mut c);
        c.output()
    } else {
        return Err("這個系統請手動安裝憑證".into());
    }
    .map_err(|e| e.to_string())?;
    if out.status.success() {
        crate::diag::info("已在這台電腦信任 HomeDrop 憑證");
        Ok(())
    } else {
        let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
        crate::diag::warn(format!("信任憑證失敗：{msg}"));
        Err(if msg.is_empty() { "已取消或失敗".into() } else { msg })
    }
}
