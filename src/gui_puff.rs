//! 桌面小雲朵的視窗行程（homedrop --puff）：透明、無邊框、浮在最上層，畫面是 /puff。
//!
//! 平常視窗只有雲朵那麼大，拖檔案過來或點開時才往螢幕中間變大，不會擋住後面的東西。
//! 收起來 = 行程結束，網頁元件的記憶體全部還給系統。

use std::path::PathBuf;
use std::time::{Duration, Instant};
use tao::dpi::{LogicalSize, PhysicalPosition};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::{Window, WindowBuilder};
use wry::{DragDropEvent, NewWindowResponse, WebView, WebViewBuilder};

#[cfg(target_os = "macos")]
use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS, WindowBuilderExtMacOS};
#[cfg(windows)]
use tao::platform::windows::WindowBuilderExtWindows;

// 和 web/puff.html 的 --w、--h 一致
const SMALL: (f64, f64) = (112.0, 96.0);
const OPEN: (f64, f64) = (300.0, 372.0);

enum Ev {
    Exit,
    Reload,
    Page(String),
    Drag(DragDropEvent),
}

fn pos_path() -> PathBuf {
    crate::config::config_dir().join("puff.json")
}

struct Puff {
    window: Window,
    view: WebView,
    /// 雲朵（小視窗）左上角在螢幕上的位置
    at: PhysicalPosition<i32>,
    /// 雲朵靠視窗的右邊／下面，視窗往反方向變大
    side: (bool, bool),
    open: bool,
    /// 使用者正在移動雲朵
    moving: bool,
    save_at: Option<Instant>,
    fullscreen: bool,
    away: bool,
}

impl Puff {
    fn px(&self, v: f64) -> i32 {
        (v * self.window.scale_factor()).round() as i32
    }

    fn js(&self, code: &str) {
        let _ = self.view.evaluate_script(code);
    }

    /// 視窗左上角到雲朵左上角的距離
    fn offset(&self) -> (i32, i32) {
        let d = |far: bool, a: f64, b: f64| if self.open && far { self.px(a - b) } else { 0 };
        (d(self.side.0, OPEN.0, SMALL.0), d(self.side.1, OPEN.1, SMALL.1))
    }

    /// 看雲朵在螢幕的哪一邊；不在任何螢幕裡（例如拔掉外接螢幕）就放回主螢幕右下角
    fn settle(&mut self) {
        let mid = |p: PhysicalPosition<i32>, s: &Self| (p.x + s.px(SMALL.0) / 2, p.y + s.px(SMALL.1) / 2);
        let find = |(x, y): (i32, i32), s: &Self| {
            s.window.available_monitors().map(|m| (m.position(), m.size())).find(|(p, z)| {
                x >= p.x && y >= p.y && x < p.x + z.width as i32 && y < p.y + z.height as i32
            })
        };
        let c = mid(self.at, self);
        let (p, z) = match find(c, self) {
            Some(m) => m,
            None => {
                let Some(m) = self.window.primary_monitor().or_else(|| self.window.available_monitors().next()) else { return };
                let (p, z) = (m.position(), m.size());
                self.at = PhysicalPosition::new(p.x + z.width as i32 - self.px(SMALL.0 + 24.0), p.y + z.height as i32 - self.px(SMALL.1 + 110.0));
                (p, z)
            }
        };
        let c = mid(self.at, self);
        self.side = (c.0 > p.x + z.width as i32 / 2, c.1 > p.y + z.height as i32 / 2);
        self.js(&format!("window.hd&&hd.side({},{})", self.side.0, self.side.1));
    }

    fn layout(&mut self) {
        self.moving = false;
        let s = if self.open { OPEN } else { SMALL };
        let (dx, dy) = self.offset();
        self.window.set_inner_size(LogicalSize::new(s.0, s.1));
        self.window.set_outer_position(PhysicalPosition::new(self.at.x - dx, self.at.y - dy));
    }

    fn save(&self) {
        let _ = std::fs::write(pos_path(), format!("[{},{}]", self.at.x, self.at.y));
    }

    fn page(&mut self, m: &str) {
        match m {
            "ready" => {
                self.settle();
                self.layout();
                if !self.away {
                    self.window.set_visible(true);
                }
            }
            "open" | "close" => {
                let open = m == "open";
                if open != self.open {
                    self.settle();
                    self.open = open;
                    self.layout();
                }
            }
            "move" => {
                self.moving = true;
                let _ = self.window.drag_window();
            }
            "full:1" | "full:0" => self.fullscreen = m.ends_with('1'),
            _ => {}
        }
    }

    fn drag(&self, e: DragDropEvent) {
        // Mac 給的是邏輯座標，Windows 是實際像素
        let k = if cfg!(windows) { self.window.scale_factor() } else { 1.0 };
        let at = |(x, y): (i32, i32)| format!("{:.0},{:.0}", x as f64 / k, y as f64 / k);
        match e {
            DragDropEvent::Enter { paths, .. } => self.js(&format!("window.hd&&hd.enter({})", paths.len())),
            DragDropEvent::Over { position } => self.js(&format!("window.hd&&hd.over({})", at(position))),
            DragDropEvent::Drop { paths, position } => {
                let v: Vec<_> = paths.iter().map(|p| p.to_string_lossy()).collect();
                self.js(&format!("window.hd&&hd.drop({},{})", serde_json::to_string(&v).unwrap(), at(position)));
            }
            DragDropEvent::Leave => self.js("window.hd&&hd.leave()"),
            _ => {}
        }
    }

    /// 有全螢幕程式或正在簡報時先躲起來
    fn check_fullscreen(&mut self) {
        let away = self.fullscreen && !self.open && fullscreen_app();
        if away != self.away {
            self.away = away;
            // tao 再次顯示視窗會搶走鍵盤焦點，所以直接叫系統顯示／隱藏
            #[cfg(windows)]
            unsafe {
                use tao::platform::windows::WindowExtWindows;
                use windows_sys::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOWNOACTIVATE, ShowWindow};
                ShowWindow(self.window.hwnd() as _, if away { SW_HIDE } else { SW_SHOWNOACTIVATE });
            }
        }
    }
}

#[cfg(windows)]
fn fullscreen_app() -> bool {
    use windows_sys::Win32::UI::Shell::*;
    let mut s = 0;
    let ok = unsafe { SHQueryUserNotificationState(&mut s) } >= 0;
    ok && matches!(s, QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE)
}

/// Mac 的全螢幕程式在自己的桌面，雲朵本來就不會出現
#[cfg(not(windows))]
fn fullscreen_app() -> bool {
    false
}

fn fail(what: &str, e: impl std::fmt::Display) -> ! {
    crate::diag::error(format!("小雲朵打不開：{what}（{e}）"));
    std::process::exit(crate::gui::NO_WEBVIEW_EXIT)
}

pub fn run(port: u16) -> ! {
    #[allow(unused_mut)]
    let mut event_loop = EventLoopBuilder::<Ev>::with_user_event().build();
    #[cfg(target_os = "macos")]
    event_loop.set_activation_policy(ActivationPolicy::Accessory);

    // stdin 關閉 = 主行程結束了，雲朵也跟著消失
    let p = event_loop.create_proxy();
    std::thread::spawn(move || {
        // 每收到一行 = 設定改了
        for l in std::io::BufRead::lines(std::io::stdin().lock()) {
            if l.is_err() || p.send_event(Ev::Reload).is_err() {
                break;
            }
        }
        let _ = p.send_event(Ev::Exit);
    });

    let b = WindowBuilder::new()
        .with_title("HomeDrop 小雲朵")
        .with_inner_size(LogicalSize::new(SMALL.0, SMALL.1))
        .with_decorations(false)
        .with_transparent(true)
        .with_resizable(false)
        .with_always_on_top(true)
        .with_focused(false)
        .with_visible(false);
    #[cfg(target_os = "macos")]
    let b = b.with_has_shadow(false);
    #[cfg(windows)]
    // 不可以關掉 tao 的拖放：它會初始化 OLE，少了這步雲朵收不到檔案
    let b = b.with_skip_taskbar(true).with_undecorated_shadow(false);
    let window = b.build(&event_loop).unwrap_or_else(|e| fail("視窗", e));

    let origin = format!("http://localhost:{port}");
    let (p1, p2) = (event_loop.create_proxy(), event_loop.create_proxy());
    let view = WebViewBuilder::new()
        .with_url(format!("{origin}/puff"))
        .with_transparent(true)
        .with_devtools(cfg!(debug_assertions))
        .with_accept_first_mouse(true)
        .with_focused(false)
        .with_ipc_handler(move |r| {
            let _ = p1.send_event(Ev::Page(r.body().clone()));
        })
        .with_drag_drop_handler(move |e| {
            let _ = p2.send_event(Ev::Drag(e));
            true
        })
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_navigation_handler(move |url| url == format!("{origin}/puff"))
        .build(&window)
        .unwrap_or_else(|e| fail("網頁元件", e));

    let saved = std::fs::read(pos_path()).ok().and_then(|b| serde_json::from_slice::<(i32, i32)>(&b).ok());
    let (x, y) = saved.unwrap_or((i32::MIN / 2, i32::MIN / 2));
    let mut app = Puff {
        window,
        view,
        at: PhysicalPosition::new(x, y),
        side: (true, true),
        open: false,
        moving: false,
        save_at: None,
        fullscreen: true,
        away: false,
    };

    event_loop.run(move |event, _, cf| {
        match event {
            Event::UserEvent(Ev::Exit) => std::process::exit(0),
            Event::UserEvent(Ev::Reload) => app.js("window.hd&&hd.load()"),
            Event::UserEvent(Ev::Page(m)) => app.page(&m),
            Event::UserEvent(Ev::Drag(e)) => app.drag(e),
            // 只有使用者自己拖的才算；變大縮小造成的移動不算
            Event::WindowEvent { event: WindowEvent::Moved(_), .. } if app.moving => {
                if let Ok(p) = app.window.outer_position() {
                    let (dx, dy) = app.offset();
                    app.at = PhysicalPosition::new(p.x + dx, p.y + dy);
                    app.save_at = Some(Instant::now() + Duration::from_millis(600));
                }
            }
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => std::process::exit(0),
            _ => {}
        }
        if app.save_at.is_some_and(|t| t <= Instant::now()) {
            app.save_at = None;
            app.save();
        }
        if cfg!(windows) {
            app.check_fullscreen();
        }
        *cf = match app.save_at {
            Some(t) => ControlFlow::WaitUntil(t),
            None if cfg!(windows) && app.fullscreen => ControlFlow::WaitUntil(Instant::now() + Duration::from_secs(2)),
            None => ControlFlow::Wait,
        };
    })
}
