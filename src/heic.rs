//! HEIC 備援：系統解不開時，用使用者自己裝的 FFmpeg。
//!
//! iPhone 的 HEIC 是很多小方塊拼起來的，舊版 FFmpeg 直接開只會得到一小塊。
//! 所以這裡自己讀出每一塊的 HEVC 資料，排成一段影格交給 FFmpeg，再拼回去、裁切、轉正。

use std::io::Write;
use std::path::Path;

/// 每一塊都要查一次描述區，太大會查很久；正常照片只有幾十 KB
const MAX_META: u64 = 1 << 20;
const MAX_DATA: u64 = 200 << 20;

/// 讀不到就回 None，不會超出範圍
#[derive(Clone, Copy)]
struct Cur<'a>(&'a [u8]);
impl<'a> Cur<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }
    fn n(&mut self, bytes: usize) -> Option<u64> {
        Some(self.take(bytes)?.iter().fold(0, |a, b| a << 8 | *b as u64))
    }
}

fn boxes(b: &[u8]) -> Vec<(&[u8], &[u8])> {
    let (mut c, mut v) = (Cur(b), Vec::new());
    while c.0.len() >= 8 && v.len() < 10_000 {
        let left = c.0.len() as u64;
        let (Some(mut size), Some(kind)) = (c.n(4), c.take(4)) else { break };
        let mut head = 8;
        if size == 1 {
            let Some(s) = c.n(8) else { break };
            (size, head) = (s, 16);
        } else if size == 0 {
            size = left;
        }
        let Some(d) = size.checked_sub(head).and_then(|n| c.take(usize::try_from(n).ok()?)) else { break };
        v.push((kind, d));
    }
    v
}

#[derive(Debug, PartialEq, Clone, Copy)]
enum Turn {
    /// 只留一部分：左、上、寬、高，各是整張的幾分之幾
    Crop([f64; 4]),
    /// 逆時針轉幾個 90 度
    Rotate(u8),
    /// 0 = 上下翻，1 = 左右翻
    Mirror(u8),
}

struct Photo {
    hevc: Vec<u8>,
    cols: u32,
    rows: u32,
    w: u32,
    h: u32,
    turns: Vec<Turn>,
}

struct Heif<'a> {
    meta: Vec<(&'a [u8], &'a [u8])>,
    props: Vec<(&'a [u8], &'a [u8])>,
    file: std::fs::File,
    size: u64,
}

impl<'a> Heif<'a> {
    fn get(&self, k: &[u8; 4]) -> Option<&'a [u8]> {
        self.meta.iter().find(|b| b.0 == k).map(|b| b.1)
    }
    fn kind(&self, id: u64) -> Option<&'a [u8]> {
        let mut c = Cur(self.get(b"iinf")?);
        let ver = c.n(4)? >> 24;
        c.n(if ver == 0 { 2 } else { 4 })?;
        boxes(c.0).into_iter().find_map(|(_, b)| {
            let mut c = Cur(b);
            let ver = c.n(4)? >> 24;
            let i = c.n(if ver >= 3 { 4 } else { 2 })?;
            c.n(2)?;
            let t = c.take(4)?;
            (ver >= 2 && i == id).then_some(t)
        })
    }
    /// 這個項目由哪些項目組成（grid 的每一塊，依順序）
    fn parts(&self, id: u64) -> Option<Vec<u64>> {
        let mut c = Cur(self.get(b"iref")?);
        let w = if c.n(4)? >> 24 == 0 { 2 } else { 4 };
        boxes(c.0).into_iter().filter(|b| b.0 == b"dimg").find_map(|(_, b)| {
            let mut c = Cur(b);
            if c.n(w)? != id {
                return None;
            }
            (0..c.n(2)?).map(|_| c.n(w)).collect()
        })
    }
    fn props_of(&self, id: u64) -> Option<Vec<(&'a [u8], &'a [u8])>> {
        let ipma = boxes(self.get(b"iprp")?).into_iter().filter(|b| b.0 == b"ipma");
        for (_, b) in ipma {
            let mut c = Cur(b);
            let f = c.n(4)?;
            for _ in 0..c.n(4)? {
                let i = c.n(if f >> 24 == 0 { 2 } else { 4 })?;
                let list: Option<Vec<u64>> = (0..c.n(1)?).map(|_| if f & 1 == 1 { c.n(2).map(|v| v & 0x7FFF) } else { c.n(1).map(|v| v & 0x7F) }).collect();
                let list = list?;
                if i == id {
                    return Some(list.into_iter().filter_map(|n| self.props.get((n as usize).checked_sub(1)?).copied()).collect());
                }
            }
        }
        None
    }
    fn data(&mut self, id: u64) -> Option<Vec<u8>> {
        use std::io::{Read, Seek, SeekFrom};
        let mut c = Cur(self.get(b"iloc")?);
        let ver = c.n(4)? >> 24;
        let s = c.n(2)?;
        let (os, ls, bs, is) = ((s >> 12) as usize, (s >> 8 & 15) as usize, (s >> 4 & 15) as usize, if ver > 0 { (s & 15) as usize } else { 0 });
        if [os, ls, bs, is].iter().any(|n| !matches!(n, 0 | 4 | 8)) {
            return None;
        }
        let wide = if ver < 2 { 2 } else { 4 };
        for _ in 0..c.n(wide)? {
            let i = c.n(wide)?;
            let method = if ver > 0 { c.n(2)? & 15 } else { 0 };
            c.n(2)?;
            let base = c.n(bs)?;
            let mut out = Vec::new();
            for _ in 0..c.n(2)? {
                c.n(is)?;
                let (o, l) = (base.checked_add(c.n(os)?)?, c.n(ls)?);
                if i != id {
                    continue;
                }
                if out.len() as u64 + l > MAX_DATA {
                    return None;
                }
                if method == 1 {
                    out.extend_from_slice(self.get(b"idat")?.get(o as usize..)?.get(..l as usize)?);
                } else if method == 0 && o.checked_add(l)? <= self.size {
                    let at = out.len();
                    out.resize(at + l as usize, 0);
                    self.file.seek(SeekFrom::Start(o)).ok()?;
                    self.file.read_exact(&mut out[at..]).ok()?;
                } else {
                    return None;
                }
            }
            if i == id {
                return Some(out);
            }
        }
        None
    }
}

/// 把一張 HEVC 圖改成 FFmpeg 讀得懂的 Annex B：先放參數，再放每段資料
fn annex_b(hvcc: &[u8], data: &[u8], out: &mut Vec<u8>) -> Option<()> {
    let mut c = Cur(hvcc);
    let nal = (*c.take(22)?.last()? & 3) as usize + 1;
    let mut put = |b: &[u8]| {
        out.extend_from_slice(&[0, 0, 0, 1]);
        out.extend_from_slice(b);
    };
    for _ in 0..c.n(1)? {
        c.n(1)?;
        for _ in 0..c.n(2)? {
            let n = c.n(2)? as usize;
            put(c.take(n)?);
        }
    }
    let mut d = Cur(data);
    while !d.0.is_empty() {
        let n = d.n(nal)? as usize;
        put(d.take(n)?);
    }
    Some(())
}

fn read(p: &Path) -> Option<Photo> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(p).ok()?;
    let size = file.metadata().ok()?.len();
    let (at, len) = crate::media::find_box(&mut file, 0, size, b"meta")?;
    if len > MAX_META || at + len > size {
        return None;
    }
    let mut buf = vec![0u8; len as usize];
    file.seek(SeekFrom::Start(at)).ok()?;
    file.read_exact(&mut buf).ok()?;
    let meta = boxes(buf.get(4..)?);
    let props = meta.iter().find(|b| b.0 == b"iprp").map(|b| boxes(b.1))?.into_iter().find(|b| b.0 == b"ipco").map(|b| boxes(b.1))?;
    let mut f = Heif { meta, props, file, size };
    let mut c = Cur(f.get(b"pitm")?);
    let id = if c.n(4)? >> 24 == 0 { c.n(2)? } else { c.n(4)? };
    let own = f.props_of(id)?;
    let (tiles, cols, rows, w, h) = match f.kind(id)? {
        b"grid" => {
            let g = f.data(id)?;
            let mut c = Cur(&g);
            c.n(1)?;
            let n = if c.n(1)? & 1 == 1 { 4 } else { 2 };
            let (rows, cols) = (c.n(1)? as u32 + 1, c.n(1)? as u32 + 1);
            let (w, h) = (c.n(n)? as u32, c.n(n)? as u32);
            (f.parts(id)?, cols, rows, w, h)
        }
        b"hvc1" => {
            let mut c = Cur(own.iter().find(|p| p.0 == b"ispe")?.1);
            c.n(4)?;
            (vec![id], 1, 1, c.n(4)? as u32, c.n(4)? as u32)
        }
        _ => return None,
    };
    if tiles.len() != (cols * rows) as usize || tiles.len() > 1024 || w == 0 || h == 0 || w as u64 * h as u64 > 400_000_000 {
        return None;
    }
    let mut hevc = Vec::new();
    for t in tiles {
        let hvcc = f.props_of(t)?.into_iter().find(|p| p.0 == b"hvcC")?.1;
        let d = f.data(t)?;
        annex_b(hvcc, &d, &mut hevc)?;
        if hevc.len() as u64 > MAX_DATA {
            return None;
        }
    }
    let turns = own.iter().filter_map(|(k, b)| match *k {
        b"clap" => crop(b, w, h),
        b"irot" => Some(Turn::Rotate(b.first()? & 3)),
        b"imir" => Some(Turn::Mirror(b.first()? & 1)),
        _ => None,
    });
    Some(Photo { hevc, cols, rows, w, h, turns: turns.collect() })
}

/// clap：裁切後的寬高，和中心點偏移多少
fn crop(b: &[u8], w: u32, h: u32) -> Option<Turn> {
    let mut c = Cur(b);
    let mut frac = || {
        let (n, d) = (c.n(4)? as u32 as i32 as f64, c.n(4)? as f64);
        (d > 0.0).then_some(n / d)
    };
    let (cw, ch, dx, dy) = (frac()?, frac()?, frac()?, frac()?);
    let (w, h) = (w as f64, h as f64);
    let (x, y) = ((w - cw) / 2.0 + dx, (h - ch) / 2.0 + dy);
    let fits = cw >= 1.0 && ch >= 1.0 && x > -1.0 && y > -1.0 && x + cw < w + 1.0 && y + ch < h + 1.0;
    fits.then_some(Turn::Crop([x.max(0.0) / w, y.max(0.0) / h, cw / w, ch / h]))
}

fn turn(mut i: image::DynamicImage, turns: &[Turn]) -> image::DynamicImage {
    for t in turns {
        i = match t {
            Turn::Crop([x, y, w, h]) => {
                let (iw, ih) = (i.width() as f64, i.height() as f64);
                let px = |v: f64| v.round() as u32;
                i.crop_imm(px(x * iw), px(y * ih), px(w * iw).max(1), px(h * ih).max(1))
            }
            Turn::Rotate(1) => i.rotate270(),
            Turn::Rotate(2) => i.rotate180(),
            Turn::Rotate(3) => i.rotate90(),
            Turn::Rotate(_) => i,
            Turn::Mirror(0) => i.flipv(),
            Turn::Mirror(_) => i.fliph(),
        };
    }
    i
}

/// work 是呼叫端準備好、用完會刪的暫存資料夾
pub fn decode(p: &Path, work: &Path, size: u32) -> Option<image::DynamicImage> {
    let ffmpeg = crate::ffmpeg::path()?;
    let ph = read(p)?;
    let (src, out) = (work.join("heic.hevc"), work.join("heic.png"));
    std::fs::File::create(&src).ok()?.write_all(&ph.hevc).ok()?;
    let filter = format!(
        "tile={}x{},crop=min(iw\\,{}):min(ih\\,{}):0:0,scale=w=min(iw\\,{size}):h=min(ih\\,{size}):force_original_aspect_ratio=decrease:flags=area",
        ph.cols, ph.rows, ph.w, ph.h
    );
    let mut c = std::process::Command::new(ffmpeg);
    c.args(["-nostdin", "-v", "error", "-protocol_whitelist", "file", "-f", "hevc", "-i"]).arg(&src);
    c.args(["-frames:v", "1", "-vf", &filter, "-pix_fmt", "rgb24", "-y"]).arg(&out);
    // 要解開整張，慢的電腦需要久一點
    if !crate::media::run_for(c, 25) {
        return None;
    }
    let i = image::open(&out).ok()?;
    // 少了幾塊時形狀會不對：寧可不顯示，也不要顯示錯的
    let (a, b) = (i.width() as f64 / i.height() as f64, ph.w as f64 / ph.h as f64);
    ((a / b - 1.0).abs() < 0.05).then(|| turn(i, &ph.turns))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turns() {
        // 左上角的點，轉／翻之後要在對的位置
        let mut i = image::RgbImage::new(4, 2);
        i.put_pixel(0, 0, image::Rgb([255, 0, 0]));
        let at = |t: Turn| {
            let r = turn(image::DynamicImage::ImageRgb8(i.clone()), &[t]).to_rgb8();
            let p = r.enumerate_pixels().find(|p| p.2.0[0] > 0).map(|p| (p.0, p.1)).unwrap();
            (r.dimensions(), p)
        };
        assert_eq!(at(Turn::Rotate(1)), ((2, 4), (0, 3)));
        assert_eq!(at(Turn::Rotate(3)), ((2, 4), (1, 0)));
        assert_eq!(at(Turn::Mirror(0)), ((4, 2), (0, 1)));
        assert_eq!(at(Turn::Mirror(1)), ((4, 2), (3, 0)));
    }

    #[test]
    fn clean_aperture() {
        let b = |v: [i32; 8]| v.iter().flat_map(|n| n.to_be_bytes()).collect::<Vec<u8>>();
        // 64×100 只留左邊 29 欄
        assert_eq!(crop(&b([29, 1, 100, 1, -35, 2, 0, 2]), 64, 100), Some(Turn::Crop([0.0, 0.0, 29.0 / 64.0, 1.0])));
        let i = turn(image::DynamicImage::new_rgb8(64, 100), &[Turn::Crop([0.0, 0.0, 29.0 / 64.0, 1.0])]);
        assert_eq!((i.width(), i.height()), (29, 100));
        // 分母是 0、超出範圍：不裁
        assert_eq!(crop(&b([29, 0, 100, 1, 0, 1, 0, 1]), 64, 100), None);
        assert_eq!(crop(&b([90, 1, 100, 1, 0, 1, 0, 1]), 64, 100), None);
    }

    #[test]
    fn broken_files() {
        let p = std::env::temp_dir().join(format!("hd-heic-{}", crate::config::random_hex(6)));
        for b in [&b""[..], b"\0\0\0\x10ftypheic\0\0\0\0", b"\0\0\0\x0cmeta\0\0\0\0", b"\0\0\0\x01meta\xff\xff\xff\xff\xff\xff\xff\xff", b"\0\0\0\0meta\0\0\0\0\0\0\0\x01iprp"] {
            std::fs::write(&p, b).unwrap();
            assert!(read(&p).is_none());
        }
        std::fs::remove_file(&p).unwrap();
        assert!(annex_b(&[0; 22], &[], &mut Vec::new()).is_none());
        assert!(annex_b(&[0; 23], &[9, 1], &mut Vec::new()).is_none());
    }
}
