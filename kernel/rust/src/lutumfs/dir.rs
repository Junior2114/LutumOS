//! LutumFS: операции с папками, fsck и статистика.

use alloc::vec::Vec;

use crate::timer;

use super::disk::*;
use super::file::*;
use super::path::*;
use super::types::*;

pub fn list_dir(dir_inode: u16) -> Result<Vec<FileEntry>, &'static str> {
    let st = FS.lock();
    if !st.mounted {
        return Err("LutumFS не смонтирована");
    }

    let mut dirs = Vec::new();
    let mut files = Vec::new();

    for (idx, inode) in st.inodes.iter().enumerate() {
        if inode.parent_inode != dir_inode {
            continue;
        }
        match inode.kind {
            2 => dirs.push(FileEntry {
                inode_idx: idx as u16,
                parent_inode: inode.parent_inode,
                name: inode.get_name(),
                kind: EntryKind::Dir,
                size: 0,
                created_sec: inode.created_sec,
            }),
            1 => files.push(FileEntry {
                inode_idx: idx as u16,
                parent_inode: inode.parent_inode,
                name: inode.get_name(),
                kind: EntryKind::File,
                size: inode.size,
                created_sec: inode.created_sec,
            }),
            _ => {}
        }
    }

    // Как в Windows: сначала папки, затем файлы; внутри каждой группы — по имени.
    dirs.sort_by(|a, b| a.name.cmp(&b.name));
    files.sort_by(|a, b| a.name.cmp(&b.name));
    dirs.extend(files);
    Ok(dirs)
}

pub fn create_dir_in(cwd_inode: u16, path: &str) -> Result<u16, &'static str> {
    let mut st = FS.lock();
    if !st.mounted {
        return Err("LutumFS не смонтирована");
    }
    let (parent_id, dir_name) = resolve_parent_and_name_locked(&st, cwd_inode, path)?;

    let mut free_idx = None;
    for (idx, inode) in st.inodes.iter().enumerate() {
        if inode.kind == 0 {
            if free_idx.is_none() {
                free_idx = Some(idx);
            }
        } else if inode.parent_inode == parent_id && inode.get_name() == dir_name {
            return Err("Папка или файл с таким именем уже существует");
        }
    }

    let slot_idx = free_idx.ok_or("Достигнут лимит записей (1024)")?;
    let mut new_dir = DiskInode::empty();
    new_dir.kind = EntryKind::Dir as u8;
    new_dir.parent_inode = parent_id;
    new_dir.set_name(&dir_name);
    new_dir.created_sec = timer::get_seconds();

    save_inode_locked(&mut st, slot_idx, &new_dir)?;
    Ok(slot_idx as u16)
}

pub fn remove_entry_in(cwd_inode: u16, path: &str) -> Result<(), &'static str> {
    let mut st = FS.lock();
    if !st.mounted {
        return Err("LutumFS не смонтирована");
    }
    let (parent_id, entry_name) = resolve_parent_and_name_locked(&st, cwd_inode, path)?;

    let mut target: Option<(usize, DiskInode)> = None;
    for (idx, inode) in st.inodes.iter().enumerate() {
        if inode.kind != 0 && inode.parent_inode == parent_id && inode.get_name() == entry_name {
            target = Some((idx, *inode));
            break;
        }
    }
    let (idx, inode) = target.ok_or("Файл или папка не найдены")?;

    if inode.kind == EntryKind::Dir as u8 {
        let target_dir_id = idx as u16;
        let has_children = st
            .inodes
            .iter()
            .any(|child| child.kind != 0 && child.parent_inode == target_dir_id);
        if has_children {
            return Err("Папка не пуста (сначала удалите файлы внутри)");
        }
    } else {
        free_inode_blocks_locked(&mut st, &inode)?;
        save_bitmap_locked(&mut st)?;
    }

    save_inode_locked(&mut st, idx, &DiskInode::empty())?;
    Ok(())
}

/// Переименовывает файл или папку в пределах одной директории.
pub fn rename_entry_in(cwd_inode: u16, old_path: &str, new_name: &str) -> Result<(), &'static str> {
    let new_name = new_name.trim();
    if new_name.is_empty() {
        return Err("Пустое имя");
    }
    if new_name == "." || new_name == ".." || new_name.contains('/') {
        return Err("Некорректное имя");
    }
    if new_name.len() > MAX_NAME_LEN {
        return Err("Имя слишком длинное");
    }

    let mut st = FS.lock();
    if !st.mounted {
        return Err("LutumFS не смонтирована");
    }
    let (parent_id, old_name) = resolve_parent_and_name_locked(&st, cwd_inode, old_path)?;

    let mut target_idx: Option<usize> = None;
    for (idx, inode) in st.inodes.iter().enumerate() {
        if inode.kind != 0 && inode.parent_inode == parent_id && inode.get_name() == old_name {
            target_idx = Some(idx);
            break;
        }
    }
    let idx = target_idx.ok_or("Файл или папка не найдены")?;
    if old_name == new_name {
        return Ok(());
    }
    for inode in st.inodes.iter() {
        if inode.kind != 0 && inode.parent_inode == parent_id && inode.get_name() == new_name {
            return Err("Имя уже занято");
        }
    }

    let mut inode = st.inodes[idx];
    inode.set_name(new_name);
    save_inode_locked(&mut st, idx, &inode)?;
    Ok(())
}

/// Проверяет и восстанавливает битовую карту блоков по данным inode.
pub fn fsck() -> Result<(), &'static str> {
    let mut st = FS.lock();
    if !st.mounted {
        return Err("LutumFS не смонтирована");
    }
    let drive_idx = st.drive_idx;
    let total_blocks = st.total_blocks;

    // Сбрасываем карту и заново помечаем занятые блоки.
    for byte in st.bitmap.iter_mut() {
        *byte = 0;
    }
    for b in 0..DATA_START_BLOCK {
        bitmap_set(&mut st.bitmap, b, true);
    }

    let inode_count = st.inodes.len();
    for idx in 0..inode_count {
        let inode = st.inodes[idx];
        if inode.kind != EntryKind::File as u8 {
            continue;
        }
        let blocks = inode.blocks;
        let indirect = inode.indirect;
        for &b in blocks.iter() {
            if b >= DATA_START_BLOCK && b < total_blocks {
                bitmap_set(&mut st.bitmap, b, true);
            }
        }
        if indirect >= DATA_START_BLOCK && indirect < total_blocks {
            bitmap_set(&mut st.bitmap, indirect, true);
            let mut iblk = [0u8; BLOCK_SIZE];
            if read_block(drive_idx, indirect, &mut iblk).is_ok() {
                for i in 0..POINTERS_PER_BLOCK {
                    let off = i * 4;
                    let b = u32::from_le_bytes([
                        iblk[off],
                        iblk[off + 1],
                        iblk[off + 2],
                        iblk[off + 3],
                    ]);
                    if b >= DATA_START_BLOCK && b < total_blocks {
                        bitmap_set(&mut st.bitmap, b, true);
                    }
                }
            }
        }
    }

    save_bitmap_locked(&mut st)?;
    Ok(())
}

pub fn stats() -> Result<FsStats, &'static str> {
    let st = FS.lock();
    if !st.mounted {
        return Err("LutumFS не смонтирована");
    }

    let mut used_blocks = 0u64;
    for b in 0..st.total_blocks {
        if bitmap_get(&st.bitmap, b) {
            used_blocks += 1;
        }
    }

    let file_count = st
        .inodes
        .iter()
        .filter(|i| i.kind == EntryKind::File as u8)
        .count();
    let dir_count = st
        .inodes
        .iter()
        .filter(|i| i.kind == EntryKind::Dir as u8)
        .count();
    let total_kb = (st.total_blocks as u64) * (BLOCK_SIZE as u64 / 1024);
    let used_kb = used_blocks * (BLOCK_SIZE as u64 / 1024);
    let free_kb = total_kb.saturating_sub(used_kb);

    Ok(FsStats {
        drive_idx: st.drive_idx,
        total_kb,
        used_kb,
        free_kb,
        file_count,
        dir_count,
        max_files: MAX_INODES,
    })
}
