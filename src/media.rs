//! 照片與影片：縮圖、拍攝日期、內容雜湊（偵測重複）。
//!
//! 記憶體：JPEG 直接用「縮小解碼」（1/2、1/4、1/8），4800 萬畫素的照片也只解出幾百萬畫素；
//! 同時最多 3 張在產生縮圖。HEIC、影片、PDF 交給系統（macOS Quick Look / Windows WIC）在另一個行程處理。
//! 縮圖存成 JPEG 快取在設定資料夾，檔案改了（大小或修改時間不同）就重新產生。

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, UNIX_EPOCH};

pub const THUMB: u32 = 400;
const VERSION: &str = "t3";
const PREVIEW: u32 = 1600;
/// 放大看細節時用
const DETAIL: u32 = 4096;

const RAW: &[&str] = &["dng", "cr2", "cr3", "nef", "arw", "raf", "orf", "rw2"];

const IMAGE: &[&str] = &["jpg", "jpeg", "png", "gif", "webp", "heic", "heif", "avif", "tif", "tiff", "bmp", "dng", "cr2", "cr3", "nef", "arw", "raf", "orf", "rw2"];
const VIDEO: &[&str] = &["mp4", "mov", "m4v", "3gp", "mkv", "webm", "avi", "mts", "m2ts"];

fn ext(name: &str) -> String {
    name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default()
}
pub fn is_image(name: &str) -> bool {
    IMAGE.contains(&ext(name).as_str())
}
pub fn is_video(name: &str) -> bool {
    VIDEO.contains(&ext(name).as_str())
}
pub fn is_media(name: &str) -> bool {
    is_image(name) || is_video(name)
}

/// 檔案指紋：路徑 + 大小 + 修改時間（任一改變就視為新檔）
pub fn fingerprint(p: &Path, md: &std::fs::Metadata) -> String {
    let mt = md.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis());
    format!("{}|{}|{}", p.display(), md.len(), mt)
}

fn sha_hex(s: &str) -> String {
    use sha2::Digest;
    hex::encode(sha2::Sha256::digest(s.as_bytes()))
}

// ───────── 拍攝日期 / 雜湊 的快取（存檔，重開後不用重算） ─────────

#[derive(Serialize, Deserialize, Clone, Default)]
struct Entry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    t: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    h: Option<String>,
}

#[derive(Default)]
pub struct Index {
    map: Mutex<HashMap<String, Entry>>,
    dirty: Mutex<usize>,
}

fn index_path() -> PathBuf {
    crate::config::config_dir().join("media-index.json")
}

impl Index {
    pub fn load() -> Self {
        let map = std::fs::read(index_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Index { map: Mutex::new(map), dirty: Mutex::new(0) }
    }
    fn get(&self, k: &str) -> Entry {
        self.map.lock().unwrap().get(k).cloned().unwrap_or_default()
    }
    fn put(&self, k: String, f: impl FnOnce(&mut Entry)) {
        f(self.map.lock().unwrap().entry(k).or_default());
        let mut d = self.dirty.lock().unwrap();
        *d += 1;
        if *d >= 500 {
            *d = 0;
            drop(d);
            self.save();
        }
    }
    pub fn save(&self) {
        let data = {
            let m = self.map.lock().unwrap();
            serde_json::to_vec(&*m)
        };
        if let Ok(b) = data {
            let tmp = index_path().with_extension("json.tmp");
            if std::fs::write(&tmp, b).is_ok() {
                let _ = std::fs::rename(&tmp, index_path());
            }
        }
        *self.dirty.lock().unwrap() = 0;
    }

    /// 拍攝時間（Unix 秒）：照片讀 EXIF、影片讀檔頭，都沒有就用修改時間
    pub fn taken(&self, p: &Path, md: &std::fs::Metadata) -> i64 {
        let k = fingerprint(p, md);
        if let Some(t) = self.get(&k).t {
            return t;
        }
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let t = if is_video(&name) { video_created(p) } else { exif_taken(p) }.unwrap_or_else(|| {
            md.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64)
        });
        self.put(k, |e| e.t = Some(t));
        t
    }

    /// 內容 SHA-256（判斷是不是同一個檔案）
    pub fn hash(&self, p: &Path, md: &std::fs::Metadata) -> Option<String> {
        let k = fingerprint(p, md);
        if let Some(h) = self.get(&k).h {
            return Some(h);
        }
        let h = hash_file(p).ok()?;
        self.put(k, |e| e.h = Some(h.clone()));
        Some(h)
    }
}

pub fn hash_file(p: &Path) -> std::io::Result<String> {
    use sha2::Digest;
    let mut f = std::fs::File::open(p)?;
    let mut h = sha2::Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex::encode(h.finalize()))
}

/// 同一資料夾裡有沒有內容完全相同的檔案（先比大小，大小一樣才比雜湊）
pub fn find_duplicate(idx: &Index, dir: &Path, candidate: &Path) -> Option<PathBuf> {
    let md = std::fs::metadata(candidate).ok()?;
    let mut h_new: Option<String> = None;
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let p = e.path();
        if p == candidate {
            continue;
        }
        let Ok(m) = e.metadata() else { continue };
        if !m.is_file() || m.len() != md.len() {
            continue;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        if h_new.is_none() {
            h_new = Some(hash_file(candidate).ok()?);
        }
        if idx.hash(&p, &m).as_ref() == h_new.as_ref() {
            return Some(p);
        }
    }
    None
}

// ───────── EXIF 與影片日期 ─────────

fn exif_data(p: &Path) -> Option<exif::Exif> {
    let f = std::fs::File::open(p).ok()?;
    exif::Reader::new().read_from_container(&mut BufReader::new(f)).ok()
}

fn exif_taken(p: &Path) -> Option<i64> {
    let ex = exif_data(p)?;
    for tag in [exif::Tag::DateTimeOriginal, exif::Tag::DateTimeDigitized, exif::Tag::DateTime] {
        let Some(f) = ex.get_field(tag, exif::In::PRIMARY) else { continue };
        if let exif::Value::Ascii(v) = &f.value {
            if let Some(s) = v.first().and_then(|b| std::str::from_utf8(b).ok()) {
                // "2024:07:15 14:03:22"，相機記的是當地時間
                if let Ok(dt) = chrono::NaiveDateTime::parse_from_str(s.trim(), "%Y:%m:%d %H:%M:%S") {
                    use chrono::TimeZone;
                    if let Some(l) = chrono::Local.from_local_datetime(&dt).earliest() {
                        return Some(l.timestamp());
                    }
                }
            }
        }
    }
    None
}


/// EXIF GPS location; only valid coordinates with explicit hemisphere references.
pub fn gps(p:&Path)->Option<(f64,f64)> {
    let ex=exif_data(p)?;
    fn coord(ex:&exif::Exif,tag:exif::Tag,reference:exif::Tag,pos:u8,neg:u8,max:f64)->Option<f64>{
        let field=ex.get_field(tag,exif::In::PRIMARY)?;
        let exif::Value::Rational(v)=&field.value else{return None};
        if v.len()!=3||v.iter().any(|r|r.denom==0){return None;}
        let vals:Vec<_>=v.iter().map(|r|r.num as f64/r.denom as f64).collect();
        if vals[1]>=60.0||vals[2]>=60.0{return None;}
        let x=vals[0]+vals[1]/60.0+vals[2]/3600.0;
        if !x.is_finite()||x>max{return None}
        let exif::Value::Ascii(r)=&ex.get_field(reference,exif::In::PRIMARY)?.value else{return None};
        match r.first()?.first()? {b if *b==pos=>Some(x),b if *b==neg=>Some(-x),_=>None}
    }
    Some((coord(&ex,exif::Tag::GPSLatitude,exif::Tag::GPSLatitudeRef,b'N',b'S',90.0)?,
        coord(&ex,exif::Tag::GPSLongitude,exif::Tag::GPSLongitudeRef,b'E',b'W',180.0)?))
}

fn exif_orientation(p: &Path) -> u32 {
    exif_data(p)
        .and_then(|ex| ex.get_field(exif::Tag::Orientation, exif::In::PRIMARY).and_then(|f| f.value.get_uint(0)))
        .unwrap_or(1)
}

/// MP4 / MOV：讀 moov → mvhd 的建立時間（從 1904 年起算的秒數）
pub fn video_created(p: &Path) -> Option<i64> {
    let mut f = std::fs::File::open(p).ok()?;
    let len = f.metadata().ok()?.len();
    let (start, size) = find_box(&mut f, 0, len, b"moov")?;
    let (mv, _) = find_box(&mut f, start, start + size, b"mvhd")?;
    f.seek(SeekFrom::Start(mv)).ok()?;
    let mut hdr = [0u8; 12];
    f.read_exact(&mut hdr).ok()?;
    let secs = if hdr[0] == 1 {
        let mut b = [0u8; 8];
        f.seek(SeekFrom::Start(mv + 4)).ok()?;
        f.read_exact(&mut b).ok()?;
        u64::from_be_bytes(b) as i64
    } else {
        u32::from_be_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]) as i64
    };
    const MAC_EPOCH: i64 = 2_082_844_800; // 1904→1970
    let t = secs - MAC_EPOCH;
    // 很多軟體會寫 0，或是明顯不合理的值
    (t > 946_684_800 && t < 4_102_444_800).then_some(t)
}

/// 在 [from, to) 範圍找某種 box，回傳 (內容開始位置, 內容長度)
pub fn find_box(f: &mut std::fs::File, from: u64, to: u64, kind: &[u8; 4]) -> Option<(u64, u64)> {
    let mut pos = from;
    let mut guard = 0;
    while pos + 8 <= to && guard < 10_000 {
        guard += 1;
        f.seek(SeekFrom::Start(pos)).ok()?;
        let mut h = [0u8; 8];
        f.read_exact(&mut h).ok()?;
        let mut size = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as u64;
        let mut header = 8;
        if size == 1 {
            let mut b = [0u8; 8];
            f.read_exact(&mut b).ok()?;
            size = u64::from_be_bytes(b);
            header = 16;
        } else if size == 0 {
            size = to - pos;
        }
        if size < header {
            return None;
        }
        if &h[4..8] == kind {
            return Some((pos + header, size - header));
        }
        pos += size;
    }
    None
}

// ───────── 縮圖 ─────────

/// 忘掉「做不出縮圖」的紀錄，下次重新試
pub fn forget_failures() {
    for d in std::fs::read_dir(thumb_dir()).into_iter().flatten().flatten() {
        for f in std::fs::read_dir(d.path()).into_iter().flatten().flatten() {
            if f.path().extension().is_some_and(|x| x == "none") {
                let _ = std::fs::remove_file(f.path());
            }
        }
    }
}

fn thumb_dir() -> PathBuf {
    crate::config::config_dir().join("thumbs")
}

/// 同時產生縮圖的上限，避免一次打開整個相簿時把 CPU / 記憶體吃光
struct Slots {
    used: Mutex<usize>,
    cv: Condvar,
}
static SLOTS: Slots = Slots { used: Mutex::new(0), cv: Condvar::new() };
struct SlotGuard;
impl SlotGuard {
    fn take() -> SlotGuard {
        let mut u = SLOTS.used.lock().unwrap();
        while *u >= 3 {
            u = SLOTS.cv.wait(u).unwrap();
        }
        *u += 1;
        SlotGuard
    }
}
impl Drop for SlotGuard {
    fn drop(&mut self) {
        *SLOTS.used.lock().unwrap() -= 1;
        SLOTS.cv.notify_one();
    }
}

/// 回傳縮圖檔路徑（已快取就直接用）；這種檔案做不出縮圖就回 None
pub fn thumbnail(p: &Path) -> Option<PathBuf> {
    thumbnail_sized(p, THUMB)
}

pub fn preview(p: &Path) -> Option<PathBuf> {
    thumbnail_sized(p, PREVIEW)
}

pub fn detail(p: &Path) -> Option<PathBuf> {
    thumbnail_sized(p, DETAIL)
}

fn thumbnail_sized(p: &Path, size: u32) -> Option<PathBuf> {
    let md = std::fs::metadata(p).ok()?;
    let key = sha_hex(&format!("{VERSION}|{size}|{}", fingerprint(p, &md)));
    let dir = thumb_dir().join(&key[..2]);
    let out = dir.join(format!("{key}.jpg"));
    let none = dir.join(format!("{key}.none"));
    if out.exists() {
        return Some(out);
    }
    if none.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).is_some_and(|age| age < Duration::from_secs(600)) {
        return None;
    }
    let _slot = SlotGuard::take();
    if out.exists() {
        return Some(out); // 等待時別人已經做好了
    }
    std::fs::create_dir_all(&dir).ok()?;
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let e = ext(&name);
    let img = match e.as_str() {
        "jpg" | "jpeg" => decode_jpeg(p, size),
        "png" | "gif" | "webp" | "bmp" if md.len() < 80 * 1024 * 1024 => {
            image::ImageReader::open(p).ok().and_then(|r| r.with_guessed_format().ok()).and_then(|r| r.decode().ok())
        }
        _ => None,
    };
    let raw = if RAW.contains(&e.as_str()) { crate::raw::preview(p, size) } else { None };
    let img = match (img, raw) {
        (Some(i), _) => Some(apply_orientation(i, exif_orientation(p))),
        (_, Some((i, true))) => Some(i),
        // 裡面只有小縮圖：先試系統的解碼器，不行再用小的
        (_, Some((i, false))) => system_thumbnail(p, &dir, size).or(Some(i)),
        _ => system_thumbnail(p, &dir, size), // HEIC、RAW、影片…交給系統
    };
    let Some(img) = img else {
        let _ = std::fs::write(&none, b"");
        return None;
    };
    let img = if img.width() > size || img.height() > size { img.thumbnail(size, size) } else { img };
    let tmp = dir.join(format!("{key}.tmp"));
    let ok = std::fs::File::create(&tmp).ok().and_then(|f| {
        let mut w = std::io::BufWriter::new(f);
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut w, 78).encode_image(&img.to_rgb8()).ok()
    });
    if ok.is_some() && std::fs::rename(&tmp, &out).is_ok() {
        Some(out)
    } else {
        let _ = std::fs::remove_file(&tmp);
        None
    }
}

/// JPEG 縮小解碼：只解出接近縮圖大小的像素，大照片也省記憶體
fn decode_jpeg(p: &Path, size: u32) -> Option<image::DynamicImage> {
    decode_jpeg_from(std::fs::File::open(p).ok()?, size)
}

pub fn decode_jpeg_from(f: impl Read, size: u32) -> Option<image::DynamicImage> {
    let mut d = jpeg_decoder::Decoder::new(BufReader::new(f));
    d.read_info().ok()?;
    // 小圖多解一倍再縮比較細；大圖就不多解，省記憶體
    let want = if size > PREVIEW { size } else { size * 2 } as u16;
    let (w, h) = d.scale(want, want).ok()?;
    let px = d.decode().ok()?;
    let info = d.info()?;
    let (w, h) = (w as u32, h as u32);
    match info.pixel_format {
        jpeg_decoder::PixelFormat::RGB24 => image::RgbImage::from_raw(w, h, px).map(image::DynamicImage::ImageRgb8),
        jpeg_decoder::PixelFormat::L8 => image::GrayImage::from_raw(w, h, px).map(image::DynamicImage::ImageLuma8),
        jpeg_decoder::PixelFormat::CMYK32 => {
            let rgb: Vec<u8> = px
                .chunks_exact(4)
                .flat_map(|c| {
                    let k = c[3] as u32;
                    [(c[0] as u32 * k / 255) as u8, (c[1] as u32 * k / 255) as u8, (c[2] as u32 * k / 255) as u8]
                })
                .collect();
            image::RgbImage::from_raw(w, h, rgb).map(image::DynamicImage::ImageRgb8)
        }
        _ => None,
    }
}

/// 依 EXIF 方向轉正（手機直拍的照片）
pub fn apply_orientation(i: image::DynamicImage, o: u32) -> image::DynamicImage {
    match o {
        2 => i.fliph(),
        3 => i.rotate180(),
        4 => i.flipv(),
        5 => i.rotate90().fliph(),
        6 => i.rotate90(),
        7 => i.rotate270().fliph(),
        8 => i.rotate270(),
        _ => i,
    }
}

/// 執行外部程式，最多等 8 秒（避免卡住；失敗會記住，不會一直重試）
fn run_with_timeout(c: std::process::Command) -> bool {
    run_for(c, 8)
}

pub fn run_for(mut c: std::process::Command, secs: u64) -> bool {
    crate::desktop::no_window(&mut c);
    c.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    let Ok(mut child) = c.spawn() else { return false };
    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(s)) => return s.success(),
            Ok(None) if start.elapsed() < Duration::from_secs(secs) => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

/// HEIC、RAW、影片、PDF：macOS 用 Quick Look，Windows 用系統的影像解碼器
fn system_thumbnail(p: &Path, work: &Path, size: u32) -> Option<image::DynamicImage> {
    let tmpdir = work.join(format!("q{}", crate::config::random_hex(4)));
    std::fs::create_dir_all(&tmpdir).ok()?;
    let system = || {
        // Optional FFmpeg: decode the first frame locally; never fetch external URLs.
        let name = p.file_name()?.to_string_lossy();
        // Force a known container demuxer; do not let a disguised playlist select
        // a demuxer that could open additional local files.
        let format = match ext(&name).as_str() {
            "mp4" | "mov" | "m4v" | "3gp" => Some("mov"),
            "mkv" | "webm" => Some("matroska"),
            "avi" => Some("avi"),
            "mts" | "m2ts" => Some("mpegts"),
            _ => None,
        };
        if let Some((format, ffmpeg)) = format.and_then(|f| Some((f, crate::ffmpeg::path()?))) {
            let out = tmpdir.join("ffmpeg.png");
            let mut c = std::process::Command::new(ffmpeg);
            let filter = format!("scale={size}:{size}:force_original_aspect_ratio=decrease");
            c.args(["-nostdin", "-v", "error", "-protocol_whitelist", "file,pipe", "-threads", "1", "-f", format, "-i"])
                .arg(p).args(["-map", "0:v:0", "-frames:v", "1", "-vf", &filter, "-threads", "1", "-y"]).arg(&out);
            if run_with_timeout(c) {
                if let Ok(img) = image::open(&out) { return Some(img); }
            }
        }
        if cfg!(target_os = "macos") {
            let mut c = std::process::Command::new("/usr/bin/qlmanage");
            c.args(["-t", "-s", &size.to_string(), "-o"]).arg(&tmpdir).arg(p);
            if !run_with_timeout(c) {
                return None;
            }
            let png = std::fs::read_dir(&tmpdir).ok()?.flatten().find(|e| e.path().extension().is_some_and(|x| x == "png"))?;
            image::open(png.path()).ok()
        } else if cfg!(windows) {
            let out = tmpdir.join("t.png");
            let esc = |x: &Path| x.display().to_string().replace('\'', "''");
            let ps = format!(
                "Add-Type -AssemblyName PresentationCore; \
                 $b = New-Object System.Windows.Media.Imaging.BitmapImage; $b.BeginInit(); \
                 $b.UriSource = New-Object Uri('{}'); $b.DecodePixelWidth = {}; $b.CacheOption = 'OnLoad'; $b.EndInit(); \
                 $e = New-Object System.Windows.Media.Imaging.PngBitmapEncoder; \
                 $e.Frames.Add([System.Windows.Media.Imaging.BitmapFrame]::Create($b)); \
                 $s = [IO.File]::Create('{}'); $e.Save($s); $s.Close()",
                esc(p),
                size,
                esc(&out)
            );
            let mut c = std::process::Command::new("powershell");
            c.args(["-NoProfile", "-NonInteractive", "-Command", &ps]);
            if !run_with_timeout(c) {
                return None;
            }
            image::open(&out).ok()
        } else {
            None
        }
    };
    let heic = matches!(ext(&p.to_string_lossy()).as_str(), "heic" | "heif");
    // 系統沒有 HEIC 解碼器時（Windows 常見），改用 FFmpeg
    let result = system().or_else(|| if heic { crate::heic::decode(p, &tmpdir, size) } else { None });
    let _ = std::fs::remove_dir_all(&tmpdir);
    result
}

/// 清掉 90 天沒用到的縮圖（啟動時跑一次）
pub fn cleanup_thumbs() {
    let cutoff = std::time::SystemTime::now() - Duration::from_secs(90 * 86400);
    let Ok(rd) = std::fs::read_dir(thumb_dir()) else { return };
    let mut n = 0;
    for d in rd.flatten() {
        let Ok(files) = std::fs::read_dir(d.path()) else { continue };
        for f in files.flatten() {
            // 解碼到一半被關掉時留下的暫存資料夾
            if f.file_name().to_string_lossy().starts_with('q') && f.file_type().is_ok_and(|t| t.is_dir()) {
                if f.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).is_some_and(|age| age > Duration::from_secs(86400)) {
                    let _ = std::fs::remove_dir_all(f.path());
                }
                continue;
            }
            let used = f.metadata().ok().and_then(|m| m.accessed().ok().or(m.modified().ok()));
            if used.is_some_and(|t| t < cutoff) && std::fs::remove_file(f.path()).is_ok() {
                n += 1;
            }
        }
    }
    if n > 0 {
        crate::diag::info(format!("清理了 {n} 個很久沒用的縮圖"));
    }
}

/// 從檔案開頭判斷格式（備份上傳沒附檔名時用）
pub fn sniff_ext(head: &[u8]) -> &'static str {
    if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "jpg"
    } else if head.starts_with(b"\x89PNG") {
        "png"
    } else if head.len() >= 12 && &head[4..8] == b"ftyp" {
        match &head[8..12] {
            b"heic" | b"heix" | b"mif1" | b"msf1" | b"hevc" => "heic",
            b"qt  " => "mov",
            _ => "mp4",
        }
    } else if head.starts_with(b"GIF8") {
        "gif"
    } else {
        "bin"
    }
}
