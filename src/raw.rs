//! 相機 RAW：直接取出相機存在檔案裡的 JPEG 預覽，不解 RAW 本身，也不用裝任何東西。
//!
//! - TIFF 結構：DNG、CR2、NEF、ARW、ORF、RW2（走訪 IFD）
//! - RAF（富士，固定檔頭）、CR3（Canon，跟 MP4 一樣的盒狀結構）
//! - 都找不到時，在檔案前段找 JPEG 開頭

use crate::media::{decode_jpeg_from, find_box, apply_orientation};
use std::fs::File;
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::path::Path;

/// 沒有走訪到預覽時，往後找多少
const SCAN: u64 = 32 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq)]
struct Jpeg {
    off: u64,
    len: u64,
    w: u32,
    h: u32,
    color: bool,
}

fn at(f: &mut File, off: u64, n: usize) -> Option<Vec<u8>> {
    let mut b = vec![0u8; n];
    f.seek(SeekFrom::Start(off)).ok()?;
    f.read_exact(&mut b).ok()?;
    Some(b)
}

/// 是一般 JPEG（不是 RAW 資料用的無失真 JPEG）就回傳尺寸
fn jpeg_at(f: &mut File, off: u64, len: u64) -> Option<Jpeg> {
    if at(f, off, 3)? != [0xFF, 0xD8, 0xFF] {
        return None;
    }
    let end = off.checked_add(len)?;
    let mut pos = off + 2;
    for _ in 0..200 {
        if pos + 9 > end {
            return None;
        }
        let m = at(f, pos, 2)?;
        if m[0] != 0xFF {
            return None;
        }
        if m[1] == 0xFF {
            pos += 1; // 填充
            continue;
        }
        let l = at(f, pos + 2, 2)?;
        let l = u16::from_be_bytes([l[0], l[1]]) as u64;
        match m[1] {
            0xC0..=0xC2 => {
                let s = at(f, pos + 4, 6)?;
                let (h, w) = (u16::from_be_bytes([s[1], s[2]]) as u32, u16::from_be_bytes([s[3], s[4]]) as u32);
                return (s[0] == 8 && matches!(s[5], 1 | 3) && w > 0 && h > 0).then_some(Jpeg { off, len, w, h, color: s[5] == 3 });
            }
            0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF | 0xD9 | 0xDA => return None,
            _ if l < 2 => return None,
            _ => pos += 2 + l,
        }
    }
    None
}

struct Tiff<'a> {
    f: &'a mut File,
    le: bool,
    size: u64,
}

impl Tiff<'_> {
    fn u16(&self, b: &[u8]) -> u64 {
        (if self.le { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) }) as u64
    }
    fn u32(&self, b: &[u8]) -> u64 {
        (if self.le { u32::from_le_bytes([b[0], b[1], b[2], b[3]]) } else { u32::from_be_bytes([b[0], b[1], b[2], b[3]]) }) as u64
    }

    /// 走訪所有 IFD，收集可能是 JPEG 的（位置, 長度）與方向
    fn walk(&mut self) -> Option<(Vec<(u64, u64)>, Option<u32>)> {
        let h = at(self.f, 0, 8)?;
        let mut todo = vec![self.u32(&h[4..])];
        let (mut seen, mut found, mut orient) = (Vec::new(), Vec::new(), None);
        while let Some(o) = todo.pop() {
            if o == 0 || o >= self.size || seen.contains(&o) || seen.len() >= 64 {
                continue;
            }
            seen.push(o);
            let Some(n) = at(self.f, o, 2).map(|b| self.u16(&b)) else { continue };
            if n > 1000 {
                continue;
            }
            let Some(b) = at(self.f, o + 2, n as usize * 12) else { continue };
            let (mut strip, mut old) = ((0, 0), (0, 0));
            for e in b.chunks_exact(12) {
                let (tag, typ, cnt) = (self.u16(e), self.u16(&e[2..]), self.u32(&e[4..]));
                let v = if typ == 3 { self.u16(&e[8..]) } else { self.u32(&e[8..]) };
                match tag {
                    0x111 if cnt == 1 => strip.0 = v,
                    0x117 if cnt == 1 => strip.1 = v,
                    0x201 => old.0 = v,
                    0x202 => old.1 = v,
                    0x2E if typ == 7 => found.push((v, cnt)), // Panasonic
                    0x112 if seen.len() == 1 && (1..=8).contains(&v) => orient = Some(v as u32),
                    0x14A if cnt == 1 => todo.push(v),
                    0x14A if cnt <= 16 => {
                        if let Some(l) = at(self.f, v, cnt as usize * 4) {
                            todo.extend(l.chunks_exact(4).map(|x| self.u32(x)));
                        }
                    }
                    _ => {}
                }
            }
            found.extend([strip, old]);
            if let Some(b) = at(self.f, o + 2 + n * 12, 4) {
                todo.push(self.u32(&b));
            }
        }
        found.retain(|(o, l)| *o > 0 && *l > 0 && o.saturating_add(*l) <= self.size);
        Some((found, orient))
    }
}

/// CR3 記方向的地方：moov 裡 Canon 的 uuid → CMT1（一小段 TIFF）
fn cr3_orientation(f: &mut File, size: u64) -> Option<u32> {
    let (s, l) = find_box(f, 0, size, b"moov")?;
    let (u, ul) = find_box(f, s, s + l, b"uuid")?;
    if at(f, u, 4)? != [0x85, 0xC0, 0xB6, 0x87] {
        return None;
    }
    let (c, cl) = find_box(f, u + 16, u + ul, b"CMT1")?;
    let b = at(f, c, cl.min(65536) as usize)?;
    let ex = exif::Reader::new().read_raw(b).ok()?;
    ex.get_field(exif::Tag::Orientation, exif::In::PRIMARY)?.value.get_uint(0)
}

fn scan(f: &mut File, from: u64, to: u64, out: &mut Vec<Jpeg>, size: u64) {
    let (mut pos, mut buf) = (from, vec![0u8; 1 << 20]);
    while pos + 3 < to && out.len() < 8 {
        let n = (to - pos).min(buf.len() as u64) as usize;
        if f.seek(SeekFrom::Start(pos)).is_err() || f.read_exact(&mut buf[..n]).is_err() {
            return;
        }
        let hits: Vec<u64> = buf[..n].windows(3).enumerate().filter(|(_, w)| *w == [0xFF, 0xD8, 0xFF]).map(|(i, _)| pos + i as u64).take(64).collect();
        out.extend(hits.into_iter().filter_map(|o| jpeg_at(f, o, size - o)));
        pos += n as u64 - 2;
        if n < 3 {
            return;
        }
    }
}

/// 找出檔案裡所有預覽圖，和照片方向
fn find(f: &mut File) -> Option<(Vec<Jpeg>, Option<u32>)> {
    let size = f.metadata().ok()?.len();
    let h = at(f, 0, 16)?;
    let (mut raw, mut orient): (Vec<(u64, u64)>, _) = (Vec::new(), None);
    if h.starts_with(b"FUJIFILMCCD-RAW") {
        let b = at(f, 84, 8)?;
        let n = |i: usize| u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]) as u64;
        raw.push((n(0), n(4)));
    } else if &h[4..12] == b"ftypcrx " {
        orient = cr3_orientation(f, size);
        // 第一條軌道就是全尺寸 JPEG，放在 mdat 最前面
        if let Some((o, l)) = find_box(f, 0, size, b"mdat") {
            raw.push((o, l));
        }
    } else if h.starts_with(b"II") || h.starts_with(b"MM") {
        (raw, orient) = Tiff { le: h[0] == b'I', f, size }.walk()?;
    }
    let mut v: Vec<Jpeg> = raw.into_iter().filter_map(|(o, l)| jpeg_at(f, o, l.min(size.saturating_sub(o)))).collect();
    if v.iter().all(|j| j.w.max(j.h) < 1000) {
        scan(f, 0, size.min(SCAN), &mut v, size);
    }
    Some((v, orient))
}

/// 依序要試的預覽：夠大的裡面由小到大（省時間省記憶體），再來是不夠大的由大到小
fn order(mut v: Vec<Jpeg>, size: u32) -> Vec<Jpeg> {
    if v.iter().any(|j| j.color) {
        v.retain(|j| j.color); // 單色的多半是深度圖或遮罩，不是照片
    }
    let long = |j: &Jpeg| j.w.max(j.h);
    v.sort_by_key(|j| if long(j) >= size { (0, long(j)) } else { (1, u32::MAX - long(j)) });
    v
}

/// 回傳（轉正後的預覽圖, 夠不夠清楚）。不夠清楚時，呼叫端可以先試系統的解碼器
pub fn preview(p: &Path, size: u32) -> Option<(image::DynamicImage, bool)> {
    let mut f = File::open(p).ok()?;
    let (v, orient) = find(&mut f)?;
    order(v, size).into_iter().take(4).find_map(|j| {
        let o = orient.or_else(|| {
            let b = at(&mut f, j.off, j.len.min(256 * 1024) as usize)?;
            let ex = exif::Reader::new().read_from_container(&mut Cursor::new(b)).ok()?;
            ex.get_field(exif::Tag::Orientation, exif::In::PRIMARY)?.value.get_uint(0)
        });
        f.seek(SeekFrom::Start(j.off)).ok()?;
        let img = decode_jpeg_from((&mut f).take(j.len), size)?;
        Some((apply_orientation(img, o.unwrap_or(1)), j.w.max(j.h) >= size.min(1000)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 左半紅、右半藍，方便看有沒有轉對
    fn jpg(w: u32, h: u32) -> Vec<u8> {
        let i = image::RgbImage::from_fn(w, h, |x, _| if x < w / 2 { image::Rgb([220, 0, 0]) } else { image::Rgb([0, 0, 220]) });
        let mut b = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut b, 80).encode_image(&i).unwrap();
        b
    }
    /// 很小的 TIFF 產生器：IFD0 → SubIFD，資料放最後
    fn tiff(le: bool, magic: u16, ifd0: &[(u16, u16, u32, u32)], sub: &[(u16, u16, u32, u32)], data: &[Vec<u8>]) -> Vec<u8> {
        let p16 = |v: u16| if le { v.to_le_bytes() } else { v.to_be_bytes() };
        let p32 = |v: u32| if le { v.to_le_bytes() } else { v.to_be_bytes() };
        let sub_at = 8 + 2 + ifd0.len() as u32 * 12 + 4;
        let mut at = sub_at + 2 + sub.len() as u32 * 12 + 4;
        let mut pos = Vec::new();
        for d in data {
            pos.push((at, d.len() as u32));
            at += d.len() as u32;
        }
        let mut b = Vec::new();
        b.extend(if le { b"II" } else { b"MM" });
        b.extend(p16(magic));
        b.extend(p32(8));
        for ifd in [ifd0, sub] {
            b.extend(p16(ifd.len() as u16));
            for &(t, ty, n, v) in ifd {
                // 值 0xF000_000n = 第 n 份資料的位置；0xE000_000n = 長度；0xD000_0000 = SubIFD
                let (n, v) = match v >> 28 {
                    0xF => (if ty == 7 { pos[(v & 15) as usize].1 } else { n }, pos[(v & 15) as usize].0),
                    0xE => (n, pos[(v & 15) as usize].1),
                    0xD => (n, sub_at),
                    _ => (n, v),
                };
                b.extend(p16(t));
                b.extend(p16(ty));
                b.extend(p32(n));
                if ty == 3 { b.extend(p16(v as u16)); b.extend([0, 0]); } else { b.extend(p32(v)); }
            }
            b.extend(p32(0));
        }
        data.iter().for_each(|d| b.extend(d));
        b
    }
    fn check(name: &str, bytes: &[u8], size: u32) -> Option<(u32, u32, bool, [u8; 3])> {
        let p = std::env::temp_dir().join(format!("hd-raw-{}-{name}", crate::config::random_hex(6)));
        std::fs::write(&p, bytes).unwrap();
        let r = preview(&p, size);
        std::fs::remove_file(&p).unwrap();
        r.map(|(i, ok)| (i.width(), i.height(), ok, i.to_rgb8().get_pixel(5, 5).0))
    }
    fn red(c: [u8; 3]) -> bool {
        c[0] > 150 && c[2] < 80
    }

    #[test]
    fn tiff_family() {
        let (small, big) = (jpg(160, 120), jpg(2400, 1600));
        // NEF：大圖在 SubIFD；DNG 同樣放法用 strip；兩種位元組順序
        for le in [true, false] {
            let nef = tiff(le, 42, &[(0x112, 3, 1, 1), (0x14A, 4, 1, 0xD000_0000), (0x201, 4, 1, 0xF000_0000), (0x202, 4, 1, 0xE000_0000)], &[(0x201, 4, 1, 0xF000_0001), (0x202, 4, 1, 0xE000_0001)], &[small.clone(), big.clone()]);
            let r = check("a.nef", &nef, 1600).unwrap();
            assert!(r.0 >= 1600 && r.2 && red(r.3), "{r:?}");
            // 縮圖不用解大圖以外的東西，方向 6 = 直拍（左邊轉到上面）
            let dng = tiff(le, 42, &[(0x112, 3, 1, 6), (0x14A, 4, 1, 0xD000_0000)], &[(0x111, 4, 1, 0xF000_0000), (0x117, 4, 1, 0xE000_0000)], &[big.clone()]);
            let r = check("a.dng", &dng, 1600).unwrap();
            assert!(r.1 > r.0 && red(r.3), "{r:?}");
        }
        let rw2 = tiff(true, 0x55, &[(0x2E, 7, 0, 0xF000_0000)], &[], &[big.clone()]);
        assert!(check("a.rw2", &rw2, 1600).unwrap().2);
    }

    #[test]
    fn cr3_raf_and_scan() {
        let big = jpg(2400, 1600);
        let bx = |k: &[u8], d: &[u8]| [&(d.len() as u32 + 8).to_be_bytes()[..], k, d].concat();
        let cmt = tiff(true, 42, &[(0x112, 3, 1, 8)], &[], &[]);
        let uuid = [&[0x85, 0xC0, 0xB6, 0x87, 0x82, 0x0F, 0x11, 0xE0, 0x81, 0x11, 0xF4, 0xCE, 0x46, 0x2B, 0x6A, 0x48][..], &bx(b"CMT1", &cmt)].concat();
        let cr3 = [bx(b"ftyp", b"crx \0\0\0\x01"), bx(b"moov", &bx(b"uuid", &uuid)), bx(b"mdat", &[&big[..], &[0u8; 5000]].concat())].concat();
        let r = check("a.cr3", &cr3, 1600).unwrap();
        assert!(r.1 > r.0 && !red(r.3), "{r:?}"); // 方向 8：右邊（藍）轉到上面
        let mut raf = b"FUJIFILMCCD-RAW ".to_vec();
        raf.resize(84, 0);
        raf.extend(200u32.to_be_bytes());
        raf.extend((big.len() as u32).to_be_bytes());
        raf.resize(200, 0);
        raf.extend(&big);
        assert!(check("a.raf", &raf, 1600).unwrap().2);
        // 不認得的結構：用找的
        let mut odd = b"IIRO\x08\0\0\0\0\0\0\0\0\0\0\0".to_vec();
        odd.resize(1_048_570, 1); // 剛好跨過讀取區塊的邊界
        odd.extend(&big);
        assert!(check("a.orf", &odd, 1600).unwrap().2);
    }

    #[test]
    fn mask_and_broken_preview() {
        let two = |a: Vec<u8>, b: Vec<u8>| tiff(true, 42, &[(0x201, 4, 1, 0xF000_0000), (0x202, 4, 1, 0xE000_0000), (0x14A, 4, 1, 0xD000_0000)], &[(0x201, 4, 1, 0xF000_0001), (0x202, 4, 1, 0xE000_0001)], &[a, b]);
        // 單色遮罩比較接近要的大小，還是要選彩色的
        let mut mask = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut mask).encode_image(&image::GrayImage::new(1800, 1200)).unwrap();
        assert!(red(check("m.dng", &two(mask, jpg(2400, 1600)), 1600).unwrap().3));
        // 先試的那張壞了，改用另一張
        let mut cut = jpg(1800, 1200);
        let sos = cut.windows(2).position(|w| w == [0xFF, 0xDA]).unwrap();
        cut.truncate(sos + 1);
        assert_eq!(check("c.nef", &two(cut, jpg(2400, 1600)), 1600).unwrap().0, 2400);
    }

    #[test]
    fn bad_files() {
        assert!(check("x.nef", b"", 400).is_none());
        assert!(check("x.nef", &[0xFF; 5000], 400).is_none());
        // 指向自己的 IFD、超出檔案的位置、假的 JPEG 都不能卡住或當掉
        let bad = tiff(true, 42, &[(0x14A, 4, 1, 8), (0x201, 4, 1, 0xFFFF), (0x202, 4, 1, 0x7FFF_FFFF)], &[], &[b"\xFF\xD8\xFF\xE0\0\0".to_vec()]);
        assert!(check("x.nef", &bad, 400).is_none());
        // 只有小縮圖：給得出來，但標明不夠清楚
        let t = tiff(true, 42, &[(0x201, 4, 1, 0xF000_0000), (0x202, 4, 1, 0xE000_0000)], &[], &[jpg(160, 120)]);
        assert!(!check("t.nef", &t, 1600).unwrap().2);
    }
}
