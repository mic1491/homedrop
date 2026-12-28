//! 資料夾 / 多選項目打包成 ZIP 下載，邊讀邊送（不先產生暫存檔，記憶體用量固定）。
//!
//!   POST /api/zip {"path": "/分享/資料夾", "names": ["a", "b"]}   names 省略 = 整個資料夾
//!     → {"url": "/api/zip/<token>/名稱.zip"}（10 分鐘內有效，可重複下載）
//!   GET  /api/zip/<token>/<名稱>.zip → 串流 ZIP
//!
//! 照片、影片、壓縮檔用「儲存」（不再壓縮，不吃 CPU）；文字類用 deflate。
//! 超過 4 GB 自動使用 Zip64。

use crate::api::{St, Who};
use crate::state::{ApiErr, is_system_file, resolve, valid_name};
use axum::Json;
use axum::body::Body;
use axum::extract::{Path as AxPath, State};
use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};
use chrono::{Datelike, Timelike};
use serde::Deserialize;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const TTL: Duration = Duration::from_secs(600);

/// 已檢查過權限的打包工作
#[derive(Clone)]
pub struct ZipJob {
    created: Instant,
    /// (實際路徑, ZIP 裡的名稱)
    items: Vec<(PathBuf, String)>,
    root: PathBuf,
    hide: bool,
    name: String,
    /// 第一次下載時要寫進活動紀錄的內容
    pending_log: Option<String>,
}

impl ZipJob {
    pub fn name(&self) -> &str {
        &self.name
    }
}

/// 打包前先算大小
#[derive(Default)]
pub struct Measure {
    pub files: u64,
    pub size: u64,
    /// 本身已壓縮、打包後不會變小的部分（ZIP 至少這麼大）
    pub fixed: u64,
}

/// 走訪規則要和 write_zip 一致
pub fn measure(job: &ZipJob) -> Measure {
    let mut m = Measure::default();
    let mut stack: Vec<PathBuf> = job.items.iter().map(|i| i.0.clone()).collect();
    while let Some(p) = stack.pop() {
        let Ok(lmd) = std::fs::symlink_metadata(&p) else { continue };
        let is_link = lmd.file_type().is_symlink();
        if is_link && !inside(&job.root, &p) {
            continue;
        }
        let Ok(md) = std::fs::metadata(&p) else { continue };
        if md.is_dir() {
            if !is_link {
                let rd = std::fs::read_dir(&p).into_iter().flatten().flatten();
                stack.extend(rd.filter(|e| !(job.hide && is_system_file(&e.file_name().to_string_lossy()))).map(|e| e.path()));
            }
            continue;
        }
        m.files += 1;
        m.size += md.len();
        if is_precompressed(&p.to_string_lossy()) {
            m.fixed += md.len();
        }
    }
    m
}

/// 這些格式本身已壓縮，再壓只浪費 CPU
pub fn is_precompressed(name: &str) -> bool {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    matches!(
        ext.as_str(),
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "heic" | "heif" | "avif" | "mp4" | "mov" | "m4v" | "mkv"
            | "webm" | "avi" | "wmv" | "flv" | "3gp" | "mp3" | "m4a" | "aac" | "ogg" | "opus" | "flac"
            | "zip" | "rar" | "7z" | "gz" | "tgz" | "bz2" | "xz" | "zst" | "dmg" | "iso" | "docx" | "xlsx"
            | "pptx" | "pages" | "numbers" | "key" | "apk" | "ipa" | "jar" | "epub" | "woff" | "woff2"
    )
}

#[derive(Deserialize)]
pub struct ZipReq {
    path: String,
    names: Option<Vec<String>>,
    /// 順便回報檔案數與大小（分享前要先提醒）
    #[serde(default)]
    measure: bool,
}

pub async fn create(State(st): St, Who(w): Who, Json(b): Json<ZipReq>) -> Result<Json<serde_json::Value>, ApiErr> {
    let (dir, hide) = {
        let cfg = st.cfg.read().unwrap();
        (resolve(&cfg, &w, &b.path)?, cfg.hide_system_files)
    };
    let root = std::fs::canonicalize(&dir.share.path)?;
    let (items, zip_name) = match &b.names {
        Some(names) if !names.is_empty() => {
            let mut items = Vec::new();
            for n in names {
                if !valid_name(n) {
                    return Err(ApiErr::bad(format!("名稱不合法：{n}")));
                }
                let r = {
                    let cfg = st.cfg.read().unwrap();
                    resolve(&cfg, &w, &format!("{}/{n}", b.path))?
                };
                items.push((r.path, n.clone()));
            }
            let base = dir.rel.last().cloned().unwrap_or_else(|| dir.share.name.clone());
            let zn = if names.len() == 1 { names[0].clone() } else { format!("{base}（{} 項）", names.len()) };
            (items, zn)
        }
        _ => {
            let name = dir.rel.last().cloned().unwrap_or_else(|| dir.share.name.clone());
            (vec![(dir.path.clone(), name.clone())], name)
        }
    };
    let mut out = json!({});
    if b.measure {
        let job = ZipJob { created: Instant::now(), items: items.clone(), root: root.clone(), hide, name: String::new(), pending_log: None };
        let m = tokio::task::spawn_blocking(move || measure(&job)).await.map_err(|e| ApiErr::internal(e.to_string()))?;
        out = json!({ "files": m.files, "size": m.size, "fixed": m.fixed });
    }
    let log = format!("{}/{}.zip", b.path.trim_end_matches('/'), zip_name);
    // 只是先看大小：等真的下載時再記
    let pending = b.measure.then(|| log.clone());
    if !b.measure {
        st.monitor.log(&w, "打包下載", log);
    }
    out["url"] = json!(register_logged(&st, items, root, hide, &zip_name, pending));
    Ok(Json(out))
}

/// 登記一個 ZIP 下載工作，回傳下載網址（相簿分享連結也用這個）
pub fn register(st: &crate::state::AppState, items: Vec<(PathBuf, String)>, root: PathBuf, hide: bool, zip_name: &str) -> String {
    register_logged(st, items, root, hide, zip_name, None)
}

fn register_logged(st: &crate::state::AppState, items: Vec<(PathBuf, String)>, root: PathBuf, hide: bool, zip_name: &str, pending_log: Option<String>) -> String {
    let token = crate::config::random_hex(16);
    {
        let mut jobs = st.zip_jobs.lock().unwrap();
        jobs.retain(|_, j| j.created.elapsed() < TTL);
        jobs.insert(token.clone(), ZipJob { created: Instant::now(), items, root, hide, name: zip_name.to_string(), pending_log });
    }
    let enc = percent_encoding::utf8_percent_encode(&format!("{zip_name}.zip"), percent_encoding::NON_ALPHANUMERIC).to_string();
    format!("/api/zip/{token}/{enc}")
}

/// 取出打包工作，並用現在的權限再檢查一次私人空間
pub fn take(st: &crate::state::AppState, w: &crate::auth::Ident, token: &str) -> Result<ZipJob, ApiErr> {
    let job = {
        let jobs = st.zip_jobs.lock().unwrap();
        jobs.get(token).filter(|j| j.created.elapsed() < TTL).cloned()
    }
    .ok_or_else(|| ApiErr::bad("下載連結已過期，請重新下載"))?;

    {
        let c=st.cfg.read().unwrap();
        for share in c.shares.iter().filter(|s|s.private){
            if let Ok(root)=share.path.canonicalize(){
                if crate::state::paths_overlap(&job.root,&root) && !w.can_see(share){return Err(ApiErr::forbidden());}
            }
        }
    }
    Ok(job)
}

pub async fn download(State(st): St, Who(w): Who, AxPath((token, name)): AxPath<(String, String)>) -> Result<Response, ApiErr> {
    let job = take(&st, &w, &token)?;
    if let Some(log) = st.zip_jobs.lock().unwrap().get_mut(&token).and_then(|j| j.pending_log.take()) {
        st.monitor.log(&w, "打包下載", log);
    }
    let (w, r) = tokio::io::duplex(256 * 1024);
    tokio::spawn(async move {
        if let Err(e) = write_zip(w, job).await {
            crate::diag::error(format!("ZIP 打包中斷：{e}"));
        }
    });
    let body = crate::api::with_activity(
        Body::from_stream(tokio_util::io::ReaderStream::with_capacity(r, 64 * 1024)),
        st.activity(),
    );
    let mut resp = body.into_response();
    let h = resp.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/zip"));
    let enc = percent_encoding::utf8_percent_encode(&name, percent_encoding::NON_ALPHANUMERIC);
    if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename*=UTF-8''{enc}")) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    Ok(resp)
}

/// 轉成 ZIP 的 DOS 日期時間（當地時間；只能表示 1980–2107 年）
fn dos_time(t: SystemTime) -> (u16, u16) {
    let d: chrono::DateTime<chrono::Local> = t.into();
    let y = d.year().clamp(1980, 2107) as u16;
    let date = ((y - 1980) << 9) | ((d.month() as u16) << 5) | d.day() as u16;
    let time = ((d.hour() as u16) << 11) | ((d.minute() as u16) << 5) | (d.second() as u16 / 2);
    (time, date)
}

/// 中央目錄需要的資訊
struct CdEntry {
    name: Vec<u8>,
    method: u16,
    time: u16,
    date: u16,
    crc: u32,
    csize: u64,
    usize: u64,
    offset: u64,
    dir: bool,
    zip64: bool,
}

const U32_MAX: u64 = 0xFFFF_FFFF;

/// 串流 ZIP 寫入器（支援 Zip64）。
/// 每個檔案先寫本地檔頭（大小填 0，flag bit 3），再寫資料，最後寫資料描述元（真正的 CRC 與大小）。
struct ZipStream<W> {
    w: W,
    offset: u64,
    entries: Vec<CdEntry>,
}

impl<W: tokio::io::AsyncWrite + Unpin> ZipStream<W> {
    async fn put(&mut self, b: &[u8]) -> std::io::Result<()> {
        self.w.write_all(b).await?;
        self.offset += b.len() as u64;
        Ok(())
    }

    async fn local_header(&mut self, e: &CdEntry) -> std::io::Result<()> {
        let mut h = Vec::with_capacity(30 + e.name.len() + 20);
        h.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        h.extend_from_slice(&(if e.zip64 { 45u16 } else { 20u16 }).to_le_bytes());
        h.extend_from_slice(&(0x0808u16).to_le_bytes()); // bit 3：資料描述元；bit 11：UTF-8 檔名
        h.extend_from_slice(&e.method.to_le_bytes());
        h.extend_from_slice(&e.time.to_le_bytes());
        h.extend_from_slice(&e.date.to_le_bytes());
        h.extend_from_slice(&0u32.to_le_bytes()); // CRC 之後在資料描述元提供
        let sz: u32 = if e.zip64 { 0xFFFF_FFFF } else { 0 };
        h.extend_from_slice(&sz.to_le_bytes());
        h.extend_from_slice(&sz.to_le_bytes());
        h.extend_from_slice(&(e.name.len() as u16).to_le_bytes());
        h.extend_from_slice(&(if e.zip64 { 20u16 } else { 0 }).to_le_bytes());
        h.extend_from_slice(&e.name);
        if e.zip64 {
            h.extend_from_slice(&1u16.to_le_bytes());
            h.extend_from_slice(&16u16.to_le_bytes());
            h.extend_from_slice(&[0u8; 16]);
        }
        self.put(&h).await
    }

    async fn add_dir(&mut self, name: String, mtime: SystemTime) -> std::io::Result<()> {
        let (time, date) = dos_time(mtime);
        let mut e = CdEntry {
            name: name.into_bytes(),
            method: 0,
            time,
            date,
            crc: 0,
            csize: 0,
            usize: 0,
            offset: self.offset,
            dir: true,
            zip64: false,
        };
        e.offset = self.offset;
        self.local_header(&e).await?;
        self.descriptor(&e).await?;
        self.entries.push(e);
        Ok(())
    }

    async fn add_file(
        &mut self,
        name: String,
        mtime: SystemTime,
        size_hint: u64,
        deflate: bool,
        mut file: tokio::fs::File,
    ) -> std::io::Result<()> {
        let (time, date) = dos_time(mtime);
        // 檔案接近 4 GB 時（保留餘裕，防止檔案在打包中變大）使用 Zip64
        let zip64 = size_hint >= U32_MAX - 64 * 1024 * 1024;
        let mut e = CdEntry {
            name: name.into_bytes(),
            method: if deflate { 8 } else { 0 },
            time,
            date,
            crc: 0,
            csize: 0,
            usize: 0,
            offset: self.offset,
            dir: false,
            zip64,
        };
        self.local_header(&e).await?;

        let mut hasher = crc32fast::Hasher::new();
        let mut buf = vec![0u8; 512 * 1024];
        let mut comp = deflate.then(|| flate2::Compress::new(flate2::Compression::fast(), false));
        let mut out = Vec::with_capacity(if deflate { 600 * 1024 } else { 0 });
        let start = self.offset;
        loop {
            let n = file.read(&mut buf).await?;
            let chunk = &buf[..n];
            hasher.update(chunk);
            e.usize += n as u64;
            match comp.as_mut() {
                None => {
                    if n == 0 {
                        break;
                    }
                    self.put(chunk).await?;
                }
                Some(c) => {
                    let flush = if n == 0 { flate2::FlushCompress::Finish } else { flate2::FlushCompress::None };
                    let mut input = chunk;
                    loop {
                        out.clear();
                        let before = c.total_in();
                        let st = c.compress_vec(input, &mut out, flush).map_err(std::io::Error::other)?;
                        input = &input[(c.total_in() - before) as usize..];
                        if !out.is_empty() {
                            let o = std::mem::take(&mut out);
                            self.put(&o).await?;
                            out = o;
                        }
                        if st == flate2::Status::StreamEnd || (input.is_empty() && flush == flate2::FlushCompress::None) {
                            break;
                        }
                    }
                    if n == 0 {
                        break;
                    }
                }
            }
        }
        e.crc = hasher.finalize();
        e.csize = self.offset - start;
        if !zip64 && (e.usize > U32_MAX || e.csize > U32_MAX) {
            return Err(std::io::Error::other("檔案在打包時變大到超過 4 GB"));
        }
        self.descriptor(&e).await?;
        self.entries.push(e);
        Ok(())
    }

    async fn descriptor(&mut self, e: &CdEntry) -> std::io::Result<()> {
        let mut d = Vec::with_capacity(24);
        d.extend_from_slice(&0x0807_4b50u32.to_le_bytes());
        d.extend_from_slice(&e.crc.to_le_bytes());
        if e.zip64 {
            d.extend_from_slice(&e.csize.to_le_bytes());
            d.extend_from_slice(&e.usize.to_le_bytes());
        } else {
            d.extend_from_slice(&(e.csize as u32).to_le_bytes());
            d.extend_from_slice(&(e.usize as u32).to_le_bytes());
        }
        self.put(&d).await
    }

    async fn finish(mut self) -> std::io::Result<()> {
        let cd_start = self.offset;
        let entries = std::mem::take(&mut self.entries);
        for e in &entries {
            let need_off = e.offset > U32_MAX;
            let mut extra = Vec::new();
            if e.zip64 || need_off {
                if e.zip64 {
                    extra.extend_from_slice(&e.usize.to_le_bytes());
                    extra.extend_from_slice(&e.csize.to_le_bytes());
                }
                if need_off {
                    extra.extend_from_slice(&e.offset.to_le_bytes());
                }
                let mut x = Vec::new();
                x.extend_from_slice(&1u16.to_le_bytes());
                x.extend_from_slice(&(extra.len() as u16).to_le_bytes());
                x.extend_from_slice(&extra);
                extra = x;
            }
            let ver: u16 = if e.zip64 || need_off { 45 } else { 20 };
            let mut h = Vec::with_capacity(46 + e.name.len() + extra.len());
            h.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            h.extend_from_slice(&((3u16 << 8) | ver).to_le_bytes()); // 3 = Unix
            h.extend_from_slice(&ver.to_le_bytes());
            h.extend_from_slice(&0x0808u16.to_le_bytes());
            h.extend_from_slice(&e.method.to_le_bytes());
            h.extend_from_slice(&e.time.to_le_bytes());
            h.extend_from_slice(&e.date.to_le_bytes());
            h.extend_from_slice(&e.crc.to_le_bytes());
            let (cs, us) = if e.zip64 { (0xFFFF_FFFF, 0xFFFF_FFFF) } else { (e.csize as u32, e.usize as u32) };
            h.extend_from_slice(&cs.to_le_bytes());
            h.extend_from_slice(&us.to_le_bytes());
            h.extend_from_slice(&(e.name.len() as u16).to_le_bytes());
            h.extend_from_slice(&(extra.len() as u16).to_le_bytes());
            h.extend_from_slice(&0u16.to_le_bytes()); // 註解
            h.extend_from_slice(&0u16.to_le_bytes()); // 磁碟
            h.extend_from_slice(&0u16.to_le_bytes()); // 內部屬性
            let attr: u32 = if e.dir { (0o40755 << 16) | 0x10 } else { 0o100644 << 16 };
            h.extend_from_slice(&attr.to_le_bytes());
            let off: u32 = if need_off { 0xFFFF_FFFF } else { e.offset as u32 };
            h.extend_from_slice(&off.to_le_bytes());
            h.extend_from_slice(&e.name);
            h.extend_from_slice(&extra);
            self.put(&h).await?;
        }
        let cd_size = self.offset - cd_start;
        let n = entries.len() as u64;
        if n >= 0xFFFF || cd_start > U32_MAX || cd_size > U32_MAX {
            // Zip64 結尾記錄 + 定位器
            let z64_start = self.offset;
            let mut r = Vec::new();
            r.extend_from_slice(&0x0606_4b50u32.to_le_bytes());
            r.extend_from_slice(&44u64.to_le_bytes());
            r.extend_from_slice(&((3u16 << 8) | 45).to_le_bytes());
            r.extend_from_slice(&45u16.to_le_bytes());
            r.extend_from_slice(&0u32.to_le_bytes());
            r.extend_from_slice(&0u32.to_le_bytes());
            r.extend_from_slice(&n.to_le_bytes());
            r.extend_from_slice(&n.to_le_bytes());
            r.extend_from_slice(&cd_size.to_le_bytes());
            r.extend_from_slice(&cd_start.to_le_bytes());
            r.extend_from_slice(&0x0706_4b50u32.to_le_bytes());
            r.extend_from_slice(&0u32.to_le_bytes());
            r.extend_from_slice(&z64_start.to_le_bytes());
            r.extend_from_slice(&1u32.to_le_bytes());
            self.put(&r).await?;
        }
        let mut end = Vec::new();
        end.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        end.extend_from_slice(&[0u8; 4]);
        let n16 = n.min(0xFFFF) as u16;
        end.extend_from_slice(&n16.to_le_bytes());
        end.extend_from_slice(&n16.to_le_bytes());
        end.extend_from_slice(&(cd_size.min(U32_MAX) as u32).to_le_bytes());
        end.extend_from_slice(&(cd_start.min(U32_MAX) as u32).to_le_bytes());
        end.extend_from_slice(&0u16.to_le_bytes());
        self.put(&end).await?;
        self.w.flush().await?;
        self.w.shutdown().await
    }
}

/// 回傳讀不到而略過的檔案數
pub async fn write_zip<W: tokio::io::AsyncWrite + Unpin>(w: W, job: ZipJob) -> std::io::Result<usize> {
    let mut skipped = 0;
    let mut zw = ZipStream { w, offset: 0, entries: Vec::new() };
    // 用堆疊走訪，不遞迴（很深的資料夾也不會爆）
    let mut stack: Vec<(PathBuf, String)> = job.items.into_iter().rev().collect();
    while let Some((path, arc)) = stack.pop() {
        let Ok(lmd) = tokio::fs::symlink_metadata(&path).await else { continue };
        let is_link = lmd.file_type().is_symlink();
        if is_link && !inside(&job.root, &path) {
            continue; // 指到分享外面的連結
        }
        let Ok(md) = tokio::fs::metadata(&path).await else { continue };
        let mtime = md.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        if md.is_dir() {
            if is_link {
                continue; // 不跟隨資料夾連結，避免無限迴圈
            }
            let mut children = Vec::new();
            let mut rd = tokio::fs::read_dir(&path).await?;
            while let Some(e) = rd.next_entry().await? {
                let n = e.file_name().to_string_lossy().into_owned();
                if job.hide && is_system_file(&n) {
                    continue;
                }
                children.push((e.path(), format!("{arc}/{n}")));
            }
            if children.is_empty() {
                zw.add_dir(format!("{arc}/"), mtime).await?; // 保留空資料夾
            }
            children.sort_by(|a, b| b.1.cmp(&a.1));
            stack.extend(children);
            continue;
        }
        let file = match tokio::fs::File::open(&path).await {
            Ok(f) => f,
            Err(e) => {
                crate::diag::error(format!("ZIP 略過 {}: {e}", path.display()));
                skipped += 1;
                continue;
            }
        };
        let deflate = !is_precompressed(&arc) && md.len() >= 64;
        zw.add_file(arc, mtime, md.len(), deflate, file).await?;
    }
    zw.finish().await?;
    Ok(skipped)
}

fn inside(root: &Path, p: &Path) -> bool {
    std::fs::canonicalize(p).is_ok_and(|c| c.starts_with(root))
}
