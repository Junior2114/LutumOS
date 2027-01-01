//! LutumFS: чтение и запись файлов.

use crate::timer;
use alloc::vec::Vec;

use super::disk::*;
use super::path::*;
use super::types::*;

/// Освобождает все блоки файла (прямые, косвенный и его содержимое) в битовой карте.
pub fn free_inode_blocks_locked(
    st: &mut LutumFsState,
    inode: &DiskInode,
) -> Result<(), &'static str> {
    let drive_idx = st.drive_idx;
    let mut to_free: Vec<u32> = Vec::with_capacity(DIRECT_BLOCKS + POINTERS_PER_BLOCK + 1);
    let blocks = inode.blocks;
    let indirect = inode.indirect;

    for &b in blocks.iter() {
        if b >= DATA_START_BLOCK && b < st.total_blocks {
            to_free.push(b);
        }
    }

    if indirect >= DATA_START_BLOCK && indirect < st.total_blocks {
        let mut iblk = [0u8; BLOCK_SIZE];
        if read_block(drive_idx, indirect, &mut iblk).is_ok() {
            for i in 0..POINTERS_PER_BLOCK {
                let off = i * 4;
                let b =
                    u32::from_le_bytes([iblk[off], iblk[off + 1], iblk[off + 2], iblk[off + 3]]);
                if b >= DATA_START_BLOCK && b < st.total_blocks {
                    to_free.push(b);
                }
            }
        }
        // Косвенный блок освобождаем в любом случае, даже если его данные
        // не удалось прочитать: номер блока известен.
        to_free.push(indirect);
    }

    for b in to_free {
        if b < st.total_blocks {
            bitmap_set(&mut st.bitmap, b, false);
        }
    }
    Ok(())
}

pub fn write_file_in(cwd_inode: u16, path: &str, data: &[u8]) -> Result<(), &'static str> {
    if data.len() > MAX_FILE_SIZE {
        return Err("Файл превышает лимит 4 МБ");
    }

    let mut st = FS.lock();
    if !st.mounted {
        return Err("LutumFS не смонтирована");
    }
    let (parent_id, file_name) = resolve_parent_and_name_locked(&st, cwd_inode, path)?;

    let mut target_idx: Option<usize> = None;
    let mut free_idx: Option<usize> = None;

    for (idx, inode) in st.inodes.iter().enumerate() {
        if inode.kind == 0 {
            if free_idx.is_none() {
                free_idx = Some(idx);
            }
        } else if inode.parent_inode == parent_id && inode.get_name() == file_name {
            if inode.kind == EntryKind::Dir as u8 {
                return Err("Нельзя перезаписать папку как файл");
            }
            target_idx = Some(idx);
            break;
        }
    }

    let slot_idx = target_idx
        .or(free_idx)
        .ok_or("Достигнут лимит файлов (1024)")?;
    let old_inode = st.inodes[slot_idx];
    let drive_idx = st.drive_idx;
    let total_blocks = st.total_blocks;

    let needed_blocks = if data.is_empty() {
        0
    } else {
        data.len().div_ceil(BLOCK_SIZE)
    };

    // Сначала выделяем новые блоки. Старые блоки файла ещё заняты, поэтому
    // их нельзя занять повторно, пока новый inode не записан на диск.
    let mut block_numbers: Vec<u32> = Vec::with_capacity(needed_blocks);
    for _ in 0..needed_blocks {
        let blk_num =
            alloc_data_block(&mut st.bitmap, total_blocks).ok_or("Недостаточно места на диске")?;
        block_numbers.push(blk_num);
    }

    // Косвенный блок выделяем сразу, чтобы битовая карта сохранялась согласованно.
    let indirect_num = if needed_blocks > DIRECT_BLOCKS {
        let n =
            alloc_data_block(&mut st.bitmap, total_blocks).ok_or("Недостаточно места на диске")?;
        Some(n)
    } else {
        None
    };
    // Сохраняем распределение до записи данных: при сбое диска файловая
    // система останется согласованной (блоки просто останутся занятыми).
    save_bitmap_locked(&mut st)?;

    let mut new_inode = DiskInode::empty();
    new_inode.kind = EntryKind::File as u8;
    new_inode.parent_inode = parent_id;
    new_inode.set_name(&file_name);
    new_inode.size = data.len() as u32;
    new_inode.created_sec = timer::get_seconds();

    // Пишем данные в прямые блоки и, при необходимости, в косвенный.
    let mut indirect_buf = [0u8; BLOCK_SIZE];
    for (i, &blk_num) in block_numbers.iter().enumerate() {
        if i < DIRECT_BLOCKS {
            new_inode.blocks[i] = blk_num;
        } else {
            let off = (i - DIRECT_BLOCKS) * 4;
            indirect_buf[off..off + 4].copy_from_slice(&blk_num.to_le_bytes());
        }

        let mut blk_buf = [0u8; BLOCK_SIZE];
        let start = i * BLOCK_SIZE;
        let end = (start + BLOCK_SIZE).min(data.len());
        blk_buf[..(end - start)].copy_from_slice(&data[start..end]);
        write_block(drive_idx, blk_num, &blk_buf)?;
    }

    if let Some(n) = indirect_num {
        new_inode.indirect = n;
    }

    if needed_blocks > DIRECT_BLOCKS {
        if let Some(n) = indirect_num {
            write_block(drive_idx, n, &indirect_buf)?;
        }
    }

    // Записываем новый inode, затем освобождаем блоки старой версии файла.
    save_inode_locked(&mut st, slot_idx, &new_inode)?;
    if old_inode.kind != 0 {
        free_inode_blocks_locked(&mut st, &old_inode)?;
    }
    save_bitmap_locked(&mut st)?;
    Ok(())
}

pub fn read_one_block(
    drive_idx: usize,
    blk_num: u32,
    total_blocks: u32,
    out: &mut Vec<u8>,
    remaining: &mut usize,
) -> Result<(), &'static str> {
    if *remaining == 0 {
        return Ok(());
    }
    if blk_num < DATA_START_BLOCK || blk_num >= total_blocks {
        return Err("Повреждён указатель блока в LutumFS");
    }
    let mut blk_buf = [0u8; BLOCK_SIZE];
    read_block(drive_idx, blk_num, &mut blk_buf)?;
    let take = (*remaining).min(BLOCK_SIZE);
    out.extend_from_slice(&blk_buf[..take]);
    *remaining -= take;
    Ok(())
}

pub fn read_file_in(cwd_inode: u16, path: &str) -> Result<Vec<u8>, &'static str> {
    let st = FS.lock();
    if !st.mounted {
        return Err("LutumFS не смонтирована");
    }
    let (parent_id, file_name) = resolve_parent_and_name_locked(&st, cwd_inode, path)?;
    let drive_idx = st.drive_idx;
    let total_blocks = st.total_blocks;

    let mut found: Option<DiskInode> = None;
    for inode in st.inodes.iter() {
        if inode.kind == EntryKind::File as u8
            && inode.parent_inode == parent_id
            && inode.get_name() == file_name
        {
            found = Some(*inode);
            break;
        }
    }
    let inode = found.ok_or("Файл не найден")?;

    let inode_size = inode.size as usize;
    let direct = inode.blocks;
    let indirect = inode.indirect;
    let total_size = inode_size.min(MAX_FILE_SIZE);
    let mut out = Vec::with_capacity(total_size);
    let mut remaining = total_size;

    for &blk_num in direct.iter() {
        if remaining == 0 {
            break;
        }
        read_one_block(drive_idx, blk_num, total_blocks, &mut out, &mut remaining)?;
    }

    if remaining > 0 {
        if indirect < DATA_START_BLOCK || indirect >= total_blocks {
            return Err("Повреждён указатель косвенного блока в LutumFS");
        }
        let mut iblk = [0u8; BLOCK_SIZE];
        read_block(drive_idx, indirect, &mut iblk)?;
        let mut pos = 0usize;
        while remaining > 0 && pos < POINTERS_PER_BLOCK {
            let off = pos * 4;
            let b = u32::from_le_bytes([iblk[off], iblk[off + 1], iblk[off + 2], iblk[off + 3]]);
            read_one_block(drive_idx, b, total_blocks, &mut out, &mut remaining)?;
            pos += 1;
        }
        if remaining > 0 {
            return Err("Файл повреждён: не хватает блоков данных");
        }
    }

    Ok(out)
}
