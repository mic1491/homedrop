//! 桌面視窗＋選單列（macOS）/ 系統匣（Windows）圖示。
//!
//! - 雙擊 App：開一個 HomeDrop 視窗（內容就是同一套網頁介面，用系統內建的 WebKit / WebView2 顯示）
//! - 關閉視窗：視窗和網頁元件整個釋放，記憶體回到幾 MB；伺服器繼續在背景跑
//! - 選單列 / 系統匣：狀態、網址、打開視窗、結束
//! - 系統沒有 WebView2（極少數舊版 Windows 10）時，自動改用瀏覽器開控制頁

use crate::desktop;
use crate::state::AppState;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use tao::dpi::LogicalSize;
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopWindowTarget};
use tao::window::WindowBuilder;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use wry::{NewWindowResponse, WebView, WebViewBuilder};

#[cfg(target_os = "macos")]
use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};

enum UserEvent {
    Show,
    Puff,
    Menu(MenuEvent),
    Tray(TrayIconEvent),
}

struct Items {
    status: MenuItem,
    url: MenuItem,
    open: MenuItem,
    copy: MenuItem,
    browser: MenuItem,
    puff: CheckMenuItem,
    quit: MenuItem,
    /// 有新版本時才會變成可以點
    update: MenuItem,
}

pub const NO_WEBVIEW_EXIT: i32 = 3;

struct App {
    st: Arc<AppState>,
    port: u16,
    /// 視窗子行程
    child: Option<std::process::Child>,
    /// 小雲朵子行程，和連續意外結束的次數
    puff: Option<std::process::Child>,
    puff_fails: u32,
    puff_since: std::time::Instant,
    ticks: u32,
    last_ip: Option<std::net::Ipv4Addr>,
    tray: Option<TrayIcon>,
    items: Option<Items>,
    /// 建立網頁元件失敗過（沒有 WebView2）：之後一律用瀏覽器
    no_webview: bool,
}

fn decode_png(bytes: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes)).read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    buf.truncate(info.buffer_size());
    (info.color_type == png::ColorType::Rgba).then_some((buf, info.width, info.height))
}

fn tray_icon() -> Option<tray_icon::Icon> {
    // macOS 選單列用單色「範本」圖示，會自動配合淺色 / 深色模式
    let bytes: &[u8] = if cfg!(target_os = "macos") {
        include_bytes!("../assets/tray-template.png")
    } else {
        include_bytes!("../assets/icon-32.png")
    };
    let (rgba, w, h) = decode_png(bytes)?;
    tray_icon::Icon::from_rgba(rgba, w, h).ok()
}

fn window_icon() -> Option<tao::window::Icon> {
    let (rgba, w, h) = decode_png(include_bytes!("../assets/icon-64.png"))?;
    tao::window::Icon::from_rgba(rgba, w, h).ok()
}

/// 給手機用的網址：設定了「用名稱」就用 名稱.local，否則用最佳網卡的 IP
fn phone_url(st: &AppState, port: u16) -> String {
    let (prefer, name, https, hp) = {
        let c = st.cfg.read().unwrap();
        (c.prefer_mdns, c.name.clone(), c.https, c.https_port())
    };
    let (scheme, port) = if https { ("https", hp) } else { ("http", port) };
    let ip = crate::net::lan_ips().first().map(|ip| format!("{scheme}://{ip}:{port}"));
    if prefer || ip.is_none() {
        format!("{scheme}://{}.local:{port}", crate::net::mdns_host(&name))
    } else {
        ip.unwrap()
    }
}

fn copy_to_clipboard(text: &str) {
    use std::io::Write;
    let cmd = if cfg!(windows) { "clip" } else { "pbcopy" };
    let mut c = std::process::Command::new(cmd);
    c.stdin(std::process::Stdio::piped());
    desktop::no_window(&mut c);
    if let Ok(mut child) = c.spawn() {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(text.as_bytes());
        }
        let _ = child.wait();
    }
}

/// 下載檔名：取網址最後一段並解碼
fn filename_from_url(url: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or("");
    let last = path.rsplit('/').next().unwrap_or("");
    let name = percent_encoding::percent_decode_str(last).decode_utf8_lossy().into_owned();
    let name: String = name.chars().filter(|c| !matches!(c, '/' | '\\' | ':' | '\0')).collect();
    if name.trim().is_empty() { "下載".into() } else { name }
}

fn unique_path(p: PathBuf) -> PathBuf {
    if !p.exists() {
        return p;
    }
    crate::upload::unique_name(&p)
}

impl App {
    fn build_tray(&mut self) {
        let items = Items {
            status: MenuItem::new("● HomeDrop 執行中", false, None),
            url: MenuItem::new(phone_url(&self.st, self.port), false, None),
            open: MenuItem::new("打開 HomeDrop", true, None),
            copy: MenuItem::new("複製手機連線網址", true, None),
            browser: MenuItem::new("用瀏覽器開啟", true, None),
            puff: CheckMenuItem::new("桌面小雲朵", true, self.st.cfg.read().unwrap().puff.on, None),
            quit: MenuItem::new("結束 HomeDrop", true, None),
            update: MenuItem::new(format!("HomeDrop v{}・開發者 {}", env!("CARGO_PKG_VERSION"), crate::DEVELOPER), false, None),
        };
        let menu = Menu::new();
        let _ = menu.append_items(&[
            &items.status,
            &items.url,
            &PredefinedMenuItem::separator(),
            &items.open,
            &items.copy,
            &items.browser,
            &items.puff,
            &PredefinedMenuItem::separator(),
            &items.update,
            &items.quit,
        ]);
        let mut b = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("HomeDrop")
            // Windows：左鍵開視窗、右鍵選單；macOS：點一下就顯示選單（系統慣例）
            .with_menu_on_left_click(cfg!(target_os = "macos"));
        if let Some(icon) = tray_icon() {
            #[cfg(target_os = "macos")]
            {
                b = b.with_icon_templated(icon);
            }
            #[cfg(not(target_os = "macos"))]
            {
                b = b.with_icon(icon);
            }
        }
        match b.build() {
            Ok(t) => self.tray = Some(t),
            Err(e) => crate::diag::error(format!("無法建立選單列圖示：{e}")),
        }
        self.items = Some(items);
    }

    fn refresh_status(&mut self) {
        let Some(items) = &self.items else { return };
        if let Some(v) = crate::extras::newer_version() {
            items.update.set_text(format!("⬆ 有新版本 v{v}，點此更新"));
            items.update.set_enabled(true);
        }
        let n = self.st.active.load(Ordering::Relaxed);
        items.status.set_text(if n > 0 { format!("⇅ 傳輸中（{n}）") } else { "● HomeDrop 執行中".into() });
        // 每 4 次（約 12 秒）檢查一次 IP 有沒有變
        self.ticks = self.ticks.wrapping_add(1);
        if self.ticks % 4 == 1 {
            let ip = crate::net::lan_ips().first().copied();
            if let (Some(old), Some(new)) = (self.last_ip, ip) {
                if old != new {
                    let url = format!("http://{new}:{}", self.port);
                    desktop::notify(
                        "HomeDrop 網址已變更",
                        &format!("手機請改連 {url}（或重新掃描連線頁的 QR Code）"),
                    );
                }
            }
            if ip.is_some() {
                self.last_ip = ip;
            }
            items.url.set_text(phone_url(&self.st, self.port));
        }
        if let Some(t) = &self.tray {
            let _ = t.set_tooltip(Some(if n > 0 { format!("HomeDrop：傳輸中（{n}）") } else { "HomeDrop".into() }));
        }
    }

    /// 依設定打開或收起小雲朵
    fn sync_puff(&mut self) {
        let on = self.st.cfg.read().unwrap().puff.on;
        if let Some(i) = &self.items {
            i.puff.set_checked(on);
        }
        if !on {
            self.puff_fails = 0;
            if let Some(mut c) = self.puff.take() {
                let _ = c.kill();
                let _ = c.wait();
            }
            return;
        }
        if let Some(c) = &mut self.puff {
            if !matches!(c.try_wait(), Ok(Some(_))) {
                return;
            }
            self.puff = None;
            // 好好跑過一陣子才結束的，不算連續失敗
            self.puff_fails = if self.puff_since.elapsed().as_secs() > 60 { 1 } else { self.puff_fails + 1 };
            crate::diag::warn("小雲朵意外結束");
        }
        // 一直打不開就不再試，等使用者重新打開開關
        if self.puff_fails >= 3 {
            return;
        }
        let Ok(exe) = std::env::current_exe() else { return };
        let mut c = std::process::Command::new(exe);
        c.args(["--puff", "--port", &self.port.to_string()]).stdin(std::process::Stdio::piped());
        match c.spawn() {
            Ok(c) => {
                self.puff = Some(c);
                self.puff_since = std::time::Instant::now();
            }
            Err(e) => {
                self.puff_fails += 1;
                crate::diag::error(format!("無法打開小雲朵：{e}"));
            }
        }
    }

    /// 打開視窗：視窗跑在獨立的子行程。關掉視窗 = 子行程結束，WebKit / WebView2 佔用的記憶體全部還給系統
    fn open(&mut self, _target: &EventLoopWindowTarget<UserEvent>) {
        let local = format!("http://localhost:{}", self.port);
        if self.no_webview {
            desktop::open_url(&local);
            return;
        }
        if let Some(child) = &mut self.child {
            if matches!(child.try_wait(), Ok(None)) {
                // 已經開著：請它跳到最前面
                use std::io::Write;
                if let Some(stdin) = child.stdin.as_mut() {
                    if stdin.write_all(b"show\n").and_then(|_| stdin.flush()).is_ok() {
                        return;
                    }
                }
            }
        }
        let Ok(exe) = std::env::current_exe() else {
            desktop::open_url(&local);
            return;
        };
        let mut c = std::process::Command::new(exe);
        c.args(["--window", "--port", &self.port.to_string()]).stdin(std::process::Stdio::piped());
        match c.spawn() {
            Ok(child) => self.child = Some(child),
            Err(e) => {
                crate::diag::error(format!("無法開啟視窗：{e}"));
                desktop::open_url(&local);
            }
        }
    }

    /// 視窗行程回報「沒有網頁元件可用」（例如 Windows 沒有 WebView2）時改用瀏覽器
    fn check_child(&mut self) {
        if let Some(child) = &mut self.child {
            if let Ok(Some(status)) = child.try_wait() {
                if status.code() == Some(NO_WEBVIEW_EXIT) {
                    self.no_webview = true;
                    desktop::open_url(&format!("http://localhost:{}", self.port));
                }
                self.child = None;
            }
        }
    }

    fn on_menu(&mut self, id: &MenuId, target: &EventLoopWindowTarget<UserEvent>) {
        let Some(items) = &self.items else { return };
        if id == items.open.id() {
            self.open(target);
        } else if id == items.copy.id() {
            copy_to_clipboard(&phone_url(&self.st, self.port));
        } else if id == items.browser.id() {
            desktop::open_url(&format!("http://localhost:{}", self.port));
        } else if id == items.puff.id() {
            let r = self.st.update(|c| {
                c.puff.on = !c.puff.on;
                Ok(())
            });
            if let Err(e) = r {
                crate::diag::error(e.1);
            }
            self.sync_puff();
        } else if id == items.update.id() {
            // 按了就是要更新：能一鍵更新就直接更新，否則直接下載安裝檔
            let rel = crate::extras::newer_release();
            let done = rel.clone()
                .filter(|r| r.one_click())
                .is_some_and(|r| crate::updater::start(self.st.clone(), r, true).is_ok());
            if !done {
                let file = rel.and_then(|r| r.file().cloned());
                desktop::open_url(file.as_deref().unwrap_or(crate::extras::DOWNLOAD_PAGE));
            }
        } else if id == items.quit.id() {
            if let Some(mut c) = self.child.take() {
                let _ = c.kill();
                let _ = c.wait();
            }
            if let Some(mut c) = self.puff.take() {
                let _ = c.kill();
                let _ = c.wait();
            }
            self.tray = None;
            crate::iso::eject_all();
            std::process::exit(0); // 正常結束：開機啟動的 LaunchAgent 不會把它重開
        }
    }
}

pub fn run(st: Arc<AppState>, port: u16, background: bool) -> ! {
    #[allow(unused_mut)]
    let mut event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    #[cfg(target_os = "macos")]
    event_loop.set_activation_policy(ActivationPolicy::Accessory); // 主行程只在選單列，不佔 Dock

    let proxy = event_loop.create_proxy();
    {
        let p = proxy.clone();
        *st.ui.lock().unwrap() = Some(Box::new(move || {
            let _ = p.send_event(UserEvent::Show);
        }));
    }
    {
        let p = proxy.clone();
        *st.ui_puff.lock().unwrap() = Some(Box::new(move || {
            let _ = p.send_event(UserEvent::Puff);
        }));
    }
    {
        let p = proxy.clone();
        MenuEvent::set_event_handler(Some(Arc::new(move |e| {
            let _ = p.send_event(UserEvent::Menu(e));
        })));
    }
    {
        let p = proxy.clone();
        TrayIconEvent::set_event_handler(Some(move |e| {
            let _ = p.send_event(UserEvent::Tray(e));
        }));
    }

    let mut app = App { st, port, child: None, puff: None, puff_fails: 0, puff_since: std::time::Instant::now(), ticks: 0, last_ip: None, tray: None, items: None, no_webview: false };

    event_loop.run(move |event, target, cf| {
        // 每 3 秒醒來更新一次選單狀態；其餘時間完全睡著，不吃 CPU
        *cf = ControlFlow::WaitUntil(Instant::now() + Duration::from_secs(3));
        match event {
            Event::NewEvents(StartCause::Init) => {
                app.build_tray();
                app.sync_puff();
                if !background {
                    app.open(target);
                }
            }
            Event::NewEvents(StartCause::ResumeTimeReached { .. }) => {
                app.check_child();
                app.refresh_status();
                app.sync_puff();
            }
            Event::UserEvent(UserEvent::Show) => {
                app.check_child();
                app.open(target)
            }
            Event::UserEvent(UserEvent::Puff) => {
                // 已經開著的雲朵要重新讀設定
                if let Some(i) = app.puff.as_mut().and_then(|c| c.stdin.as_mut()) {
                    use std::io::Write;
                    let _ = i.write_all(b"load\n").and_then(|_| i.flush());
                }
                app.sync_puff()
            }
            Event::UserEvent(UserEvent::Menu(e)) => app.on_menu(&e.id, target),
            Event::UserEvent(UserEvent::Tray(TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            })) if cfg!(windows) => app.open(target),
            Event::UserEvent(UserEvent::Tray(TrayIconEvent::DoubleClick { button: MouseButton::Left, .. })) => {
                app.open(target)
            }
            _ => {}
        }
    })
}

// ───────── 視窗行程（homedrop --window） ─────────

enum WinEvent {
    Show,
    Exit,
    Downloaded { ok: bool, name: String },
}

/// macOS 視窗開著時的應用程式選單（⌘C / ⌘V / ⌘W / ⌘Q 需要它才能用）
#[cfg(target_os = "macos")]
fn build_app_menu() {
    use tray_icon::menu::{AboutMetadata, Submenu, accelerator::{Accelerator, Code, Modifiers}};
    // ⌘Q 結束整個 HomeDrop（伺服器也一起），⌘W 只關視窗
    let quit = MenuItem::new("結束 HomeDrop", true, Some(Accelerator::new(Modifiers::META, Code::KeyQ)));
    let quit_id = quit.id().clone();
    MenuEvent::set_event_handler(Some(Arc::new(move |e: MenuEvent| {
        if e.id == quit_id {
            quit_all();
        }
    })));
    let about = AboutMetadata {
        name: Some("HomeDrop".into()),
        version: Some(env!("CARGO_PKG_VERSION").into()),
        authors: Some(vec![crate::DEVELOPER.into()]),
        copyright: Some(format!("© {}", crate::DEVELOPER)),
        ..Default::default()
    };
    let app = Submenu::with_items(
        "HomeDrop",
        true,
        &[
            &PredefinedMenuItem::about(Some("關於 HomeDrop"), Some(about)),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::hide(Some("隱藏 HomeDrop")),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::quit(Some("結束 HomeDrop")),
        ],
    );
    let edit = Submenu::with_items(
        "編輯",
        true,
        &[
            &PredefinedMenuItem::undo(Some("還原")),
            &PredefinedMenuItem::redo(Some("重做")),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::cut(Some("剪下")),
            &PredefinedMenuItem::copy(Some("拷貝")),
            &PredefinedMenuItem::paste(Some("貼上")),
            &PredefinedMenuItem::select_all(Some("全選")),
        ],
    );
    let win = Submenu::with_items(
        "視窗",
        true,
        &[&PredefinedMenuItem::minimize(Some("縮到最小")), &PredefinedMenuItem::close_window(Some("關閉視窗"))],
    );
    if let (Ok(app), Ok(edit), Ok(win)) = (app, edit, win) {
        let bar = Menu::new();
        let _ = bar.append_items(&[&app, &edit, &win]);
        bar.init_for_nsapp();
        std::mem::forget(bar); // 選單列跟 App 同生命週期
    }
}


/// 請主行程結束（伺服器、選單列圖示、視窗全部關閉）
fn quit_all() {
    use std::io::{Read, Write};
    let port = PORT.load(Ordering::Relaxed);
    if let Ok(mut s) = std::net::TcpStream::connect(("127.0.0.1", port)) {
        let _ = s.write_all(b"POST /api/quit HTTP/1.0\r\nHost: localhost\r\nx-hd: 1\r\nContent-Length: 0\r\n\r\n");
        let _ = s.read(&mut [0u8; 64]);
    }
    std::process::exit(0);
}

static PORT: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);

pub fn run_window(port: u16) -> ! {
    PORT.store(port, Ordering::Relaxed);
    let event_loop = EventLoopBuilder::<WinEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    // 主行程透過 stdin 通知「跳到最前面」；stdin 關閉 = 主行程結束了，視窗也跟著關
    {
        let p = proxy.clone();
        std::thread::spawn(move || {
            use std::io::BufRead;
            for line in std::io::stdin().lock().lines() {
                match line {
                    Ok(l) if l.trim() == "show" => {
                        let _ = p.send_event(WinEvent::Show);
                    }
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
            let _ = p.send_event(WinEvent::Exit);
        });
    }

    let local = format!("http://localhost:{port}");
    let window = match WindowBuilder::new()
        .with_title("HomeDrop")
        .with_inner_size(LogicalSize::new(1040.0, 740.0))
        .with_min_inner_size(LogicalSize::new(380.0, 520.0))
        .with_window_icon(window_icon())
        .build(&event_loop)
    {
        Ok(w) => w,
        Err(e) => {
            crate::diag::error(format!("無法開啟視窗：{e}"));
            std::process::exit(NO_WEBVIEW_EXIT);
        }
    };

    // 下載：存到「下載」資料夾，完成後在視窗裡提示
    let pending: Rc<RefCell<HashMap<String, PathBuf>>> = Rc::default();
    let (p1, p2) = (pending.clone(), pending);
    let dl_proxy = proxy.clone();
    let origin = local.clone();
    let webview: WebView = match WebViewBuilder::new()
        .with_url(format!("{local}/"))
        .with_devtools(cfg!(debug_assertions))
        .with_clipboard(true)
        .with_accept_first_mouse(true)
        .with_download_started_handler(move |url, path| {
            let dir = dirs::download_dir().unwrap_or_else(|| dirs::home_dir().unwrap_or_default());
            let dest = unique_path(dir.join(filename_from_url(&url)));
            *path = dest.clone();
            p1.borrow_mut().insert(url, dest);
            true
        })
        .with_download_completed_handler(move |url, _path, ok| {
            let dest = p2.borrow_mut().remove(&url);
            let name = dest.and_then(|d| d.file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_default();
            let _ = dl_proxy.send_event(WinEvent::Downloaded { ok, name });
        })
        // 外部連結用系統瀏覽器開，不在 App 視窗裡亂跳
        .with_new_window_req_handler(|url, _| {
            desktop::open_url(&url);
            NewWindowResponse::Deny
        })
        .with_navigation_handler(move |url| {
            if url.starts_with(&origin) || url.starts_with("about:") || url.starts_with("blob:") {
                true
            } else {
                desktop::open_url(&url);
                false
            }
        })
        .build(&window)
    {
        Ok(w) => w,
        Err(e) => {
            // 通常是 Windows 沒有 WebView2：主行程會改用瀏覽器
            crate::diag::error(format!("無法建立網頁元件（{e}）"));
            std::process::exit(NO_WEBVIEW_EXIT);
        }
    };
    window.set_focus();

    let toast = |wv: &WebView, msg: &str, err: bool| {
        let js = format!("typeof toast==='function'&&toast({},{})", serde_json::to_string(msg).unwrap(), err);
        let _ = wv.evaluate_script(&js);
    };

    event_loop.run(move |event, _target, cf| {
        *cf = ControlFlow::Wait;
        match event {
            Event::NewEvents(StartCause::Init) => {
                #[cfg(target_os = "macos")]
                build_app_menu();
            }
            Event::UserEvent(WinEvent::Show) => {
                window.set_visible(true);
                window.set_minimized(false);
                window.set_focus();
            }
            Event::UserEvent(WinEvent::Exit) => std::process::exit(0),
            Event::UserEvent(WinEvent::Downloaded { ok, name }) => {
                if ok {
                    toast(&webview, &format!("已下載到「下載」資料夾：{name}"), false);
                } else {
                    toast(&webview, "下載失敗", true);
                }
            }
            // 關掉視窗 = 結束這個行程，記憶體整個釋放；伺服器在主行程繼續跑
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => std::process::exit(0),
            _ => {}
        }
    })
}
