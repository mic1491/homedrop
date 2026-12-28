//! 照片旋轉後存檔
//!
//! - JPEG：只改 EXIF 裡的「方向」標記，畫質完全不變、拍攝日期等資料都保留，速度也快
//! - PNG：轉動像素後重新存檔（PNG 本來就是無損）
//! - 其他格式（HEIC、RAW…）不支援

use crate::api::{St, Who};
use crate::state::{ApiErr, resolve_rw};
use axum::Json;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
pub struct RotateB {
    path: String,
    /// true = 順時針 90 度；false = 逆時針
    cw: bool,
}

/// POST /api/rotate
pub async fn rotate(axum::extract::State(st): St, Who(w): Who, Json(b): Json<RotateB>) -> Result<Json<Value>, ApiErr> {
    if !w.can_write() {
        return Err(ApiErr::forbidden());
    }
    let path = resolve_rw(&st.cfg.read().unwrap(), &w, &b.path)?.path;
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let p2 = path.clone();
    let cw = b.cw;
    tokio::task::spawn_blocking(move || -> Result<(), String> {
        match ext.as_str() {
            "jpg" | "jpeg" => {
                let data = std::fs::read(&p2).map_err(|e| e.to_string())?;
                let out = rotate_jpeg(&data, cw)?;
                write_atomic(&p2, &out)
            }
            "png" => {
                let img = image::open(&p2).map_err(|e| e.to_string())?;
                let img = if cw { img.rotate90() } else { img.rotate270() };
                let mut buf = Vec::new();
                img.write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Png).map_err(|e| e.to_string())?;
                write_atomic(&p2, &buf)
            }
            _ => Err("這種格式不能旋轉（支援 JPG、PNG）".into()),
        }
    })
    .await
    .map_err(|e| ApiErr::internal(e.to_string()))?
    .map_err(ApiErr::bad)?;
    st.monitor.log(&w, "旋轉照片", b.path.clone());
    Ok(Json(json!({ "ok": true })))
}

fn write_atomic(p: &std::path::Path, data: &[u8]) -> Result<(), String> {
    let tmp = p.with_extension(format!("{}.hdrotate", p.extension().and_then(|e| e.to_str()).unwrap_or("")));
    std::fs::write(&tmp, data).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, p).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}

/// 方向值旋轉 90 度後的新值（EXIF Orientation 1~8）
fn next_orientation(o: u16, cw: bool) -> u16 {
    // 順時針：1→6→3→8→1；鏡像的：2→7→4→5→2
    let cwm = |o| match o {
        1 => 6,
        6 => 3,
        3 => 8,
        8 => 1,
        2 => 7,
        7 => 4,
        4 => 5,
        5 => 2,
        _ => 6,
    };
    if cw { cwm(o) } else { cwm(cwm(cwm(o))) }
}

fn rd16(b: &[u8], le: bool) -> u16 {
    if le { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) }
}
fn rd32(b: &[u8], le: bool) -> u32 {
    if le { u32::from_le_bytes([b[0], b[1], b[2], b[3]]) } else { u32::from_be_bytes([b[0], b[1], b[2], b[3]]) }
}
fn wr16(v: u16, le: bool) -> [u8; 2] {
    if le { v.to_le_bytes() } else { v.to_be_bytes() }
}
fn wr32(v: u32, le: bool) -> [u8; 4] {
    if le { v.to_le_bytes() } else { v.to_be_bytes() }
}

/// 改 JPEG 的方向標記，其餘位元組一個都不動
pub fn rotate_jpeg(data: &[u8], cw: bool) -> Result<Vec<u8>, String> {
    if data.len() < 4 || data[0] != 0xFF || data[1] != 0xD8 {
        return Err("不是正確的 JPEG 檔".into());
    }
    // 找 APP1 Exif 區段
    let mut i = 2;
    while i + 4 <= data.len() && data[i] == 0xFF {
        let marker = data[i + 1];
        if marker == 0xDA || marker == 0xD9 {
            break; // 影像資料開始了
        }
        let len = u16::from_be_bytes([data[i + 2], data[i + 3]]) as usize;
        if i + 2 + len > data.len() {
            return Err("JPEG 檔案不完整".into());
        }
        if marker == 0xE1 && len >= 8 && &data[i + 4..i + 10] == b"Exif\0\0" {
            let tiff_start = i + 10;
            let seg_end = i + 2 + len;
            let tiff = &data[tiff_start..seg_end];
            let new_tiff = set_orientation(tiff, cw)?;
            let new_len = new_tiff.len() + 8;
            if new_len > 0xFFFF {
                return Err("照片的附加資料太大，無法旋轉".into());
            }
            let mut out = Vec::with_capacity(data.len() + 32);
            out.extend_from_slice(&data[..i + 2]);
            out.extend_from_slice(&(new_len as u16).to_be_bytes());
            out.extend_from_slice(b"Exif\0\0");
            out.extend_from_slice(&new_tiff);
            out.extend_from_slice(&data[seg_end..]);
            return Ok(out);
        }
        i += 2 + len;
    }
    // 沒有 EXIF：在 SOI 後面插入一個只有方向標記的 EXIF
    let o = next_orientation(1, cw);
    let mut tiff = Vec::new();
    tiff.extend_from_slice(b"MM\0*");
    tiff.extend_from_slice(&8u32.to_be_bytes());
    tiff.extend_from_slice(&1u16.to_be_bytes());
    tiff.extend_from_slice(&[0x01, 0x12, 0x00, 0x03, 0, 0, 0, 1]);
    tiff.extend_from_slice(&o.to_be_bytes());
    tiff.extend_from_slice(&[0, 0]);
    tiff.extend_from_slice(&0u32.to_be_bytes());
    let mut out = Vec::with_capacity(data.len() + tiff.len() + 10);
    out.extend_from_slice(&data[..2]);
    out.extend_from_slice(&[0xFF, 0xE1]);
    out.extend_from_slice(&((tiff.len() + 8) as u16).to_be_bytes());
    out.extend_from_slice(b"Exif\0\0");
    out.extend_from_slice(&tiff);
    out.extend_from_slice(&data[2..]);
    Ok(out)
}

/// 在 TIFF 區塊裡改（或加上）IFD0 的方向標記
fn set_orientation(tiff: &[u8], cw: bool) -> Result<Vec<u8>, String> {
    let bad = || "照片的 EXIF 資料格式不正確".to_string();
    if tiff.len() < 8 {
        return Err(bad());
    }
    let le = match &tiff[..2] {
        b"II" => true,
        b"MM" => false,
        _ => return Err(bad()),
    };
    let ifd = rd32(&tiff[4..8], le) as usize;
    if ifd + 2 > tiff.len() {
        return Err(bad());
    }
    let n = rd16(&tiff[ifd..], le) as usize;
    let entries_end = ifd + 2 + n * 12;
    if entries_end + 4 > tiff.len() {
        return Err(bad());
    }
    for k in 0..n {
        let e = ifd + 2 + k * 12;
        if rd16(&tiff[e..], le) == 0x0112 {
            let cur = rd16(&tiff[e + 8..], le);
            let mut out = tiff.to_vec();
            out[e + 8..e + 10].copy_from_slice(&wr16(next_orientation(cur, cw), le));
            return Ok(out);
        }
    }
    // 沒有方向標記：把 IFD0 複製到最後面、加上一筆，再把開頭的指標指過去（其他資料的位置都不變）
    let mut out = tiff.to_vec();
    while out.len() % 2 != 0 {
        out.push(0);
    }
    let new_ifd = out.len();
    let mut entries: Vec<[u8; 12]> = (0..n).map(|k| tiff[ifd + 2 + k * 12..ifd + 14 + k * 12].try_into().unwrap()).collect();
    let mut ent = [0u8; 12];
    ent[0..2].copy_from_slice(&wr16(0x0112, le));
    ent[2..4].copy_from_slice(&wr16(3, le));
    ent[4..8].copy_from_slice(&wr32(1, le));
    ent[8..10].copy_from_slice(&wr16(next_orientation(1, cw), le));
    entries.push(ent);
    entries.sort_by_key(|e| rd16(&e[0..2], le));
    out.extend_from_slice(&wr16(entries.len() as u16, le));
    for e in &entries {
        out.extend_from_slice(e);
    }
    out.extend_from_slice(&tiff[entries_end..entries_end + 4]); // 下一個 IFD 的位置照舊
    out[4..8].copy_from_slice(&wr32(new_ifd as u32, le));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn orientation(jpeg: &[u8]) -> Option<u32> {
        let ex = exif::Reader::new().read_from_container(&mut std::io::Cursor::new(jpeg)).ok()?;
        ex.get_field(exif::Tag::Orientation, exif::In::PRIMARY)?.value.get_uint(0)
    }

    fn plain_jpeg() -> Vec<u8> {
        let img = image::RgbImage::from_pixel(8, 4, image::Rgb([200, 30, 30]));
        let mut buf = Vec::new();
        image::DynamicImage::ImageRgb8(img).write_to(&mut std::io::Cursor::new(&mut buf), image::ImageFormat::Jpeg).unwrap();
        buf
    }

    /// 有 EXIF（含拍攝日期）但沒有方向標記：加上方向，日期要保留
    #[test]
    fn exif_without_orientation() {
        for le in [true, false] {
            let date = b"2023:08:15 10:30:00\0";
            let mut t = Vec::new();
            t.extend_from_slice(if le { b"II*\0" } else { b"MM\0*" });
            t.extend_from_slice(&wr32(8, le));
            t.extend_from_slice(&wr16(1, le));
            t.extend_from_slice(&wr16(0x0132, le));
            t.extend_from_slice(&wr16(2, le));
            t.extend_from_slice(&wr32(20, le));
            t.extend_from_slice(&wr32(26, le)); // 日期放在 IFD 後面
            t.extend_from_slice(&wr32(0, le));
            t.extend_from_slice(date);
            let j = plain_jpeg();
            let mut x = j[..2].to_vec();
            x.extend_from_slice(&[0xFF, 0xE1]);
            x.extend_from_slice(&((t.len() + 8) as u16).to_be_bytes());
            x.extend_from_slice(b"Exif\0\0");
            x.extend_from_slice(&t);
            x.extend_from_slice(&j[2..]);
            let r = rotate_jpeg(&x, false).unwrap();
            assert_eq!(orientation(&r), Some(8));
            let ex = exif::Reader::new().read_from_container(&mut std::io::Cursor::new(&r)).unwrap();
            let d = ex.get_field(exif::Tag::DateTime, exif::In::PRIMARY).unwrap().display_value().to_string();
            assert!(d.contains("2023-08-15"), "{d}");
            // 再轉一次：這次走「改現有標記」
            assert_eq!(orientation(&rotate_jpeg(&r, false).unwrap()), Some(3));
        }
    }

    #[test]
    fn cycle() {
        assert_eq!(next_orientation(1, true), 6);
        assert_eq!(next_orientation(6, false), 1);
        let mut o = 1;
        for _ in 0..4 {
            o = next_orientation(o, true);
        }
        assert_eq!(o, 1);
    }

    #[test]
    fn jpeg_without_exif() {
        let j = plain_jpeg();
        let r = rotate_jpeg(&j, true).unwrap();
        assert_eq!(orientation(&r), Some(6));
        let r2 = rotate_jpeg(&r, true).unwrap();
        assert_eq!(orientation(&r2), Some(3));
        // 影像資料沒被動到
        assert!(r2.ends_with(&j[2..]));
        assert!(image::load_from_memory(&r2).is_ok());
    }
}
