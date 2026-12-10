//! 垃圾桶：刪除不再是永久刪除，而是搬到分享資料夾裡的 `.homedrop-trash/`。
//!
//!   .homedrop-trash/<id>/<原始名稱>     被刪除的檔案或資料夾（同一顆硬碟內搬移，瞬間完成）
//!   .homedrop-trash/<id>.json           原本的位置、誰刪的、什麼時候、大小
//!
//! 網頁刪除與 Finder / 檔案總管（WebDAV）刪除都會進垃圾桶；超過設定天數自動清掉。

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const DIR: &str = ".homedrop-trash";

#[derive(Serialize, Deserialize, Clone)]
pub struct Meta {
    pub id: String,
    pub share: String,
    /// 分享內的原始相對路徑："照片/2024/a.jpg"
    pub rel: String,
    pub name: String,
    pub dir: bool,
    pub size: u64,
    pub deleted_at: u64,
    pub deleted_by: String,
}

fn trash_dir(share_root: &Path) -> PathBuf {
    share_root.join(DIR)
}

/// 資料夾總大小（刪除時算一次存起來）
fn size_of(p: &Path) -> u64 {
    let Ok(md) = std::fs::symlink_metadata(p) else { return 0 };
    if !md.is_dir() {
        return md.len();
    }
    let mut total = 0;
    let mut stack = vec![p.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            match e.file_type() {
                Ok(t) if t.is_dir() => stack.push(e.path()),
                Ok(t) if t.is_file() => total += e.metadata().map(|m| m.len()).unwrap_or(0),
                _ => {}
            }
        }
    }
    total
}

/// 把檔案 / 資料夾搬進垃圾桶
pub fn move_to_trash(share_name: &str, share_root: &Path, rel: &[String], path: &Path, by: &str) -> std::io::Result<Meta> {
    let td = trash_dir(share_root);
    std::fs::create_dir_all(&td)?;
    #[cfg(windows)]
    {
        // Windows：設成隱藏資料夾
        let mut c = std::process::Command::new("attrib");
        c.args(["+h"]).arg(&td);
        crate::desktop::no_window(&mut c);
        let _ = c.status();
    }
    let id = format!("{}-{}", crate::monitor::now_secs(), crate::config::random_hex(4));
    let name = rel.last().cloned().unwrap_or_default();
    let md = std::fs::symlink_metadata(path)?;
    let meta = Meta {
        id: id.clone(),
        share: share_name.into(),
        rel: rel.join("/"),
        name: name.clone(),
        dir: md.is_dir(),
        size: size_of(path),
        deleted_at: crate::monitor::now_secs(),
        deleted_by: by.into(),
    };
    let slot = td.join(&id);
    std::fs::create_dir(&slot)?;
    if let Err(e) = std::fs::rename(path, slot.join(&name)) {
        let _ = std::fs::remove_dir(&slot);
        return Err(e);
    }
    std::fs::write(td.join(format!("{id}.json")), serde_json::to_vec_pretty(&meta)?)?;
    Ok(meta)
}

pub fn list(share_root: &Path) -> Vec<Meta> {
    let td = trash_dir(share_root);
    let Ok(rd) = std::fs::read_dir(&td) else { return vec![] };
    let mut v: Vec<Meta> = rd
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| serde_json::from_slice(&std::fs::read(e.path()).ok()?).ok())
        .collect();
    v.sort_by(|a, b| b.deleted_at.cmp(&a.deleted_at));
    v
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() < 40 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// 還原到原本的位置；原位置已有同名檔案就自動加 (2)。原資料夾不見了會重建。
pub fn restore(share_root: &Path, id: &str) -> std::io::Result<String> {
    if !valid_id(id) {
        return Err(std::io::Error::other("id 不合法"));
    }
    let td = trash_dir(share_root);
    let meta: Meta = serde_json::from_slice(&std::fs::read(td.join(format!("{id}.json")))?)?;
    let mut dest = share_root.to_path_buf();
    for seg in meta.rel.split('/').filter(|s| !s.is_empty()) {
        if seg == ".." || seg == "." {
            return Err(std::io::Error::other("路徑不合法"));
        }
        dest.push(seg);
    }
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if dest.exists() {
        dest = crate::upload::unique_name(&dest);
    }
    std::fs::rename(td.join(id).join(&meta.name), &dest)?;
    let _ = std::fs::remove_dir(td.join(id));
    std::fs::remove_file(td.join(format!("{id}.json")))?;
    Ok(dest.strip_prefix(share_root).map(|p| p.to_string_lossy().replace('\\', "/")).unwrap_or_default())
}

/// 永久刪除一項
pub fn purge(share_root: &Path, id: &str) -> std::io::Result<()> {
    if !valid_id(id) {
        return Err(std::io::Error::other("id 不合法"));
    }
    let td = trash_dir(share_root);
    let slot = td.join(id);
    if slot.exists() {
        std::fs::remove_dir_all(&slot)?;
    }
    let _ = std::fs::remove_file(td.join(format!("{id}.json")));
    Ok(())
}

/// 清掉超過 days 天的項目；回傳清掉幾項
pub fn purge_older(share_root: &Path, days: u32) -> usize {
    if days == 0 {
        return 0;
    }
    let cutoff = crate::monitor::now_secs().saturating_sub(days as u64 * 86400);
    let old: Vec<String> = list(share_root).into_iter().filter(|m| m.deleted_at < cutoff).map(|m| m.id).collect();
    old.iter().filter(|id| purge(share_root, id).is_ok()).count()
}
