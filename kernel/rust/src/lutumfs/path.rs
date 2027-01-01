//! LutumFS: разрешение путей и проверка имён.

use alloc::string::String;
use alloc::vec::Vec;

use super::types::*;

pub fn get_dir_path(dir_inode: u16) -> String {
    if dir_inode == ROOT_INODE {
        return String::from("/");
    }
    let st = FS.lock();
    if !st.mounted {
        return String::from("/");
    }

    let mut parts: Vec<String> = Vec::new();
    let mut cur = dir_inode;
    let mut guard = 0;

    while cur != ROOT_INODE && (cur as usize) < st.inodes.len() && guard < 32 {
        let inode = st.inodes[cur as usize];
        if inode.kind != EntryKind::Dir as u8 {
            break;
        }
        parts.push(inode.get_name());
        cur = inode.parent_inode;
        guard += 1;
    }

    if parts.is_empty() {
        return String::from("/");
    }

    let mut full = String::new();
    for part in parts.iter().rev() {
        full.push('/');
        full.push_str(part);
    }
    full
}

pub fn get_parent_dir(dir_inode: u16) -> u16 {
    if dir_inode == ROOT_INODE {
        return ROOT_INODE;
    }
    let st = FS.lock();
    if !st.mounted {
        return ROOT_INODE;
    }
    if let Some(inode) = st.inodes.get(dir_inode as usize) {
        if inode.kind == EntryKind::Dir as u8 {
            return inode.parent_inode;
        }
    }
    ROOT_INODE
}

pub fn resolve_dir_path_locked(
    st: &LutumFsState,
    cwd_inode: u16,
    path: &str,
) -> Result<u16, &'static str> {
    let trimmed = path.trim();
    if trimmed.is_empty() || trimmed == "." {
        return Ok(cwd_inode);
    }
    if trimmed == "/" {
        return Ok(ROOT_INODE);
    }

    let mut cur = if trimmed.starts_with('/') {
        ROOT_INODE
    } else {
        cwd_inode
    };

    for seg in trimmed.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            if cur != ROOT_INODE {
                cur = st
                    .inodes
                    .get(cur as usize)
                    .map(|i| i.parent_inode)
                    .unwrap_or(ROOT_INODE);
            }
            continue;
        }

        let mut found = None;
        for (idx, inode) in st.inodes.iter().enumerate() {
            if inode.kind == EntryKind::Dir as u8
                && inode.parent_inode == cur
                && inode.get_name() == seg
            {
                found = Some(idx as u16);
                break;
            }
        }
        cur = found.ok_or("Директория не найдена")?;
    }

    Ok(cur)
}

/// Разрешает путь к директории относительно `cwd_inode`
pub fn resolve_dir_path(cwd_inode: u16, path: &str) -> Result<u16, &'static str> {
    let st = FS.lock();
    if !st.mounted {
        return Err("LutumFS не смонтирована");
    }
    resolve_dir_path_locked(&st, cwd_inode, path)
}

/// Проверяет имя файла или папки: не пустое, не "."/"..", без '/' и управляющих символов.
pub fn is_valid_name(name: &str) -> bool {
    if name.is_empty() || name == "." || name == ".." || name.len() > MAX_NAME_LEN {
        return false;
    }
    for ch in name.chars() {
        if ch == '/' || ch == '\\' || ch.is_control() {
            return false;
        }
    }
    true
}

/// Разбирает путь `/a/b/file.txt` на `(parent_dir_inode, "file.txt")`
pub fn resolve_parent_and_name_locked(
    st: &LutumFsState,
    cwd_inode: u16,
    raw_path: &str,
) -> Result<(u16, String), &'static str> {
    let trimmed = raw_path.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err("Пустое имя");
    }

    if let Some(slash_pos) = trimmed.rfind('/') {
        let dir_part = if slash_pos == 0 {
            "/"
        } else {
            &trimmed[..slash_pos]
        };
        let name_part = &trimmed[slash_pos + 1..];
        if !is_valid_name(name_part) {
            return Err("Некорректное имя");
        }
        let parent_id = resolve_dir_path_locked(st, cwd_inode, dir_part)?;
        Ok((parent_id, String::from(name_part)))
    } else {
        if !is_valid_name(trimmed) {
            return Err("Некорректное имя");
        }
        Ok((cwd_inode, String::from(trimmed)))
    }
}
