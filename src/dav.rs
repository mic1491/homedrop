//! WebDAV：讓 macOS Finder「連接伺服器」、Windows「連線網路磁碟機」直接掛載。
//! 網址：http://<ip>:<port>/dav  → 根目錄列出所有分享（虛擬），/dav/<分享>/... 交給 dav-server。

use crate::api::Who;
use crate::auth;
use crate::state::{AppState, check_dav_path};
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use dav_server::{DavConfig, DavHandler, DavMethodSet, localfs::LocalFs, memls::MemLs};
use std::sync::Arc;

fn unauthorized() -> Response {
    let mut r = (StatusCode::UNAUTHORIZED, "需要登入").into_response();
    r.headers_mut().insert(
        header::WWW_AUTHENTICATE,
        HeaderValue::from_static("Basic realm=\"HomeDrop\", charset=\"UTF-8\""),
    );
    r
}

fn is_write(m: &Method) -> bool {
    !matches!(m.as_str(), "GET" | "HEAD" | "OPTIONS" | "PROPFIND")
}

fn options_response() -> Response {
    let mut r = StatusCode::OK.into_response();
    let h = r.headers_mut();
    h.insert("DAV", HeaderValue::from_static("1, 2"));
    h.insert("MS-Author-Via", HeaderValue::from_static("DAV"));
    h.insert(
        header::ALLOW,
        HeaderValue::from_static("OPTIONS, GET, HEAD, PUT, DELETE, PROPFIND, PROPPATCH, MKCOL, COPY, MOVE, LOCK, UNLOCK"),
    );
    r
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// 根目錄（/dav/）：列出看得到的分享
fn root_propfind(st: &AppState, w: &auth::Ident, depth0: bool) -> Response {
    let cfg = st.cfg.read().unwrap();
    let coll = |href: &str, name: &str| {
        format!(
            "<D:response><D:href>{}</D:href><D:propstat><D:prop>\
<D:displayname>{}</D:displayname><D:resourcetype><D:collection/></D:resourcetype>\
<D:getlastmodified>Mon, 01 Jan 2024 00:00:00 GMT</D:getlastmodified>\
</D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>",
            xml_escape(href),
            xml_escape(name)
        )
    };
    let mut body = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?><D:multistatus xmlns:D=\"DAV:\">");
    body += &coll("/dav/", &cfg.name);
    if !depth0 {
        for s in cfg.shares.iter().chain(cfg.isos.iter().filter(|i| i.alive()).map(|i| &i.share)).filter(|s| w.can_see(s)) {
            let enc = percent_encoding::utf8_percent_encode(&s.name, percent_encoding::NON_ALPHANUMERIC);
            body += &coll(&format!("/dav/{enc}/"), &s.name);
        }
    }
    body += "</D:multistatus>";
    let mut r = (StatusCode::MULTI_STATUS, body).into_response();
    r.headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static("application/xml; charset=utf-8"));
    r
}

fn handler_for(st: &AppState, share: &str) -> Option<DavHandler> {
    let mut map = st.dav.lock().unwrap();
    if let Some(h) = map.get(share) {
        return Some(h.clone());
    }
    let path = st.cfg.read().unwrap().share(share)?.path.clone();
    let h = DavHandler::builder()
        .filesystem(LocalFs::new(path, true, false, cfg!(target_os = "macos")))
        .locksystem(MemLs::new())
        .strip_prefix(format!("/dav/{share}"))
        .read_buf_size(256 * 1024)
        .build_handler();
    map.insert(share.to_string(), h.clone());
    Some(h)
}

pub async fn handle(State(st): State<Arc<AppState>>, Who(w): Who, req: Request) -> Response {
    let method = req.method().clone();
    let raw_path = req.uri().path().to_string();
    let decoded = percent_encoding::percent_decode_str(&raw_path).decode_utf8_lossy().into_owned();

    // 帳密錯誤（Basic 有送但不對）
    if auth::has_basic(req.headers()) && !w.signed_in() {
        return unauthorized();
    }
    if method == Method::OPTIONS {
        return options_response();
    }
    if !w.signed_in() && !w.guest {
        return unauthorized();
    }

    let rest = decoded.strip_prefix("/dav").unwrap_or(&decoded).trim_start_matches('/');
    let share_name = rest.split('/').next().unwrap_or("");

    if share_name.is_empty() {
        if method.as_str() == "PROPFIND" {
            let depth0 = req.headers().get("Depth").is_some_and(|d| d == "0");
            return root_propfind(&st, &w, depth0);
        }
        if method == Method::GET || method == Method::HEAD {
            return axum::response::Redirect::to("/").into_response();
        }
        return StatusCode::FORBIDDEN.into_response();
    }

    let (share, iso) = {
        let c = st.cfg.read().unwrap();
        (c.share(share_name).cloned(), c.is_iso(share_name))
    };
    let Some(share) = share else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !w.can_see(&share) {
        return unauthorized();
    }
    let rel = &rest[share_name.len()..];
    if check_dav_path(&share.path, rel).is_err() {
        return StatusCode::FORBIDDEN.into_response();
    }
    if is_write(&method) && !w.can_write() {
        // 訪客：要求登入；已登入的唯讀帳號：拒絕
        return if w.signed_in() { StatusCode::FORBIDDEN.into_response() } else { unauthorized() };
    }
    if is_write(&method) && iso {
        return StatusCode::FORBIDDEN.into_response(); // ISO 一律唯讀
    }
    // MOVE/COPY 的目的地也必須在同一個分享
    if let Some(dest) = req.headers().get("Destination").and_then(|v| v.to_str().ok()) {
        let dpath = dest.split_once("://").map_or(dest, |(_, r)| r.find('/').map_or("", |i| &r[i..]));
        let dpath = percent_encoding::percent_decode_str(dpath).decode_utf8_lossy();
        let Some(drel) = dpath.strip_prefix(&format!("/dav/{share_name}/")) else {
            return (StatusCode::BAD_GATEWAY, "不支援跨分享搬移").into_response();
        };
        if check_dav_path(&share.path, drel).is_err() {
            return StatusCode::FORBIDDEN.into_response();
        }
    }

    // Finder / 檔案總管按刪除：一樣移到垃圾桶（系統自己產生的 ._ 與 .DS_Store 直接刪）
    if method == Method::DELETE {
        let segs: Vec<String> = rel.split('/').filter(|x| !x.is_empty()).map(String::from).collect();
        let last = segs.last().cloned().unwrap_or_default();
        if !segs.is_empty() && !last.starts_with("._") && last != ".DS_Store" {
            let mut path = share.path.clone();
            segs.iter().for_each(|x| path.push(x));
            if !path.exists() {
                return StatusCode::NOT_FOUND.into_response();
            }
            let (sn, root, by) = (share.name.clone(), share.path.clone(), w.name.clone());
            let segs2 = segs.clone();
            let r = tokio::task::spawn_blocking(move || crate::trash::move_to_trash(&sn, &root, &segs2, &path, &by)).await;
            return match r {
                Ok(Ok(_)) => {
                    st.monitor.log(&w, "刪除", format!("/{}/{}（Finder / 檔案總管，移到垃圾桶）", share.name, segs.join("/")));
                    StatusCode::NO_CONTENT.into_response()
                }
                _ => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
            };
        }
    }

    let Some(h) = handler_for(&st, share_name) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let allow = if w.can_write() && !iso { DavMethodSet::WEBDAV_RW } else { DavMethodSet::WEBDAV_RO };
    // 讀寫檔案時算「傳輸中」，避免電腦睡著
    let guard = matches!(method.as_str(), "GET" | "PUT").then(|| st.activity());
    let dest = req.headers().get("Destination").and_then(|v| v.to_str().ok()).map(|d| {
        let p = d.split_once("://").map_or(d, |(_, r)| r.find('/').map_or("", |i| &r[i..]));
        percent_encoding::percent_decode_str(p).decode_utf8_lossy().trim_start_matches("/dav").to_string()
    });
    let resp = h.handle_with(DavConfig::new().methods(allow), req).await;
    // 紀錄 Finder / 檔案總管的修改（略過 ._ 等系統檔）
    let shown = format!("/{share_name}{rel}");
    let hidden = shown.rsplit('/').next().is_some_and(|n| n.starts_with("._") || n == ".DS_Store");
    if resp.status().is_success() && !hidden {
        let action = match method.as_str() {
            "PUT" => Some("上傳"),
            "MKCOL" => Some("新增資料夾"),
            "MOVE" => Some("搬移 / 改名"),
            "COPY" => Some("複製"),
            _ => None,
        };
        if let Some(a) = action {
            let detail = match &dest {
                Some(d) => format!("{shown} → {d}（Finder / 檔案總管）"),
                None => format!("{shown}（Finder / 檔案總管）"),
            };
            st.monitor.log(&w, a, detail);
        }
    }
    match guard {
        Some(g) => resp.map(|b| crate::api::with_activity(Body::new(b), g)),
        None => resp.map(Body::new),
    }
}

/// Windows 會先對伺服器根目錄 "/" 送 OPTIONS / PROPFIND 探測
pub async fn root_probe(State(st): State<Arc<AppState>>, Who(w): Who, req: Request) -> Response {
    if req.method() == Method::OPTIONS {
        return options_response();
    }
    if !w.signed_in() && !w.guest {
        return unauthorized();
    }
    root_propfind(&st, &w, true)
}
