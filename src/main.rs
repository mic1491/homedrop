// Windows 正式版不顯示黑色主控台視窗
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod api;
mod cloud;
mod keychain;
mod auth;
mod autostart;
mod config;
mod dav;
mod desktop;
mod diag;
mod net;
mod ffmpeg;
mod heic;
mod raw;
mod send;
mod smb;
mod state;
mod upload;
mod license;
mod media;
mod photos;
mod puff;
mod request;
mod webbackup;
mod sync;
mod drivebackup;
mod iso;
mod extras;
mod updater;
mod userdata;
mod rotate;
mod tls;
mod monitor;
mod trash;
mod zip;
mod awake;
#[cfg(any(target_os = "macos", windows))]
mod gui;
#[cfg(any(target_os = "macos", windows))]
mod gui_puff;

use axum::Router;
use axum::extract::Request;
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::Duration;

const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const DEVELOPER: &str = "matt";

struct Args {
    background: bool,
    /// 不開視窗，只跑伺服器（給沒有桌面的環境用）
    headless: bool,
    /// 內部使用：只開視窗（由主行程啟動）
    window: bool,
    /// 內部使用：桌面小雲朵（由主行程啟動）
    puff: bool,
    port: Option<u16>,
}

fn parse_args() -> Args {
    let mut a = Args { background: false, headless: cfg!(not(any(target_os = "macos", windows))), window: false, puff: false, port: None };
    let mut it = std::env::args().skip(1);
    while let Some(x) = it.next() {
        match x.as_str() {
            "--background" | "-b" => a.background = true,
            "--headless" => a.headless = true,
            "--window" => a.window = true,
            "--puff" => a.puff = true,
            "--port" | "-p" => a.port = it.next().and_then(|p| p.parse().ok()),
            "--version" | "-V" => {
                println!("HomeDrop {VERSION}（開發者：{DEVELOPER}）");
                std::process::exit(0);
            }
            "--help" | "-h" => {
                println!(
                    "HomeDrop {VERSION} — 區網檔案分享（開發者：{DEVELOPER}）\n\n\
                     用法：homedrop [--background] [--port 8090]\n\n\
                     --background  啟動時不開視窗，只在選單列 / 系統匣顯示圖示（開機啟動用）\n\
                     --headless    不使用視窗與圖示，只跑伺服器\n\
                     --port N      指定連接埠\n\n\
                     設定檔：{}",
                    config::config_path().display()
                );
                std::process::exit(0);
            }
            // macOS 從 Finder 開 .app 時會帶 -psn_xxx
            s if s.starts_with("-psn") => {}
            other => diag::warn(format!("忽略未知參數：{other}")),
        }
    }
    a
}

/// 連接埠被占用時，看看是不是 HomeDrop 自己已在執行
fn already_running(port: u16) -> bool {
    let Ok(mut s) = TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], port)), Duration::from_secs(1))
    else {
        return false;
    };
    let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = s.write_all(b"GET /api/ping HTTP/1.0\r\nHost: localhost\r\n\r\n");
    let mut buf = String::new();
    let _ = s.read_to_string(&mut buf);
    buf.contains("homedrop")
}

/// 防 CSRF：會改變資料的 API 必須帶自訂標頭（跨站網頁無法偷帶）
async fn csrf(req: Request, next: Next) -> Response {
    let safe = matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS)
        || req.uri().path().ends_with("/backup")
        // 同步 API 用 Bearer 金鑰，不靠 cookie，跨站網頁偷不到
        || ((req.uri().path().starts_with("/api/sync/") || req.uri().path().starts_with("/sync/")) && req.headers().get(header::AUTHORIZATION).is_some());
    if !safe && req.headers().get("x-hd").is_none() {
        return (StatusCode::FORBIDDEN, "missing x-hd header").into_response();
    }
    next.run(req).await
}

macro_rules! asset {
    ($file:literal, $mime:literal) => {
        get(|| async {
            (
                [(header::CONTENT_TYPE, $mime), (header::CACHE_CONTROL, "no-cache")],
                include_bytes!(concat!("../web/", $file)).as_slice(),
            )
        })
    };
}

async fn root(st: axum::extract::State<Arc<state::AppState>>, who: api::Who, req: Request) -> Response {
    match *req.method() {
        Method::GET | Method::HEAD => {
            let mut r = (
                [(header::CONTENT_TYPE, "text/html; charset=utf-8"), (header::CACHE_CONTROL, "no-cache")],
                include_str!("../web/localized/index.html"),
            )
                .into_response();
            r.headers_mut().insert("X-Frame-Options", HeaderValue::from_static("DENY"));
            r
        }
        _ => dav::root_probe(st, who, req).await,
    }
}

fn router(st: Arc<state::AppState>) -> Router {
    let api = Router::new()
        .route("/me", get(api::me))
        .route("/login", post(api::login))
        .route("/logout", post(api::logout))
        .route("/shares", get(api::shares))
        .route("/list", get(api::list))
        .route("/search", get(extras::search))
        .route("/rotate", post(rotate::rotate))
        .route("/me/prefs", get(userdata::get))
        .route("/me/fav", post(userdata::fav))
        .route("/me/recent", post(userdata::recent))
        .route("/me/recent/clear", post(userdata::recent_clear))
        .route("/update", get(extras::update))
        .route("/update/install", post(updater::api_install))
        .route("/admin/storage", get(extras::storage))
        .route("/admin/home", get(extras::home_summary))
        .route("/admin/photo-duplicates", get(extras::photo_duplicates))
        .route("/upload", get(upload::status).put(upload::put))
        .route("/upload-batch", axum::routing::put(upload::batch))
        .route("/zip", post(zip::create))
        // POST：{name} 是 save（存到下載）或 drive（上傳 Google Drive）
        .route("/zip/{token}/{name}", get(zip::download).post(send::start))
        .route("/send/{id}", get(send::status))
        .route("/send/{id}/cancel", post(send::cancel))
        .route("/send/{id}/reveal", post(send::reveal))
        .route("/mkdir", post(api::mkdir))
        .route("/delete", post(api::delete))
        .route("/rename", post(api::rename))
        .route("/info", get(api::info))
        .route("/qr", get(api::qr))
        .route("/windows-webdav.reg", get(api::windows_reg))
        .route("/reveal", post(api::reveal))
        .route("/iso/open", post(iso::open))
        .route("/iso/eject", post(iso::eject))
        .route("/airdrop", post(api::airdrop))
        .route("/admin", get(api::admin_get))
        .route("/admin/user", post(api::admin_user))
        .route("/admin/user/delete", post(api::admin_user_delete))
        .route("/admin/share", post(api::admin_share))
        .route("/admin/share/delete", post(api::admin_share_delete))
        .route("/admin/settings", post(api::admin_settings))
        .route("/admin/autostart", post(api::admin_autostart))
        .route("/admin/pick-folder", post(api::pick_folder))
        .route("/admin/dirs", get(api::browse_dirs))
        .route("/ping", get(|| async { "homedrop" }))
        .route("/show-window", post(api::show_window))
        .route("/quit", post(api::quit))
        .route("/admin/devices", get(api::admin_devices))
        .route("/admin/block", post(api::admin_block))
        .route("/admin/logout-user", post(api::admin_logout_user))
        .route("/admin/activity", get(api::admin_activity))
        .route("/admin/trash", get(api::admin_trash))
        .route("/admin/trash/restore", post(api::admin_trash_restore))
        .route("/admin/trash/purge", post(api::admin_trash_purge))
        .route("/admin/diag", get(api::admin_diag))
        .route("/admin/ffmpeg", get(api::admin_ffmpeg))
        .route("/admin/wan-ip", post(api::admin_wan_ip))
        .route("/admin/smb", get(smb::status).post(smb::set))
        .route("/admin/smb/settings", post(smb::mac_settings))
        .route("/admin/puff", get(puff::get).post(puff::set))
        .route("/admin/puff/copy", post(puff::copy))
        .route("/admin/puff/job/{id}", get(puff::status).post(puff::cancel))
        .route("/admin/puff/reveal/{id}", post(puff::reveal))
        .route("/photos", get(photos::timeline))
        .route("/photos/location", get(photos::location))
        .route("/photos/map", get(photos::locations))
        .route("/links", get(photos::link_list).post(photos::link_create))
        .route("/links/delete", post(photos::link_delete))
        .route("/links/update", post(photos::link_update))
        .route("/s/{token}/unlock", post(photos::public_unlock))
        .route("/admin/license", get(api::license_get).post(api::license_set))
        .route("/admin/license/remove", post(api::license_remove))
        .route("/s/{token}", get(photos::public_info))
        .route("/r/{token}", get(request::info))
        .route("/r/{token}/upload", get(request::status).put(request::put))
        .route("/backup", axum::routing::put(photos::backup_put))
        .route("/backup/check", get(photos::backup_check))
        .route("/webbackup", get(webbackup::status).put(webbackup::put))
        .route("/webbackup/info", get(webbackup::info))
        .route("/nearby", get(sync::nearby))
        .route("/admin/sync", get(sync::admin_get))
        .route("/admin/sync/key", post(sync::admin_key))
        .route("/admin/sync/key/delete", post(sync::admin_key_delete))
        .route("/admin/sync/job", post(sync::admin_job))
        .route("/admin/sync/job/act", post(sync::admin_job_act))
        .route("/admin/cloud", get(cloud::status))
        .route("/admin/cloud/connect", post(cloud::connect))
        .route("/admin/cloud/disconnect", post(cloud::disconnect))
        .route("/admin/cloud/mount", post(cloud::pick_mount))
        .route("/admin/cloud/unmount", post(cloud::unmount))
        .route("/admin/cloud/list", get(cloud::list))
        .route("/admin/cloud/search", get(cloud::search))
        .route("/admin/cloud/download", get(cloud::download))
        .route("/admin/cloud/preview", get(cloud::preview))
        .route("/admin/cloud/backup", get(cloud::backup_status).post(cloud::backup_start))
        .route("/admin/cloud/backup/stop", post(cloud::backup_stop))
        .route("/admin/cloud/upload", axum::routing::put(cloud::upload))
        .route("/admin/cloud/mkdir", post(cloud::mkdir))
        .route("/admin/drives", get(drivebackup::admin_get))
        .route("/admin/drives/job", post(drivebackup::admin_job))
        .route("/admin/drives/act", post(drivebackup::admin_act))
        .route("/sync/hello", get(sync::api_hello))
        .route("/sync/manifest", get(sync::api_manifest))
        .route("/sync/file", get(sync::api_get).put(sync::api_put))
        .route("/sync/file/status", get(sync::api_status))
        .route("/sync/delete", post(sync::api_delete))
        .route("/sync/mkdir", post(sync::api_mkdir))
        .route("/admin/backup", get(photos::admin_backup_get).post(photos::admin_backup_set))
        .route("/admin/backup/device", post(photos::admin_backup_device))
        .route("/admin/backup/device/delete", post(photos::admin_backup_device_delete))
        .route("/admin/https", post(api::admin_https))
        .route("/admin/https/trust-local", post(api::admin_https_trust_local))
        .route("/ca-info", get(api::ca_info))
        .route("/admin/diag/file", get(api::admin_diag_file))
        .route("/admin/diag/clear", post(api::admin_diag_clear))
        .route("/admin/diag/reveal", post(api::admin_diag_reveal))
        .layer(middleware::from_fn(csrf));

    Router::new()
        .route("/", any(root))
        .route("/puff", asset!("localized/puff.html", "text/html; charset=utf-8"))
        .route("/app.js", asset!("localized/app.js", "text/javascript; charset=utf-8"))
        .route("/i18n.js", asset!("localized/i18n.js", "text/javascript; charset=utf-8"))
        .route("/app.css", asset!("app.css", "text/css; charset=utf-8"))
        .route("/icon.svg", asset!("icon.svg", "image/svg+xml"))
        .route("/icon-180.png", asset!("icon-180.png", "image/png"))
        .route("/manifest.json", asset!("manifest.json", "application/manifest+json"))
        .route("/f/{*path}", get(api::download))
        .route("/t/{*path}", get(photos::thumb))
        .route("/s/{token}", asset!("localized/share.html", "text/html; charset=utf-8"))
        .route("/r/{token}", asset!("localized/request.html", "text/html; charset=utf-8"))
        .route("/s/{token}/zip", post(photos::public_zip))
        .route("/s/{token}/{kind}/{*rest}", get(photos::public_file))
        .route("/ca", asset!("localized/ca.html", "text/html; charset=utf-8"))
        .route("/ca/{name}", get(api::ca_file))
        .route("/dav", any(dav::handle))
        .route("/dav/", any(dav::handle))
        .route("/dav/{*rest}", any(dav::handle))
        .nest("/api", api)
        .layer(middleware::from_fn_with_state(st.clone(), monitor::track))
        .layer(middleware::from_fn_with_state(st.clone(), api::https_policy))
        .layer(compression())
        .with_state(st)
}

/// 只壓縮文字類回應（網頁、JSON 清單、文字檔、WebDAV XML）。
/// 照片影片本來就壓縮過；206 分段回應（影片拖時間軸、續傳下載）也不壓。
fn compression() -> tower_http::compression::CompressionLayer<impl tower_http::compression::Predicate> {
    use tower_http::compression::predicate::{Predicate, SizeAbove};
    let textual = |status: StatusCode, _: axum::http::Version, h: &axum::http::HeaderMap, _: &axum::http::Extensions| {
        if status != StatusCode::OK && status != StatusCode::MULTI_STATUS {
            return false;
        }
        let ct = h.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("");
        ct.starts_with("text/")
            || ct.contains("json")
            || ct.contains("xml")
            || ct.contains("javascript")
            || ct.starts_with("image/svg")
            || ct.starts_with("image/bmp")
            || ct.starts_with("audio/wav")
            || ct.starts_with("audio/x-wav")
    };
    tower_http::compression::CompressionLayer::new()
        .quality(tower_http::CompressionLevel::Fastest)
        .compress_when(SizeAbove::new(1024).and(textual))
}

/// macOS 從 Finder 開啟的 App 預設只能同時開 256 個檔案 / 連線，
/// 幾十台裝置同時連線就會用完（實測 100 台時出現 Too many open files），啟動時調高
#[cfg(unix)]
fn raise_fd_limit() {
    unsafe {
        let mut r = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
        if libc::getrlimit(libc::RLIMIT_NOFILE, &mut r) == 0 {
            // macOS 的單一行程上限是 OPEN_MAX（10240），超過會設定失敗
            let want: libc::rlim_t = 10240;
            let target = if r.rlim_max == libc::RLIM_INFINITY { want } else { want.min(r.rlim_max) };
            if r.rlim_cur < target {
                r.rlim_cur = target;
                let _ = libc::setrlimit(libc::RLIMIT_NOFILE, &r);
            }
        }
    }
}

/// 開發者用：產生簽章金鑰、發 Pro 授權碼
fn license_cli() {
    let a: Vec<String> = std::env::args().collect();
    let arg = |k: &str| a.iter().position(|x| x == k).and_then(|i| a.get(i + 1)).cloned();
    let r = match a.get(1).map(String::as_str) {
        Some("license-keygen") => license::cli_keygen(a.get(2).map(String::as_str).unwrap_or(".")),
        Some("license-issue") => match (arg("--key"), arg("--email")) {
            (Some(k), Some(e)) => license::cli_issue(&k, &e, arg("--days").and_then(|d| d.parse().ok())).map(|code| println!("{code}")),
            _ => Err("用法：homedrop license-issue --key 私鑰檔 --email 信箱 [--days 天數]".into()),
        },
        Some("update-watch") => {
            updater::watch(a.get(2).map(String::as_str).unwrap_or(""));
            Ok(())
        }
        Some("update-keygen") => updater::cli_keygen(a.get(2).map(String::as_str).unwrap_or(".")),
        Some("update-sign") => match (arg("--key"), arg("--version"), arg("--out")) {
            (Some(k), Some(v), Some(o)) => {
                let files: Vec<_> = ["macos", "windows"].into_iter().filter_map(|p| Some((p, arg(&format!("--{p}"))?))).collect();
                updater::cli_sign(&k, &v, &files, &o)
            }
            _ => Err("用法：homedrop update-sign --key 私鑰檔 --version 版本 [--macos zip] [--windows exe] --out homedrop-update.json".into()),
        },
        Some("smb-apply") => std::process::exit(a.get(2).map_or(40, |d| smb::cli_apply(d))),
        Some("license-check") => match a.get(2) {
            Some(k) => license::verify(k).map(|c| println!("有效：{c:?}")),
            None => Err("用法：homedrop license-check 授權碼".into()),
        },
        _ => return,
    };
    if let Err(e) = r {
        eprintln!("{e}");
        std::process::exit(1);
    }
    std::process::exit(0);
}

fn main() {
    license_cli();
    diag::install_panic_hook();
    #[cfg(unix)]
    raise_fd_limit();
    let args = parse_args();
    #[cfg(any(target_os = "macos", windows))]
    if args.window || args.puff {
        let port = args.port.unwrap_or_else(|| config::Config::load_or_create().map(|c| c.port).unwrap_or(8090));
        if args.puff {
            crate::gui_puff::run(port);
        }
        gui::run_window(port);
    }
    let mut cfg = match config::Config::load_or_create() {
        Ok(c) => c,
        Err(e) => {
            diag::error(format!("無法讀取設定：{e}"));
            std::process::exit(1);
        }
    };
    if let Some(p) = args.port {
        cfg.port = p;
    }
    let port = cfg.port;
    let name = cfg.name.clone();

    // 先在主執行緒綁定連接埠：被占用時看看是不是 HomeDrop 自己
    let listener = match std::net::TcpListener::bind(SocketAddr::from(([0, 0, 0, 0], port))) {
        Ok(l) => l,
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
            // 使用者打開較新的版本，但舊版還在背景：請舊版結束，由新版接手
            if let Some(l) = (!args.background).then(|| take_over(port)).flatten() {
                l
            } else if already_running(port) {
                println!("HomeDrop 已在執行中");
                if !args.background && !show_existing_window(port) {
                    desktop::open_url(&format!("http://localhost:{port}"));
                }
                std::process::exit(0); // 正常結束：LaunchAgent 不會重啟
            } else {
                diag::error(format!("連接埠 {port} 被其他程式占用，請用 --port 換一個"));
                std::process::exit(2);
            }
        }
        Err(e) => {
            diag::error(format!("無法啟動伺服器：{e}"));
            std::process::exit(2);
        }
    };
    let _ = listener.set_nonblocking(true);
    updater::mark_starting();

    let st = Arc::new(state::AppState::new(cfg));
    license::auto_activate(&st);
    diag::startup_banner(port);

    println!("HomeDrop {VERSION}（開發者：{DEVELOPER}）已啟動");
    println!("  本機：   http://localhost:{port}");
    for ip in net::lan_ips() {
        println!("  區網：   http://{ip}:{port}");
    }
    println!("  Bonjour：http://{}.local:{port}", net::mdns_host(&name));
    println!("  WebDAV： http://<IP>:{port}/dav");

    // 伺服器跑在背景執行緒；主執行緒留給視窗與選單列（macOS 規定 UI 必須在主執行緒）
    let server_st = st.clone();
    let server = std::thread::Builder::new()
        .name("server".into())
        .spawn(move || run_server(listener, server_st, &name, port))
        .expect("無法建立伺服器執行緒");

    #[cfg(any(target_os = "macos", windows))]
    if !args.headless {
        gui::run(st, port, args.background); // 不會返回
    }

    if !args.background {
        desktop::open_url(&format!("http://localhost:{port}"));
    }
    let _ = server.join();
}

fn run_server(listener: std::net::TcpListener, st: Arc<state::AppState>, name: &str, port: u16) {
    // 少量執行緒 = 少量記憶體；檔案 I/O 走 blocking pool，用完會回收
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(16)
        .thread_keep_alive(Duration::from_secs(10))
        .enable_all()
        .build()
        .expect("tokio");
    rt.block_on(async move {
        let listener = tokio::net::TcpListener::from_std(listener).expect("listener");
        let sid = net::server_id(&st.cfg.read().unwrap().secret);
        let _mdns = net::start_mdns(name, port, &sid);
        tokio::task::spawn_blocking(iso::cleanup_stale);
        upload::spawn_cleanup(st.clone());
        license::spawn_online_refresh(st.clone());
        api::spawn_trash_cleanup(st.clone());
        tokio::task::spawn_blocking(media::cleanup_thumbs);
        st.monitor.load_recent();
        awake::spawn(st.clone());
        sync::spawn(st.clone());
        drivebackup::spawn(st.clone());
        cloud::spawn_restore(st.clone());
        cloud::spawn_backup(st.clone());
        extras::spawn_update_check(st.clone());
        extras::spawn_space_watch(st.clone());
        let router = router(st.clone());
        let _ = st.app.set(router.clone());
        if st.cfg.read().unwrap().https {
            if let Err(e) = api::set_https(&st, true) {
                diag::error(format!("HTTPS 無法啟動：{e}"));
            }
        }
        updater::mark_ready();
        let app = router.into_make_service_with_connect_info::<SocketAddr>();
        let server = axum::serve(listener, app).with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        });
        if let Err(e) = server.await {
            diag::error(format!("伺服器錯誤：{e}"));
            std::process::exit(1);
        }
        diag::info("伺服器正常結束");
        iso::eject_all();
        std::process::exit(0);
    });
}

/// 對本機已在執行的 HomeDrop 送一個簡單請求，拿回整段回應
fn local_request(port: u16, method: &str, path: &str) -> Option<String> {
    let mut s = TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], port)), Duration::from_secs(1)).ok()?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(3)));
    s.write_all(format!("{method} {path} HTTP/1.0\r\nHost: localhost\r\nx-hd: 1\r\nContent-Length: 0\r\n\r\n").as_bytes()).ok()?;
    let mut buf = Vec::new();
    let _ = s.read_to_end(&mut buf);
    Some(String::from_utf8_lossy(&buf).into_owned())
}

/// 執行中的是舊版就請它結束，並接手連接埠。不是舊版、或舊版不肯結束就回傳 None
fn take_over(port: u16) -> Option<std::net::TcpListener> {
    if !already_running(port) {
        return None;
    }
    let me = local_request(port, "GET", "/api/me")?;
    let old = me.split("\"version\":\"").nth(1)?.split('"').next()?.to_string();
    if !updater::is_newer(VERSION, &old) || !local_request(port, "POST", "/api/quit")?.contains("\"ok\":true") {
        return None;
    }
    // 舊版要先退出 ISO 才會結束，最多等 15 秒
    for _ in 0..75 {
        std::thread::sleep(Duration::from_millis(200));
        if let Ok(l) = std::net::TcpListener::bind(SocketAddr::from(([0, 0, 0, 0], port))) {
            diag::info(format!("已結束執行中的舊版 {old}，由 {VERSION} 接手"));
            // 開機啟動原本指向舊版的位置，一起換成新版（測試用設定資料夾不動真正的開機設定）
            if std::env::var_os("HOMEDROP_HOME").is_none() && autostart::is_enabled() {
                let _ = autostart::set(true);
            }
            return Some(l);
        }
    }
    None
}

/// 請已在執行的 HomeDrop 把視窗叫到最前面
fn show_existing_window(port: u16) -> bool {
    let Ok(mut s) = TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], port)), Duration::from_secs(1))
    else {
        return false;
    };
    let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = s.write_all(
        b"POST /api/show-window HTTP/1.0\r\nHost: localhost\r\nx-hd: 1\r\nContent-Length: 0\r\n\r\n",
    );
    let mut buf = String::new();
    let _ = s.read_to_string(&mut buf);
    buf.contains("\"shown\":true")
}
