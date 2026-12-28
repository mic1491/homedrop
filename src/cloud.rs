//! Google Drive (desktop OAuth + PKCE) and locally mounted folders.
//! User tokens remain in process memory, never in config, diagnostics or web storage.
//! A private packaged desktop client can be provisioned as a separate app resource.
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
    backup: Option<BackupJob>,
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
    #[serde(default)]
    client_id: String,
    #[serde(default)]
    client_secret: String,
    #[serde(default)]
    remember: bool,
}
const OAUTH_RESOURCE: &str = "google-oauth.json";
fn valid_credentials(b: &Credentials) -> bool {
    let client = b.client_id.trim();
    client.len() <= 255
        && client.ends_with(".apps.googleusercontent.com")
        && client.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        && b.client_secret.len() <= 512
}
fn read_packaged_credentials(exe: &Path) -> Option<Credentials> {
    let dir = exe.parent()?;
    let path = if cfg!(target_os = "macos") { dir.join("../Resources").join(OAUTH_RESOURCE) } else { dir.join(OAUTH_RESOURCE) };
    if std::fs::metadata(&path).ok()?.len() > 8192 { return None; }
    let b: Credentials = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    (valid_credentials(&b) && !b.client_secret.is_empty()).then_some(b)
}
fn packaged_credentials() -> Option<Credentials> {
    read_packaged_credentials(&std::env::current_exe().ok()?)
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
        if st.cfg.read().unwrap().remember_google && v["refresh_token"].as_str().is_some() {
            if let Some(r)=s.refresh.as_deref(){if let Err(e)=crate::keychain::save(r){c.error=Some(format!("無法更新登入記憶：{e}"));}}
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
    let remembered=st.cfg.read().unwrap().remember_google;
    let c = st.cloud.lock().unwrap();
    Ok(Json(
        json!({"remembered":remembered,"remember_available":cfg!(target_os="macos")&&packaged_credentials().is_some(),"connected":c.session.is_some(),"email":c.session.as_ref().map(|s|&s.email),"pending":c.pending.is_some(),"error":c.error,"mount":c.mount.as_ref().map(|p|p.to_string_lossy()),"scope":SCOPE,"oauth_ready":packaged_credentials().is_some()}),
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
    // Bundled client stays on the backend and is never returned by the status API.
    let bundled=b.client_id.trim().is_empty() && b.client_secret.is_empty();
    let remember=b.remember && bundled && cfg!(target_os="macos");
    if b.remember && !remember {return Err(ApiErr::bad("只有 macOS 內建 OAuth 憑證支援登入記憶"));}
    let b = if bundled {
        packaged_credentials().ok_or_else(|| ApiErr::bad("這個版本尚未設定 Google Drive 登入憑證"))?
    } else { b };
    if !valid_credentials(&b) {
        return Err(ApiErr::bad("請輸入 Google Cloud 的桌面應用程式 OAuth Client ID"));
    }
    let client = b.client_id.trim().to_string();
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
        if c.session.is_some() || st.cfg.read().unwrap().remember_google {
            return Err(ApiErr::bad("請先中斷目前的 Google 帳號"));
        }
        c.pending = Some(state.clone());
        c.error = None;
    }
    let url = auth_url(&client, &redirect, &state, &verifier);
    let st2 = st.clone();
    tokio::spawn(async move {
        let result =
            tokio::time::timeout(Duration::from_secs(600), callback(listener, &state)).await;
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
        let _=blocking(move ||{
            let mut c=st2.cloud.lock().unwrap();
            if c.pending.as_deref()!=Some(&state){return Ok(());}
            c.pending=None;
            match result{
                Ok(s)=>{
                    c.error=None;
                    if remember {
                        let saved=s.refresh.as_deref().ok_or_else(||"Google 未提供可記憶的憑證".to_string()).and_then(crate::keychain::save);
                        match saved {
                            Ok(())=>{if st2.update(|cfg|{cfg.remember_google=true;Ok(())}).is_err(){
                                let _=crate::keychain::forget(); c.error=Some("登入成功，但無法儲存記憶設定".into());
                            }},
                            Err(e)=>c.error=Some(format!("登入成功，但未記憶：{e}"))
                        }
                    }
                    c.session=Some(s);
                }
                Err(e)=>c.error=Some(e.1)
            }
            Ok(())
        }).await;
    });
    crate::desktop::open_url(&url);
    Ok(Json(json!({"pending":true,"auth_url":url})))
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
    blocking(move||{
        let mut c=st.cloud.lock().unwrap();
        if st.cfg.read().unwrap().remember_google {
            // If deletion fails, leave the setting/session intact and show a clear error.
            crate::keychain::forget().map_err(ApiErr::bad)?;
            st.update(|cfg|{cfg.remember_google=false;Ok(())})?;
        }
        c.pending=None;c.session=None;
        if let Some(j)=c.backup.as_mut(){j.enabled=false;j.message="Google Drive 已中斷".into();}
        c.error=None;
        Ok(Json(json!({"ok":true})))
    }).await
}
pub fn spawn_restore(st:std::sync::Arc<AppState>){
    if !st.cfg.read().unwrap().remember_google{return}
    let generation=crate::config::random_hex(16);
    st.cloud.lock().unwrap().pending=Some(generation.clone());
    tokio::task::spawn_blocking(move||{
        let result=(||->Result<Session,ApiErr>{
            let b=packaged_credentials().ok_or_else(||ApiErr::bad("找不到內建 Google 登入憑證"))?;
            let refresh=crate::keychain::load().map_err(ApiErr::bad)?.ok_or_else(||ApiErr::bad("找不到 Google 登入記憶"))?;
            let v=token_request(&[("grant_type","refresh_token"),("refresh_token",&refresh),("client_id",&b.client_id),("client_secret",&b.client_secret)])?;
            let mut s=Session{generation:generation.clone(),client_id:b.client_id,secret:b.client_secret,access:String::new(),refresh:Some(refresh),expires:Instant::now(),email:String::new()};
            update_token(&mut s,&v)?;
            let about=parse(bearer(&agent(),"GET",&format!("{API}/about?fields=user(emailAddress%2CdisplayName)"),&s.access).call().map_err(ge)?)?;
            s.email=about["user"]["emailAddress"].as_str().or(about["user"]["displayName"].as_str()).unwrap_or("Google Drive").into();
            Ok(s)
        })();
        let mut c=st.cloud.lock().unwrap();
        if c.pending.as_deref()!=Some(&generation){return}
        c.pending=None;
        match result {Ok(s)=>{c.session=Some(s);c.error=None},Err(_)=>{c.error=Some("無法恢復 Google 登入，請清除登入記憶後重新連線。".into());}}
    });
}
pub async fn pick_mount(axum::extract::State(st): St, Who(w): Who) -> R {
    local(&w)?;
    let p = blocking(|| crate::desktop::pick_folder().map_err(|e| { crate::diag::error(format!("選擇資料夾視窗開不起來：{e}")); ApiErr::internal("選擇視窗開不起來") })).await?;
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
pub struct CloudSearchQ { provider:String, q:String }
fn escape_drive_query(q:&str)->String{q.replace('\\',"\\\\").replace('\'',"\\'")}
pub async fn search(axum::extract::State(st):St,Who(w):Who,Query(q):Query<CloudSearchQ>)->R {
    local(&w)?;
    let needle=q.q.trim().to_string();
    if needle.is_empty() || needle.chars().count()>200{return Err(ApiErr::bad("請輸入 1 至 200 個字"))}
    blocking(move||{
        if q.provider=="google" {
            let tok=access(&st)?;
            let url=format!("{API}/files?q={}&fields={}&pageSize=100&spaces=drive",
                enc(&format!("trashed = false and name contains '{}'",escape_drive_query(&needle))),
                enc(&format!("nextPageToken,incompleteSearch,files({FIELDS})")));
            let mut d=parse(bearer(&agent(),"GET",&url,&tok).call().map_err(ge)?)?;
            if let Some(fs)=d["files"].as_array_mut(){for f in fs{f["dir"]=json!(f["mimeType"]==FOLDER);}}
            let partial=d["nextPageToken"].as_str().is_some_and(|s|!s.is_empty())||d["incompleteSearch"]==true;
            return Ok(Json(json!({"files":d["files"],"partial":partial})))
        }
        if q.provider!="mount"{return Err(ApiErr::bad("不支援的儲存空間"))}
        let root=mounted(&st,"")?.canonicalize()?;
        let start=Instant::now();let mut dirs=vec![root.clone()];let mut files=vec![];let mut partial=false;let mut count=0;
        let needle=needle.to_lowercase();
        'scan:while let Some(dir)=dirs.pop(){
            if !dir.canonicalize().is_ok_and(|p|p==dir&&p.starts_with(&root)){partial=true;continue;}
            let Ok(entries)=std::fs::read_dir(dir) else {partial=true;continue};
            for e in entries {
                count+=1;
                if count>100_000||files.len()>=200||start.elapsed()>Duration::from_secs(6){partial=true;break 'scan}
                let Ok(e)=e else {partial=true;continue};
                let name=e.file_name();let Some(name)=name.to_str()else{continue};
                if name.starts_with('.')||name==crate::trash::DIR||crate::state::is_system_file(name)||!crate::state::valid_name(name){continue}
                let Ok(t)=e.file_type()else{partial=true;continue};if t.is_symlink(){continue;}
                if t.is_dir(){dirs.push(e.path())}
                if (t.is_file()||t.is_dir())&&name.to_lowercase().contains(&needle){
                    let path=e.path();let Ok(rel)=path.strip_prefix(&root)else{continue};
                    files.push(json!({"id":rel.to_string_lossy().replace(std::path::MAIN_SEPARATOR,"/"),"name":name,"dir":t.is_dir(),"size":e.metadata().map(|m|m.len()).unwrap_or(0)}));
                }
            }
        }
        Ok(Json(json!({"files":files,"partial":partial})))
    }).await
}
#[derive(Deserialize)]
pub struct FileQ {
    provider: String,
    id: String,
}
// Keep preview responses raster-only: never render arbitrary uploaded HTML/SVG.
fn photo_mime(name: &str) -> Option<&'static str> {
    match name.rsplit_once('.')?.1.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" | "jpe" => Some("image/jpeg"),
        "png" => Some("image/png"),
        "webp" => Some("image/webp"),
        "gif" => Some("image/gif"),
        "heic" => Some("image/heic"),
        "heif" => Some("image/heif"),
        "avif" => Some("image/avif"),
        "tif" | "tiff" => Some("image/tiff"),
        "bmp" => Some("image/bmp"),
        _ => None,
    }
}
fn upload_mime(name:&str)->&'static str {
    photo_mime(name).unwrap_or_else(||match name.rsplit_once('.').map(|x|x.1.to_ascii_lowercase()).as_deref(){
        Some("mp4"|"m4v")=>"video/mp4",Some("mov")=>"video/quicktime",Some("webm")=>"video/webm",
        Some("3gp")=>"video/3gpp",_=>"application/octet-stream"
    })
}
fn trusted_thumbnail(url: &str) -> bool {
    // Do not follow redirects or forward OAuth credentials to arbitrary URLs.
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let Some((host, _)) = rest.split_once('/') else { return false };
    matches!(host, "lh3.googleusercontent.com" | "lh4.googleusercontent.com" |
        "lh5.googleusercontent.com" | "lh6.googleusercontent.com" | "drive.google.com" |
        "drive.usercontent.google.com")
}
const MAX_PHOTO_BYTES: u64 = 32 * 1024 * 1024;
fn photo_bytes(reader: impl Read, max: u64) -> Result<Vec<u8>, ApiErr> {
    let mut data = Vec::new();
    reader.take(max + 1).read_to_end(&mut data)?;
    if data.len() as u64 > max { return Err(ApiErr::bad("圖片太大，請下載原始檔")); }
    Ok(data)
}
fn raster_jpeg(data: &[u8], size: u32) -> Result<Vec<u8>, ApiErr> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(data))
        .with_guessed_format().map_err(|_| ApiErr::bad("無法識別圖片格式"))?;
    if !matches!(reader.format(), Some(image::ImageFormat::Jpeg | image::ImageFormat::Png |
        image::ImageFormat::Gif | image::ImageFormat::WebP)) {
        return Err(ApiErr::bad("此圖片格式無法預覽，請下載原始檔"));
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits.max_alloc = Some(192 * 1024 * 1024);
    reader.limits(limits);
    let mut img = reader.decode().map_err(|_| ApiErr::bad("無法解碼圖片，請下載原始檔"))?;
    // Apply EXIF orientation for phone photos before resizing.
    if let Ok(exif) = exif::Reader::new().read_from_container(&mut std::io::Cursor::new(data)) {
        if let Some(o) = exif.get_field(exif::Tag::Orientation, exif::In::PRIMARY).and_then(|f| f.value.get_uint(0)) {
            img = match o { 2=>img.fliph(), 3=>img.rotate180(), 4=>img.flipv(),
                5=>img.rotate90().fliph(), 6=>img.rotate90(), 7=>img.rotate270().fliph(),
                8=>img.rotate270(), _=>img };
        }
    }
    if img.width() > size || img.height() > size { img = img.thumbnail(size, size); }
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 83)
        .encode_image(&img.to_rgb8()).map_err(|_| ApiErr::internal("預覽產生失敗"))?;
    Ok(out)
}
#[derive(Deserialize)]
pub struct PreviewQ {
    provider: String,
    id: String,
    #[serde(default)]
    large: bool,
}
pub async fn preview(axum::extract::State(st): St, Who(w): Who, Query(q): Query<PreviewQ>) -> Result<Response, ApiErr> {
    local(&w)?;
    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(3);
    let _slot = SLOTS.acquire().await.map_err(|_| ApiErr::internal("預覽暫時無法使用"))?;
    let size = if q.large { 1920 } else { 320 };
    let bytes = blocking(move || {
        if q.provider == "mount" {
            let p = mounted(&st, &q.id)?;
            if !p.is_file() || photo_mime(&p.to_string_lossy()).is_none() { return Err(ApiErr::bad("不支援的圖片格式")); }
            return raster_jpeg(&photo_bytes(std::fs::File::open(p)?, MAX_PHOTO_BYTES)?, size);
        }
        if q.provider != "google" { return Err(ApiErr::bad("不支援的儲存空間")); }
        let id = id(&q.id)?;
        let tok = access(&st)?;
        let a = agent();
        let meta = parse(bearer(&a, "GET", &format!("{API}/files/{id}?fields={}", enc("name,mimeType,thumbnailLink,size")), &tok).call().map_err(ge)?)?;
        let mime = meta["mimeType"].as_str().unwrap_or("");
        let name = meta["name"].as_str().unwrap_or("");
        if !mime.starts_with("image/") && !(mime == "application/octet-stream" && photo_mime(name).is_some()) {
            return Err(ApiErr::bad("不支援的圖片格式"));
        }
        let thumb = || -> Option<Vec<u8>> {
            let link = meta["thumbnailLink"].as_str().filter(|u| trusted_thumbnail(u))?;
            let r = bearer(&a, "GET", link, &tok).call().ok()?;
            if r.status() != 200 { return None; }
            raster_jpeg(&photo_bytes(r.into_reader(), 5 * 1024 * 1024).ok()?, size).ok()
        };
        if !q.large { if let Some(b) = thumb() { return Ok(b); } }
        // Old uploads may have only octet-stream metadata, so use inspected image bytes.
        let original = || -> Result<Vec<u8>, ApiErr> {
            let r = bearer(&a, "GET", &format!("{API}/files/{id}?alt=media"), &tok).call().map_err(ge)?;
            raster_jpeg(&photo_bytes(r.into_reader(), MAX_PHOTO_BYTES)?, size)
        };
        match original() {
            Ok(b) => Ok(b),
            Err(e) => thumb().ok_or(e),
        }
    }).await?;
    Ok(([(header::CONTENT_TYPE, "image/jpeg"), (header::CACHE_CONTROL, "no-store"),
        (header::HeaderName::from_static("x-content-type-options"), "nosniff"),
        (header::HeaderName::from_static("cross-origin-resource-policy"), "same-origin")], bytes).into_response())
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
// One-way photo backup. Nothing is transmitted before a local administrator
// selects a share + Drive destination and starts the job. No deletes or overwrites.
#[derive(Clone)]
struct BackupJob {
    id: String, generation: String, share: String, root: PathBuf,
    parent: String, account: String, automatic: bool, enabled: bool,
    running: bool, next: Instant, uploaded: usize, skipped: usize, failed: usize,
    message: String,
    seen: std::collections::HashSet<String>,
}
impl BackupJob {
    fn view(&self) -> Value {
        json!({"share":self.share,"parent":self.parent,"account":self.account,
            "automatic":self.automatic,"enabled":self.enabled,"running":self.running,
            "uploaded":self.uploaded,"skipped":self.skipped,"failed":self.failed,"message":self.message})
    }
}
#[derive(Deserialize)]
pub struct BackupStart { share: String, #[serde(default)] parent: String, #[serde(default)] automatic: bool }
pub async fn backup_status(axum::extract::State(st): St, Who(w): Who) -> R {
    local(&w)?;
    let shares: Vec<_> = st.cfg.read().unwrap().shares.iter().map(|s|s.name.clone()).collect();
    let c = st.cloud.lock().unwrap();
    Ok(Json(json!({"shares":shares,"job":c.backup.as_ref().map(BackupJob::view)})))
}
pub async fn backup_start(axum::extract::State(st): St, Who(w): Who, Json(b): Json<BackupStart>) -> R {
    local(&w)?;
    let root = {
        let cfg = st.cfg.read().unwrap();
        if crate::license::active(&cfg).is_none() { return Err(ApiErr::forbidden()); }
        cfg.share(&b.share).ok_or_else(ApiErr::not_found)?.path.canonicalize()?
    };
    if !root.is_dir() { return Err(ApiErr::bad("來源資料夾不存在")); }
    let parent = if b.parent.is_empty() { "root".to_string() } else { id(&b.parent)?.to_string() };
    let mut c=st.cloud.lock().unwrap();
    if c.backup.as_ref().is_some_and(|j|j.running || j.enabled) { return Err(ApiErr::bad("請先停止目前的備份")); }
    let s=c.session.as_ref().ok_or_else(ApiErr::unauthorized)?;
    c.backup=Some(BackupJob{id:crate::config::random_hex(16),generation:s.generation.clone(),share:b.share,
        root,parent,account:s.email.clone(),automatic:b.automatic,enabled:true,running:false,
        next:Instant::now(),uploaded:0,skipped:0,failed:0,message:"等待備份".into(),seen:Default::default()});
    Ok(Json(json!({"ok":true})))
}
pub async fn backup_stop(axum::extract::State(st): St, Who(w): Who) -> R {
    local(&w)?;
    if let Some(j)=st.cloud.lock().unwrap().backup.as_mut() { j.enabled=false; j.message="已要求停止；目前傳輸完成後停止".into(); }
    Ok(Json(json!({"ok":true})))
}
fn backup_allowed(st: &AppState, j: &BackupJob) -> bool {
    let configured={
        let cfg=st.cfg.read().unwrap();
        crate::license::active(&cfg).is_some() && cfg.share(&j.share).and_then(|s|s.path.canonicalize().ok()).is_some_and(|p|p==j.root)
    };
    if !configured{return false;}
    let c=st.cloud.lock().unwrap();
    c.session.as_ref().is_some_and(|s| s.generation==j.generation) &&
        c.backup.as_ref().is_some_and(|x|x.id==j.id && x.enabled)
}
fn backup_key(s: &str) -> String { hex::encode(Sha256::digest(s.as_bytes())) }
fn backup_token(st: &AppState, j: &BackupJob) -> Result<String,ApiErr> {
    if !backup_allowed(st,j) { return Err(ApiErr::bad("備份已停止")); }
    let token=access(st)?;
    if !backup_allowed(st,j) { return Err(ApiErr::bad("備份已停止")); }
    Ok(token)
}
fn tagged_lookup(a:&ureq::Agent,tok:&str,parent:&str,key:&str) -> Result<Option<String>,ApiErr> {
    let q=format!("trashed = false and '{parent}' in parents and appProperties has {{ key='hdBackupKey' and value='{key}' }}");
    let url=format!("{API}/files?q={}&fields=files%28id%29&pageSize=1&spaces=drive",enc(&q));
    let v=parse(bearer(a,"GET",&url,tok).call().map_err(ge)?)?;
    Ok(v["files"].as_array().and_then(|fs|fs.first()).and_then(|f|f["id"].as_str()).filter(|x|valid_id(x)).map(str::to_string))
}
fn backup_folder(a:&ureq::Agent,tok:&str,parent:&str,name:&str,key:&str)->Result<String,ApiErr>{
    if let Some(found)=tagged_lookup(a,tok,parent,key)? { return Ok(found); }
    let v=parse(bearer(a,"POST",&format!("{API}/files?fields=id"),tok).send_json(
        json!({"name":name,"mimeType":FOLDER,"parents":[parent],"appProperties":{"hdBackupKey":key}})
    ).map_err(ge)?)?;
    v["id"].as_str().filter(|x|valid_id(x)).map(str::to_string).ok_or_else(||ApiErr::internal("無法取得備份資料夾"))
}
fn backup_candidates(root:&Path)->Result<Vec<PathBuf>,ApiErr>{
    let mut todo=vec![root.to_path_buf()];
    let mut files=Vec::new();
    while let Some(dir)=todo.pop(){
        for e in std::fs::read_dir(dir)? {
            let e=e?; let n=e.file_name(); let Some(n)=n.to_str() else {continue};
            if n.starts_with('.') || crate::state::is_system_file(n) || !crate::state::valid_name(n) {continue;}
            let t=e.file_type()?;
            if t.is_symlink(){continue}
            if t.is_dir(){todo.push(e.path());}
            else if t.is_file() && crate::media::is_media(n){files.push(e.path());}
        }
    }
    files.sort(); Ok(files)
}
fn backup_snapshot(path:&Path,root:&Path)->Result<(Temp,u64,String),ApiErr>{
    let p=path.canonicalize()?;
    if !p.starts_with(root) || p!=path || !p.is_file() {return Err(ApiErr::forbidden());}
    let before=p.metadata()?;
    let (tmp,mut out)=temp()?;
    let mut options=std::fs::OpenOptions::new(); options.read(true);
    #[cfg(unix)] {use std::os::unix::fs::OpenOptionsExt;options.custom_flags(libc::O_NOFOLLOW);}
    let mut file=options.open(&p)?;
    let mut sha=Sha256::new(); let mut buf=vec![0u8;1024*1024]; let mut n=0;
    loop {let len=file.read(&mut buf)?; if len==0{break;} sha.update(&buf[..len]);out.write_all(&buf[..len])?;n+=len as u64;}
    out.flush()?;
    let after=file.metadata()?;
    if before.len()!=n || after.len()!=n || before.modified()?!=after.modified()? {
        return Err(ApiErr::bad("檔案仍在變更，稍後重試"));
    }
    Ok((tmp,n,hex::encode(sha.finalize())))
}
/// 目前連接的帳號（識別用，不是 Email）；沒連接就是 None
pub fn account(st:&AppState)->Option<String>{
    st.cloud.lock().unwrap().session.as_ref().map(|s|s.generation.clone())
}
/// 打包好的 ZIP 上傳到「我的雲端硬碟」，維持私人
pub fn send_zip(st:&AppState,account_id:&str,name:&str,size:u64,data:impl Read)->Result<Value,ApiErr>{
    let same=||account(st).as_deref()==Some(account_id);
    if !same(){return Err(ApiErr::bad("Google 帳號已變更，請重新操作"));}
    let tok=access(st)?;
    if !same(){return Err(ApiErr::bad("Google 帳號已變更，請重新操作"));}
    let mime="application/zip";
    upload_reader(&agent(),&tok,UPLOAD,json!({"name":name,"parents":["root"],"mimeType":mime}),mime,size,data)
}
fn upload_staged(a:&ureq::Agent,tok:&str,meta:Value,mime:&str,size:u64,p:&Path)->Result<Value,ApiErr>{
    upload_reader(a,tok,UPLOAD,meta,mime,size,std::fs::File::open(p)?)
}
fn upload_reader(a:&ureq::Agent,tok:&str,base:&str,meta:Value,mime:&str,size:u64,data:impl Read)->Result<Value,ApiErr>{
    let r=bearer(a,"POST",&format!("{base}?uploadType=resumable&fields={}",enc(FIELDS)),tok)
        .set("X-Upload-Content-Type",mime).set("X-Upload-Content-Length",&size.to_string())
        .send_json(meta).map_err(ge)?;
    let loc=r.header("Location").filter(|x|x.strip_prefix(base).is_some_and(|rest|rest.starts_with('?')))
        .ok_or_else(||ApiErr::internal("Google 未提供有效上傳工作階段"))?.to_string();
    parse(bearer(a,"PUT",&loc,tok).set("Content-Type",mime).set("Content-Length",&size.to_string())
        .send(data).map_err(ge)?)
}
fn backup_run(st:&AppState,j:&mut BackupJob)->Result<(),ApiErr>{
    let root={
        let cfg=st.cfg.read().unwrap();
        if crate::license::active(&cfg).is_none(){return Err(ApiErr::forbidden());}
        cfg.share(&j.share).ok_or_else(ApiErr::not_found)?.path.canonicalize()?
    };
    if root!=j.root{return Err(ApiErr::bad("分享位置已更改，請重新設定備份"));}
    let paths=backup_candidates(&root)?;
    let a=agent();
    let source_key=backup_key(&format!("source|{}|{}",j.share,root.display()));
    let tok=backup_token(st,j)?;
    let base=backup_folder(&a,&tok,&j.parent,&format!("HomeDrop - {}",j.share),&source_key)?;
    let mut folders=std::collections::HashMap::new();
    folders.insert(String::new(),base);
    for p in paths {
        if !backup_allowed(st,j){return Err(ApiErr::bad("備份已停止"));}
        let md=p.metadata()?;
        let fp=crate::media::fingerprint(&p,&md);
        if j.seen.contains(&fp){j.skipped+=1;continue}
        if md.modified()?.elapsed().unwrap_or_default()<Duration::from_secs(10){
            j.failed+=1; j.message="有照片仍在寫入，請稍後重試".into();
            continue; // Do not copy files still being uploaded.
        }
        let rel=p.strip_prefix(&root).map_err(|_|ApiErr::forbidden())?;
        let parts:Vec<_>=rel.components().map(|p|p.as_os_str().to_string_lossy().into_owned()).collect();
        let (name,dirs)=parts.split_last().ok_or_else(ApiErr::not_found)?;
        let result=(|| -> Result<bool,ApiErr> {
            let (tmp,size,sha)=backup_snapshot(&p,&root)?;
            let key=backup_key(&format!("{source_key}|{}|{sha}",parts.join("/")));
            let tok=backup_token(st,j)?;
            let mut prefix=String::new();
            let mut parent=folders[""].clone();
            for d in dirs {
                prefix.push('/');prefix.push_str(d);
                let folder=if let Some(x)=folders.get(&prefix){x.clone()}else{
                    let fid=backup_folder(&a,&tok,&parent,d,&backup_key(&format!("{source_key}|folder|{prefix}")))?;
                    folders.insert(prefix.clone(),fid.clone());fid
                };
                parent=folder;
            }
            if tagged_lookup(&a,&tok,&parent,&key)?.is_some(){return Ok(false);}
            let tok=backup_token(st,j)?;
            let mime=upload_mime(name);
            let meta=json!({"name":name,"mimeType":mime,"parents":[parent],"appProperties":{"hdBackupKey":key}});
            upload_staged(&a,&tok,meta,mime,size,&tmp.0)?;
            Ok(true)
        })();
        match result {
            Ok(sent)=>{if sent{j.uploaded+=1;}else{j.skipped+=1;} if j.seen.len()<100_000{j.seen.insert(fp);}},
            Err(e)=>{ j.failed+=1; j.message=e.1.clone(); if e.0==StatusCode::BAD_GATEWAY||!backup_allowed(st,j){return Err(e);} }
        }
        if let Some(cur)=st.cloud.lock().unwrap().backup.as_mut().filter(|c|c.id==j.id){
            cur.uploaded=j.uploaded;cur.skipped=j.skipped;cur.failed=j.failed;
        }
    }
    Ok(())
}
pub fn spawn_backup(st:std::sync::Arc<AppState>){
    std::thread::Builder::new().name("cloud-backup".into()).spawn(move||loop{
        std::thread::sleep(Duration::from_secs(3));
        let job={
            let mut c=st.cloud.lock().unwrap();
            let generation=c.session.as_ref().map(|s|s.generation.clone());
            c.backup.as_mut().filter(|j|j.enabled&&!j.running&&j.next<=Instant::now()&&generation.as_deref()==Some(j.generation.as_str()))
                .map(|j|{j.running=true;j.uploaded=0;j.skipped=0;j.failed=0;j.message="正在備份".into();j.clone()})
        };
        if let Some(mut j)=job {
            let _activity=st.activity();
            let result=backup_run(&st,&mut j);
            let mut c=st.cloud.lock().unwrap();
            if let Some(cur)=c.backup.as_mut().filter(|x|x.id==j.id){
                cur.running=false;cur.uploaded=j.uploaded;cur.skipped=j.skipped;cur.failed=j.failed;cur.seen=j.seen;
                cur.enabled=cur.enabled&&cur.automatic&&result.is_ok();
                cur.next=Instant::now()+Duration::from_secs(300);
                cur.message=if !cur.enabled&&result.is_err(){result.err().unwrap().1}
                    else if cur.failed>0{format!("部分失敗：{}，請確認來源檔案",cur.failed)}
                    else if cur.enabled{"備份完成，下次 5 分鐘後".into()}else{"備份完成".into()};
                if cur.uploaded>0 || cur.failed>0 || (!cur.enabled && cur.message!="備份完成") {
                    crate::desktop::notify("HomeDrop 相簿備份", &format!("{} · 新增 {} · 失敗 {}",cur.message,cur.uploaded,cur.failed));
                }
            }
        }
    }).ok();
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
        let mime = upload_mime(&q.name);
        let meta = json!({"name":q.name,"parents":[parent],"mimeType":mime});
        upload_staged(&a,&tok,meta,mime,size,&tmp.0)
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
    fn backup_candidates_and_content_keys() {
        let root=std::env::temp_dir().join(format!("hd-backup-test-{}",crate::config::random_hex(8)));
        std::fs::create_dir_all(root.join("album")).unwrap();
        let root=root.canonicalize().unwrap();
        std::fs::write(root.join("album/photo.jpg"),b"test").unwrap();
        std::fs::write(root.join("secret.txt"),b"secret").unwrap();
        #[cfg(unix)] std::os::unix::fs::symlink(root.join("secret.txt"),root.join("escape.jpg")).unwrap();
        let paths=backup_candidates(&root).unwrap();
        assert_eq!(paths,vec![root.join("album/photo.jpg")]);
        let (_tmp,n,sha)=backup_snapshot(&paths[0],&root).unwrap();
        assert_eq!(n,4);assert_eq!(sha,backup_key("test"));
        assert_ne!(backup_key("a"),backup_key("b"));
        std::fs::remove_dir_all(root).unwrap();
    }
    /// 假的 Drive：確認上傳內容完整、只用檔名和根目錄（不帶分享權限），中斷會回錯誤
    #[test]
    fn zip_upload_to_fake_drive() {
        fn serve(l:std::net::TcpListener,n:usize)->Vec<(String,Vec<u8>)>{
            let base=format!("http://{}/upload",l.local_addr().unwrap());
            (0..n).map(|i|{
                let (mut s,_)=l.accept().unwrap();
                let (mut head,mut b)=(Vec::new(),[0u8;1]);
                while !head.ends_with(b"\r\n\r\n"){s.read_exact(&mut b).unwrap();head.push(b[0]);}
                let head=String::from_utf8(head).unwrap();
                let len=head.lines().find_map(|l|l.to_ascii_lowercase().strip_prefix("content-length: ").map(|v|v.parse::<u64>().unwrap())).unwrap();
                let mut body=Vec::new();(&s).take(len).read_to_end(&mut body).unwrap();
                let reply=r#"{"name":"a.zip","webViewLink":"https://drive.google.com/x"}"#;
                let loc=if i==0{format!("Location: {base}?upload_id=1\r\n")}else{String::new()};
                let _=write!(s,"HTTP/1.1 200 OK\r\n{loc}Connection: close\r\nContent-Length: {}\r\n\r\n{reply}",reply.len());
                (head,body)
            }).collect()
        }
        struct Broken(usize);
        impl Read for Broken{fn read(&mut self,b:&mut [u8])->std::io::Result<usize>{if self.0==0{return Err(std::io::Error::other("已取消"));}let n=b.len().min(self.0);self.0-=n;Ok(n)}}
        let data=vec![7u8;300_000];
        for ok in [true,false]{
            let l=std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let base=format!("http://{}/upload",l.local_addr().unwrap());
            let t=std::thread::spawn(move||serve(l,2));
            let meta=json!({"name":"a.zip","parents":["root"],"mimeType":"application/zip"});
            let a=ureq::AgentBuilder::new().try_proxy_from_env(false).build();
            let r=if ok{upload_reader(&a,"tok",&base,meta.clone(),"application/zip",data.len() as u64,&data[..])}
                else{upload_reader(&a,"tok",&base,meta.clone(),"application/zip",data.len() as u64,Broken(1000))};
            drop(a);
            let got=t.join().unwrap();
            assert_eq!(serde_json::from_slice::<Value>(&got[0].1).unwrap(),meta);
            assert!(got.iter().all(|g|g.0.contains("Bearer tok")));
            if ok{assert_eq!(got[1].1,data);assert_eq!(r.unwrap()["name"],"a.zip");}
            else{assert!(r.is_err());assert!(got[1].1.len()<data.len());}
        }
    }
    #[test]
    fn photo_preview_is_bounded_raster() {
        let mut data = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(640, 480).write_to(&mut data, image::ImageFormat::Png).unwrap();
        let result = raster_jpeg(data.get_ref(), 320).unwrap();
        let resized = image::load_from_memory(&result).unwrap();
        assert_eq!((resized.width(), resized.height()), (320, 240));
        assert!(raster_jpeg(b"<svg onload='alert(1)'/>", 320).is_err());
        assert!(photo_bytes(&b"too long"[..], 3).is_err());
        assert_eq!(photo_mime("PHOTO.JPG"), Some("image/jpeg"));
        assert!(trusted_thumbnail("https://lh3.googleusercontent.com/a"));
        assert!(!trusted_thumbnail("https://lh3.googleusercontent.com.evil.com/a"));
        assert!(!trusted_thumbnail("https://lh3.googleusercontent.com@evil.com/a"));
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
