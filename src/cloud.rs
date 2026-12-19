//! Google Drive (desktop OAuth + PKCE) and locally mounted folders.
//! Cloud credentials remain in process memory, never in config, diagnostics or web storage.
//! This first release is intentionally local-admin only, with no remote guest access.
use crate::{
    api::{St, Who},
    state::{ApiErr, AppState},
};
use axum::{
    Json,
    body::Body,
    extract::{Query, Request},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use base64::Engine;
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const SCOPE: &str = "https://www.googleapis.com/auth/drive.file";
const API: &str = "https://www.googleapis.com/drive/v3";
const TOKEN: &str = "https://oauth2.googleapis.com/token";
const UPLOAD: &str = "https://www.googleapis.com/upload/drive/v3/files";
const FOLDER: &str = "application/vnd.google-apps.folder";
const FIELDS: &str = "id,name,mimeType,size,modifiedTime,webViewLink";
type R = Result<Json<Value>, ApiErr>;

#[derive(Default)]
pub struct Cloud {
    pending: Option<String>,
    session: Option<Session>,
    error: Option<String>,
    mount: Option<PathBuf>,
}
#[derive(Clone)]
struct Session {
    generation: String,
    client_id: String,
    secret: String,
    access: String,
    refresh: Option<String>,
    expires: Instant,
    email: String,
}
#[derive(Deserialize)]
pub struct Credentials {
    client_id: String,
    #[serde(default)]
    client_secret: String,
}
fn local(w: &crate::auth::Ident) -> Result<(), ApiErr> {
    if w.local && w.is_admin() {
        Ok(())
    } else {
        Err(ApiErr::forbidden())
    }
}
fn enc(s: &str) -> String {
    percent_encoding::utf8_percent_encode(s, percent_encoding::NON_ALPHANUMERIC).to_string()
}
fn dec(s: &str) -> String {
    percent_encoding::percent_decode_str(&s.replace('+', " "))
        .decode_utf8_lossy()
        .into_owned()
}
fn query(q: &str, name: &str) -> Option<String> {
    q.split('&')
        .filter_map(|p| p.split_once('='))
        .find_map(|(k, v)| (dec(k) == name).then(|| dec(v)))
}
fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 256
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}
fn id(id: &str) -> Result<&str, ApiErr> {
    if valid_id(id) {
        Ok(id)
    } else {
        Err(ApiErr::bad("無效的雲端檔案 ID"))
    }
}
fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .redirects(0)
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(60))
        .timeout_write(Duration::from_secs(60))
        .build()
}
fn ge(e: ureq::Error) -> ApiErr {
    match e {
        ureq::Error::Status(s, _) => ApiErr(
            StatusCode::BAD_GATEWAY,
            format!("Google Drive 回應錯誤 ({s})，請確認權限或重新登入"),
        ),
        _ => ApiErr(
            StatusCode::BAD_GATEWAY,
            "無法連線 Google Drive，請稍後重試".into(),
        ),
    }
}
fn parse(r: ureq::Response) -> Result<Value, ApiErr> {
    r.into_json()
        .map_err(|_| ApiErr::internal("Google 回應格式錯誤"))
}
fn bearer(a: &ureq::Agent, method: &str, url: &str, token: &str) -> ureq::Request {
    a.request(method, url)
        .set("Authorization", &format!("Bearer {token}"))
}
fn token_request(form: &[(&str, &str)]) -> Result<Value, ApiErr> {
    parse(agent().post(TOKEN).send_form(form).map_err(ge)?)
}
fn update_token(s: &mut Session, v: &Value) -> Result<(), ApiErr> {
    let access = v["access_token"]
        .as_str()
        .filter(|x| !x.is_empty())
        .ok_or_else(|| ApiErr::internal("Google 未回傳授權"))?;
    s.access = access.into();
    if let Some(r) = v["refresh_token"].as_str() {
        s.refresh = Some(r.into())
    }
    s.expires = Instant::now()
        + Duration::from_secs(
            v["expires_in"]
                .as_u64()
                .unwrap_or(3600)
                .min(86400)
                .saturating_sub(60),
        );
    Ok(())
}
fn access(st: &AppState) -> Result<String, ApiErr> {
    let mut s = st
        .cloud
        .lock()
        .unwrap()
        .session
        .clone()
        .ok_or_else(ApiErr::unauthorized)?;
    if Instant::now() >= s.expires {
        let refresh = s
            .refresh
            .as_deref()
            .ok_or_else(|| ApiErr::bad("Google 授權到期，請重新連線"))?;
        let mut form = vec![
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh),
            ("client_id", s.client_id.as_str()),
        ];
        if !s.secret.is_empty() {
            form.push(("client_secret", &s.secret))
        }
        let v = token_request(&form)?;
        update_token(&mut s, &v)?;
        let mut c = st.cloud.lock().unwrap();
        if c.session.as_ref().map(|s| s.generation.as_str()) != Some(s.generation.as_str()) {
            return Err(ApiErr::bad("Google 帳號已變更，請重新操作"));
        }
        c.session = Some(s.clone());
    }
    Ok(s.access)
}
async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, ApiErr> + Send + 'static,
) -> Result<T, ApiErr> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|_| ApiErr::internal("雲端作業中斷"))?
}
pub async fn status(axum::extract::State(st): St, Who(w): Who) -> R {
    local(&w)?;
    let c = st.cloud.lock().unwrap();
    Ok(Json(
        json!({"connected":c.session.is_some(),"email":c.session.as_ref().map(|s|&s.email),"pending":c.pending.is_some(),"error":c.error,"mount":c.mount.as_ref().map(|p|p.to_string_lossy()),"scope":SCOPE}),
    ))
}
fn auth_url(client: &str, redirect: &str, state: &str, verifier: &str) -> String {
    let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(Sha256::digest(verifier.as_bytes()));
    format!(
        "https://accounts.google.com/o/oauth2/v2/auth?client_id={}&redirect_uri={}&response_type=code&scope={}&state={}&code_challenge={}&code_challenge_method=S256&access_type=offline&prompt=consent%20select_account",
        enc(client),
        enc(redirect),
        enc(SCOPE),
        enc(state),
        enc(&challenge)
    )
}
pub async fn connect(axum::extract::State(st): St, Who(w): Who, Json(b): Json<Credentials>) -> R {
    local(&w)?;
    let client = b.client_id.trim().to_string();
    if client.len() > 255
        || !client.ends_with(".apps.googleusercontent.com")
        || !client
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        || b.client_secret.len() > 512
    {
        return Err(ApiErr::bad(
            "請輸入 Google Cloud 的桌面應用程式 OAuth Client ID",
        ));
    }
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
    let redirect = format!(
        "http://127.0.0.1:{}/callback",
        listener.local_addr()?.port()
    );
    let state = crate::config::random_hex(32);
    let verifier = crate::config::random_hex(48);
    {
        let mut c = st.cloud.lock().unwrap();
        if c.pending.is_some() {
            return Err(ApiErr::bad("已有授權進行中，請等待或取消連線"));
        }
        if c.session.is_some() {
            return Err(ApiErr::bad("請先中斷目前的 Google 帳號"));
        }
        c.pending = Some(state.clone());
        c.error = None;
    }
    let url = auth_url(&client, &redirect, &state, &verifier);
    let st2 = st.clone();
    tokio::spawn(async move {
        let result =
            tokio::time::timeout(Duration::from_secs(180), callback(listener, &state)).await;
        let code = match result {
            Ok(Ok(code)) => Ok(code),
            Ok(Err(e)) => Err(e),
            Err(_) => Err(ApiErr::bad("Google 授權已逾時，請重新連線")),
        };
        let result = match code {
            Ok(code) => {
                let redirect2 = redirect.clone();
                blocking(move || {
                    let mut form = vec![
                        ("code", code.as_str()),
                        ("client_id", client.as_str()),
                        ("redirect_uri", redirect2.as_str()),
                        ("grant_type", "authorization_code"),
                        ("code_verifier", verifier.as_str()),
                    ];
                    if !b.client_secret.is_empty() {
                        form.push(("client_secret", &b.client_secret))
                    }
                    let v = token_request(&form)?;
                    let mut s = Session {
                        generation: crate::config::random_hex(16),
                        client_id: client,
                        secret: b.client_secret,
                        access: String::new(),
                        refresh: None,
                        expires: Instant::now(),
                        email: String::new(),
                    };
                    update_token(&mut s, &v)?;
                    let a = agent();
                    let about = parse(
                        bearer(
                            &a,
                            "GET",
                            &format!("{API}/about?fields=user(emailAddress%2CdisplayName)"),
                            &s.access,
                        )
                        .call()
                        .map_err(ge)?,
                    )?;
                    s.email = about["user"]["emailAddress"]
                        .as_str()
                        .or(about["user"]["displayName"].as_str())
                        .unwrap_or("Google Drive")
                        .into();
                    Ok(s)
                })
                .await
            }
            Err(e) => Err(e),
        };
        let mut c = st2.cloud.lock().unwrap();
        if c.pending.as_deref() == Some(&state) {
            c.pending = None;
            match result {
                Ok(s) => {
                    c.session = Some(s);
                    c.error = None
                }
                Err(e) => c.error = Some(e.1),
            }
        }
    });
    crate::desktop::open_url(&url);
    Ok(Json(json!({"pending":true})))
}
async fn callback(listener: tokio::net::TcpListener, state: &str) -> Result<String, ApiErr> {
    loop {
        let (mut socket, _) = listener.accept().await?;
        let line = tokio::time::timeout(Duration::from_secs(4), async {
            let mut data = Vec::new();
            let mut b = [0; 1024];
            loop {
                let n = socket.read(&mut b).await?;
                if n == 0 {
                    break;
                };
                data.extend_from_slice(&b[..n]);
                if data.windows(4).any(|x| x == b"\r\n\r\n") || data.len() > 8192 {
                    break;
                }
            }
            Ok::<_, std::io::Error>(
                String::from_utf8_lossy(&data)
                    .lines()
                    .next()
                    .unwrap_or("")
                    .to_string(),
            )
        })
        .await;
        let target = line.ok().and_then(Result::ok).and_then(|l| {
            let mut it = l.split_whitespace();
            if it.next() != Some("GET") {
                return None;
            }
            it.next().map(str::to_string)
        });
        let q = target.as_deref().and_then(|x| x.strip_prefix("/callback?"));
        let valid = q.and_then(|q| query(q, "state")).as_deref() == Some(state);
        let code = if valid {
            q.and_then(|q| query(q, "code"))
                .filter(|x| !x.is_empty() && x.len() <= 4096)
        } else {
            None
        };
        let (status, body) = if valid {
            (
                "200 OK",
                "HomeDrop received your authorization response. Return to HomeDrop to check the connection.",
            )
        } else {
            ("400 Bad Request", "Invalid authorization response.")
        };
        let resp = format!(
            "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ =
            tokio::time::timeout(Duration::from_secs(2), socket.write_all(resp.as_bytes())).await;
        if valid {
            return code.ok_or_else(|| ApiErr::bad("Google 授權被取消或拒絕"));
        }
    }
}
pub async fn disconnect(axum::extract::State(st): St, Who(w): Who) -> R {
    local(&w)?;
    let mut c = st.cloud.lock().unwrap();
    c.pending = None;
    c.session = None;
    c.error = None;
    Ok(Json(json!({"ok":true})))
}
pub async fn pick_mount(axum::extract::State(st): St, Who(w): Who) -> R {
    local(&w)?;
    let p = blocking(|| Ok(crate::desktop::pick_folder())).await?;
    if let Some(p) = p {
        let p = p.canonicalize()?;
        if !p.is_dir() {
            return Err(ApiErr::bad("資料夾不存在"));
        }
        st.cloud.lock().unwrap().mount = Some(p);
    }
    Ok(Json(json!({"ok":true})))
}
pub async fn unmount(axum::extract::State(st): St, Who(w): Who) -> R {
    local(&w)?;
    st.cloud.lock().unwrap().mount = None;
    Ok(Json(json!({"ok":true})))
}
fn mount_path(root: &Path, rel: &str) -> Result<PathBuf, ApiErr> {
    let mut p = root.to_path_buf();
    for seg in rel.split('/').filter(|s| !s.is_empty()) {
        if !crate::state::valid_name(seg) || seg == crate::trash::DIR {
            return Err(ApiErr::bad("不合法的路徑"));
        }
        p.push(seg);
    }
    let canonical = p.canonicalize()?;
    if !canonical.starts_with(root) {
        return Err(ApiErr::forbidden());
    }
    Ok(canonical)
}
fn mounted(st: &AppState, rel: &str) -> Result<PathBuf, ApiErr> {
    let root = st
        .cloud
        .lock()
        .unwrap()
        .mount
        .clone()
        .ok_or_else(|| ApiErr::bad("請先選擇掛載的資料夾"))?;
    mount_path(&root, rel)
}
#[derive(Deserialize)]
pub struct ListQ {
    provider: String,
    #[serde(default)]
    parent: String,
    #[serde(default)]
    page: String,
}
pub async fn list(axum::extract::State(st): St, Who(w): Who, Query(q): Query<ListQ>) -> R {
    local(&w)?;
    let v = blocking(move || {
        if q.provider == "mount" {
            let p = mounted(&st, &q.parent)?;
            let mut files = Vec::new();
            for e in std::fs::read_dir(p)?.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if !crate::state::valid_name(&name)
                    || name == crate::trash::DIR
                    || crate::state::is_system_file(&name)
                {
                    continue;
                }
                let Ok(m) = e.metadata() else { continue };
                if e.path().is_symlink() || (!m.is_file() && !m.is_dir()) {
                    continue;
                }
                let rel = if q.parent.is_empty() {
                    name.clone()
                } else {
                    format!("{}/{}", q.parent.trim_end_matches('/'), name)
                };
                files.push(json!({"id":rel,"name":name,"dir":m.is_dir(),"size":m.len()}));
            }
            files.sort_by(|a, b| {
                b["dir"]
                    .as_bool()
                    .cmp(&a["dir"].as_bool())
                    .then_with(|| a["name"].as_str().cmp(&b["name"].as_str()))
            });
            return Ok(json!({"files":files}));
        }
        if q.provider != "google" {
            return Err(ApiErr::bad("不支援的儲存空間"));
        }
        let parent = if q.parent.is_empty() {
            "root"
        } else {
            id(&q.parent)?
        };
        let tok = access(&st)?;
        let a = agent();
        let url = format!(
            "{API}/files?q={}&fields={}&pageSize=100&orderBy=folder%2Cname_natural&spaces=drive{}",
            enc(&format!("trashed = false and '{parent}' in parents")),
            enc(&format!("nextPageToken,files({FIELDS})")),
            if q.page.is_empty() {
                String::new()
            } else {
                format!("&pageToken={}", enc(&q.page))
            }
        );
        let mut data = parse(bearer(&a, "GET", &url, &tok).call().map_err(ge)?)?;
        if let Some(files) = data["files"].as_array_mut() {
            for f in files {
                f["dir"] = json!(f["mimeType"] == FOLDER)
            }
        }
        Ok(data)
    })
    .await?;
    Ok(Json(v))
}
#[derive(Deserialize)]
pub struct FileQ {
    provider: String,
    id: String,
}
fn download_headers(name: &str, size: Option<u64>) -> Result<axum::http::HeaderMap, ApiErr> {
    let mut h = axum::http::HeaderMap::new();
    h.insert(
        header::CONTENT_TYPE,
        "application/octet-stream".parse().unwrap(),
    );
    h.insert(
        header::CONTENT_DISPOSITION,
        format!("attachment; filename*=UTF-8''{}", enc(name))
            .parse()
            .map_err(|_| ApiErr::bad("無效檔名"))?,
    );
    h.insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    h.insert("x-content-type-options", "nosniff".parse().unwrap());
    h.insert("content-security-policy", "sandbox".parse().unwrap());
    if let Some(n) = size {
        h.insert(header::CONTENT_LENGTH, n.to_string().parse().unwrap());
    }
    Ok(h)
}
pub async fn download(
    axum::extract::State(st): St,
    Who(w): Who,
    Query(q): Query<FileQ>,
) -> Result<Response, ApiErr> {
    local(&w)?;
    let activity = st.activity();
    let (name, size, mut reader): (String, Option<u64>, Box<dyn Read + Send>) =
        blocking(move || {
            if q.provider == "mount" {
                let p = mounted(&st, &q.id)?;
                let m = p.metadata()?;
                if !m.is_file() {
                    return Err(ApiErr::bad("請選擇檔案"));
                }
                return Ok((
                    p.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                    Some(m.len()),
                    Box::new(std::fs::File::open(p)?) as Box<dyn Read + Send>,
                ));
            }
            if q.provider != "google" {
                return Err(ApiErr::bad("不支援的儲存空間"));
            }
            let id = id(&q.id)?;
            let tok = access(&st)?;
            let a = agent();
            let meta = parse(
                bearer(
                    &a,
                    "GET",
                    &format!("{API}/files/{id}?fields={}", enc(FIELDS)),
                    &tok,
                )
                .call()
                .map_err(ge)?,
            )?;
            let mime = meta["mimeType"].as_str().unwrap_or("");
            if mime.starts_with("application/vnd.google-apps.") {
                return Err(ApiErr::bad(
                    "Google 文件請使用 Drive 開啟（原生文件匯出尚未支援）",
                ));
            }
            let name = meta["name"].as_str().unwrap_or("download").to_string();
            let r = bearer(&a, "GET", &format!("{API}/files/{id}?alt=media"), &tok)
                .call()
                .map_err(ge)?;
            let size = r.header("Content-Length").and_then(|s| s.parse().ok());
            Ok((name, size, r.into_reader()))
        })
        .await?;
    let headers = download_headers(&name, size)?;
    let (tx, rx) = tokio::sync::mpsc::channel(4);
    tokio::task::spawn_blocking(move || {
        let _activity = activity;
        loop {
            let mut buf = vec![0u8; 256 * 1024];
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    buf.truncate(n);
                    if tx.blocking_send(Ok::<_, std::io::Error>(buf)).is_err() {
                        break;
                    }
                }
                Err(e) => {
                    let _ = tx.blocking_send(Err(e));
                    break;
                }
            }
        }
    });
    let stream =
        futures_util::stream::unfold(rx, |mut rx| async { rx.recv().await.map(|x| (x, rx)) });
    Ok((headers, Body::from_stream(stream)).into_response())
}
#[derive(Deserialize)]
pub struct UploadQ {
    provider: String,
    #[serde(default)]
    parent: String,
    name: String,
}
struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}
fn temp() -> Result<(Temp, std::fs::File), ApiErr> {
    let p = std::env::temp_dir().join(format!("homedrop-cloud-{}", crate::config::random_hex(16)));
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let f = opts.open(&p)?;
    Ok((Temp(p), f))
}
pub async fn upload(
    axum::extract::State(st): St,
    Who(w): Who,
    Query(q): Query<UploadQ>,
    req: Request,
) -> R {
    local(&w)?;
    if !crate::state::valid_name(&q.name) || q.name == crate::trash::DIR {
        return Err(ApiErr::bad("不合法的檔名"));
    }
    if q.provider != "google" && q.provider != "mount" {
        return Err(ApiErr::bad("不支援的儲存空間"));
    }
    let mount = if q.provider == "mount" {
        Some(mounted(&st, &q.parent)?)
    } else {
        if !q.parent.is_empty() {
            id(&q.parent)?;
        }
        if st.cloud.lock().unwrap().session.is_none() {
            return Err(ApiErr::unauthorized());
        }
        None
    };
    // Capture the account before staging data: a login change must never redirect an upload.
    let tok = if q.provider == "google" {
        let st = st.clone();
        Some(blocking(move || access(&st)).await?)
    } else {
        None
    };
    let _activity = st.activity();
    let (tmp, f) = temp()?;
    let mut f = tokio::fs::File::from_std(f);
    let mut stream = req.into_body().into_data_stream();
    let mut size = 0u64;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|_| ApiErr::bad("上傳中斷"))?;
        f.write_all(&chunk).await?;
        size += chunk.len() as u64;
    }
    f.flush().await?;
    drop(f);
    let v = blocking(move || {
        if let Some(p) = mount {
            let dest = p.join(&q.name);
            let mut opts = std::fs::OpenOptions::new();
            opts.create_new(true).write(true);
            let mut out = opts.open(&dest)?;
            let result = (|| {
                std::io::copy(&mut std::fs::File::open(&tmp.0)?, &mut out)?;
                out.flush()
            })();
            drop(out);
            if let Err(e) = result {
                let _ = std::fs::remove_file(&dest);
                return Err(e.into());
            }
            return Ok(json!({"ok":true,"name":q.name,"size":size}));
        }
        let tok = tok.ok_or_else(ApiErr::unauthorized)?;
        let a = agent();
        let parent = if q.parent.is_empty() {
            "root"
        } else {
            &q.parent
        };
        let meta = json!({"name":q.name,"parents":[parent]});
        let r = bearer(
            &a,
            "POST",
            &format!("{UPLOAD}?uploadType=resumable&fields={}", enc(FIELDS)),
            &tok,
        )
        .set("X-Upload-Content-Type", "application/octet-stream")
        .set("X-Upload-Content-Length", &size.to_string())
        .send_json(meta)
        .map_err(ge)?;
        let loc = r
            .header("Location")
            .filter(|x| x.starts_with("https://www.googleapis.com/upload/drive/v3/files?"))
            .ok_or_else(|| ApiErr::internal("Google 未提供有效上傳工作階段"))?
            .to_string();
        let file = std::fs::File::open(&tmp.0)?;
        let r = bearer(&a, "PUT", &loc, &tok)
            .set("Content-Type", "application/octet-stream")
            .set("Content-Length", &size.to_string())
            .send(file)
            .map_err(ge)?;
        parse(r)
    })
    .await?;
    Ok(Json(v))
}
#[derive(Deserialize)]
pub struct FolderB {
    provider: String,
    #[serde(default)]
    parent: String,
    name: String,
}
pub async fn mkdir(axum::extract::State(st): St, Who(w): Who, Json(b): Json<FolderB>) -> R {
    local(&w)?;
    if !crate::state::valid_name(&b.name) || b.name == crate::trash::DIR {
        return Err(ApiErr::bad("不合法的資料夾名稱"));
    }
    let v = blocking(move || {
        if b.provider == "mount" {
            let p = mounted(&st, &b.parent)?;
            std::fs::create_dir(p.join(&b.name))?;
            return Ok(json!({"ok":true}));
        }
        if b.provider != "google" {
            return Err(ApiErr::bad("不支援的儲存空間"));
        }
        let parent = if b.parent.is_empty() {
            "root"
        } else {
            id(&b.parent)?
        };
        let tok = access(&st)?;
        let a = agent();
        parse(
            bearer(
                &a,
                "POST",
                &format!("{API}/files?fields={}", enc(FIELDS)),
                &tok,
            )
            .send_json(json!({"name":b.name,"mimeType":FOLDER,"parents":[parent]}))
            .map_err(ge)?,
        )
    })
    .await?;
    Ok(Json(v))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn oauth_pkce() {
        let u = auth_url(
            "abc.apps.googleusercontent.com",
            "http://127.0.0.1:12345/callback",
            "abc",
            "test",
        );
        assert!(u.starts_with("https://accounts.google.com/"));
        assert!(u.contains("code_challenge_method=S256"));
        assert!(!u.contains("code_verifier"));
        assert_eq!(
            query("state=a%2Bb&code=hello%20world", "state").as_deref(),
            Some("a+b")
        );
        assert!(u.contains(&enc(SCOPE)));
    }
    #[test]
    fn path_and_id_validation() {
        assert!(valid_id("abc_123-foo"));
        assert!(!valid_id("a/b?x=1"));
        let root =
            std::env::temp_dir().join(format!("hd-cloud-test-{}", crate::config::random_hex(8)));
        std::fs::create_dir(&root).unwrap();
        let root = root.canonicalize().unwrap();
        std::fs::create_dir(root.join("test")).unwrap();
        assert!(mount_path(&root, "test").is_ok());
        assert!(mount_path(&root, "../").is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("/", &root.join("escape")).unwrap();
            assert!(mount_path(&root, "escape").is_err());
        }
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn download_is_attachment() {
        let h = download_headers("test\n.html", Some(10)).unwrap();
        assert!(
            h[header::CONTENT_DISPOSITION]
                .to_str()
                .unwrap()
                .contains("%0A")
        );
        assert_eq!(h[header::CONTENT_TYPE], "application/octet-stream");
    }
    #[test]
    fn local_admin_only() {
        let w = crate::auth::Ident::anonymous();
        assert!(local(&w).is_err());
    }
    #[tokio::test]
    async fn mounted_round_trip_and_no_overwrite() {
        use axum::extract::State;
        let root =
            std::env::temp_dir().join(format!("hd-cloud-test-{}", crate::config::random_hex(8)));
        std::fs::create_dir(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let app = std::sync::Arc::new(AppState::new(crate::config::Config::default()));
        app.cloud.lock().unwrap().mount = Some(root.clone());
        let mut w = crate::auth::Ident::anonymous();
        w.role = Some(crate::config::Role::Admin);
        w.local = true;
        let who = || Who(w.clone());
        let _ = mkdir(
            State(app.clone()),
            who(),
            Json(FolderB {
                provider: "mount".into(),
                parent: "".into(),
                name: "照片".into(),
            }),
        )
        .await
        .unwrap();
        let q = || {
            Query(UploadQ {
                provider: "mount".into(),
                parent: "照片".into(),
                name: "測試.txt".into(),
            })
        };
        let make_req = || Request::new(Body::from("hello cloud"));
        let _ = upload(State(app.clone()), who(), q(), make_req())
            .await
            .unwrap();
        assert_eq!(
            std::fs::read(root.join("照片/測試.txt")).unwrap(),
            b"hello cloud"
        );
        assert_eq!(
            upload(
                State(app.clone()),
                who(),
                q(),
                Request::new(Body::from("overwritten"))
            )
            .await
            .unwrap_err()
            .0,
            StatusCode::CONFLICT
        );
        let Json(v) = list(
            State(app.clone()),
            who(),
            Query(ListQ {
                provider: "mount".into(),
                parent: "照片".into(),
                page: "".into(),
            }),
        )
        .await
        .unwrap();
        assert_eq!(v["files"][0]["name"], "測試.txt");
        let resp = download(
            State(app.clone()),
            who(),
            Query(FileQ {
                provider: "mount".into(),
                id: "照片/測試.txt".into(),
            }),
        )
        .await
        .unwrap();
        let bytes = axum::body::to_bytes(resp.into_body(), 1024).await.unwrap();
        assert_eq!(&bytes[..], b"hello cloud");
        assert!(
            list(
                State(app.clone()),
                Who(crate::auth::Ident::anonymous()),
                Query(ListQ {
                    provider: "mount".into(),
                    parent: "".into(),
                    page: "".into()
                })
            )
            .await
            .is_err()
        );
        assert!(
            list(
                State(app),
                who(),
                Query(ListQ {
                    provider: "mount".into(),
                    parent: "../".into(),
                    page: "".into()
                })
            )
            .await
            .is_err()
        );
        std::fs::remove_dir_all(root).unwrap();
    }
    #[tokio::test]
    async fn oauth_callback_rejects_wrong_state_then_accepts_match() {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let addr = listener.local_addr().unwrap();
        let task = tokio::spawn(async move { callback(listener, "expected").await });
        for (state, expected) in [("wrong", "400"), ("expected", "200")] {
            let mut conn = tokio::net::TcpStream::connect(addr).await.unwrap();
            conn.write_all(format!("GET /callback?state={state}&code=test%2Bcode HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").as_bytes()).await.unwrap();
            let mut resp = Vec::new();
            conn.read_to_end(&mut resp).await.unwrap();
            assert!(String::from_utf8_lossy(&resp).starts_with(&format!("HTTP/1.1 {expected}")));
        }
        assert_eq!(task.await.unwrap().unwrap(), "test+code");
    }
}
