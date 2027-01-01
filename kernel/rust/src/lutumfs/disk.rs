//! LutumFS: чтение/запись блоков, форматирование и монтирование.

use crate::ata;
use alloc::vec;
use alloc::vec::Vec;

use super::dir::*;
use super::file::*;
use super::path::*;
use super::types::*;

pub fn read_block(
    drive_idx: usize,
    block_idx: u32,
    buf: &mut [u8; BLOCK_SIZE],
) -> Result<(), &'static str> {
    let lba = (block_idx as u64) * (SECTORS_PER_BLOCK as u64);
    ata::read_sectors(drive_idx, lba, SECTORS_PER_BLOCK, buf)
}

pub fn write_block(
    drive_idx: usize,
    block_idx: u32,
    buf: &[u8; BLOCK_SIZE],
) -> Result<(), &'static str> {
    let lba = (block_idx as u64) * (SECTORS_PER_BLOCK as u64);
    ata::write_sectors(drive_idx, lba, SECTORS_PER_BLOCK, buf)
}

pub fn bitmap_get(bitmap: &[u8], block: u32) -> bool {
    let idx = (block as usize) / 8;
    let bit = (block as usize) % 8;
    if idx >= bitmap.len() {
        return true;
    }
    (bitmap[idx] >> bit) & 1 != 0
}

pub fn bitmap_set(bitmap: &mut [u8], block: u32, used: bool) {
    let idx = (block as usize) / 8;
    let bit = (block as usize) % 8;
    if idx >= bitmap.len() {
        return;
    }
    if used {
        bitmap[idx] |= 1 << bit;
    } else {
        bitmap[idx] &= !(1 << bit);
    }
}

pub fn load_bitmap_from_disk(drive_idx: usize) -> Result<Vec<u8>, &'static str> {
    let mut bitmap = vec![0u8; (BITMAP_BLOCKS as usize) * BLOCK_SIZE];
    let mut blk = [0u8; BLOCK_SIZE];
    for i in 0..BITMAP_BLOCKS {
        read_block(drive_idx, BITMAP_START_BLOCK + i, &mut blk)?;
        let off = (i as usize) * BLOCK_SIZE;
        bitmap[off..off + BLOCK_SIZE].copy_from_slice(&blk);
    }
    Ok(bitmap)
}

pub fn save_bitmap_locked(st: &mut LutumFsState) -> Result<(), &'static str> {
    let drive_idx = st.drive_idx;
    let mut blk = [0u8; BLOCK_SIZE];
    for i in 0..BITMAP_BLOCKS {
        let off = (i as usize) * BLOCK_SIZE;
        blk.copy_from_slice(&st.bitmap[off..off + BLOCK_SIZE]);
        write_block(drive_idx, BITMAP_START_BLOCK + i, &blk)?;
    }
    Ok(())
}

pub fn load_inodes_from_disk(drive_idx: usize) -> Result<Vec<DiskInode>, &'static str> {
    let mut inodes = Vec::with_capacity(MAX_INODES);
    let per_block = BLOCK_SIZE / INODE_SIZE;

    for b in 0..INODE_TABLE_BLOCKS {
        let mut blk = [0u8; BLOCK_SIZE];
        read_block(drive_idx, INODE_TABLE_START_BLOCK + b, &mut blk)?;
        for slot in 0..per_block {
            let off = slot * INODE_SIZE;
            let inode =
                unsafe { core::ptr::read_unaligned(blk.as_ptr().add(off) as *const DiskInode) };
            inodes.push(inode);
        }
    }
    Ok(inodes)
}

/// Обновляет inode в кэше памяти и записывает его блок на диск.
pub fn save_inode_locked(
    st: &mut LutumFsState,
    inode_idx: usize,
    inode: &DiskInode,
) -> Result<(), &'static str> {
    let drive_idx = st.drive_idx;
    let per_block = BLOCK_SIZE / INODE_SIZE;
    let block_offset = (inode_idx / per_block) as u32;

    st.inodes[inode_idx] = *inode;

    let mut blk = [0u8; BLOCK_SIZE];
    let base = (block_offset as usize) * per_block;
    for slot in 0..per_block {
        let idx = base + slot;
        if idx < st.inodes.len() {
            unsafe {
                core::ptr::write_unaligned(
                    blk.as_mut_ptr().add(slot * INODE_SIZE) as *mut DiskInode,
                    st.inodes[idx],
                );
            }
        }
    }
    write_block(drive_idx, INODE_TABLE_START_BLOCK + block_offset, &blk)
}

pub fn alloc_data_block(bitmap: &mut [u8], total_blocks: u32) -> Option<u32> {
    for b in DATA_START_BLOCK..total_blocks {
        if !bitmap_get(bitmap, b) {
            bitmap_set(bitmap, b, true);
            return Some(b);
        }
    }
    None
}

pub fn format_locked(
    st: &mut LutumFsState,
    drive_idx: usize,
    total_blocks: u32,
) -> Result<(), &'static str> {
    let mut sb_blk = [0u8; BLOCK_SIZE];
    let mut sb = DiskSuperblock {
        magic: *MAGIC,
        version: FS_VERSION,
        block_size: BLOCK_SIZE as u32,
        total_blocks,
        inode_count: MAX_INODES as u32,
        label: [0; 32],
        reserved: [0; 4040],
    };
    let lbl = b"LutumOS_System";
    sb.label[..lbl.len()].copy_from_slice(lbl);

    unsafe {
        core::ptr::write_unaligned(sb_blk.as_mut_ptr() as *mut DiskSuperblock, sb);
    }
    write_block(drive_idx, SUPERBLOCK_BLOCK, &sb_blk)?;

    let mut bitmap = vec![0u8; (BITMAP_BLOCKS as usize) * BLOCK_SIZE];
    for b in 0..DATA_START_BLOCK {
        bitmap_set(&mut bitmap, b, true);
    }
    let inodes = vec![DiskInode::empty(); MAX_INODES];

    st.mounted = true;
    st.drive_idx = drive_idx;
    st.total_blocks = total_blocks;
    st.bitmap = bitmap;
    st.inodes = inodes;
    save_bitmap_locked(st)?;

    let empty_blk = [0u8; BLOCK_SIZE];
    for i in 0..INODE_TABLE_BLOCKS {
        write_block(drive_idx, INODE_TABLE_START_BLOCK + i, &empty_blk)?;
    }

    Ok(())
}

pub fn populate_system_tree() {
    let _ = create_dir_in(ROOT_INODE, "System");
    let _ = create_dir_in(ROOT_INODE, "Users");
    let _ = create_dir_in(ROOT_INODE, "Docs");

    if let Ok(sys_id) = resolve_dir_path(ROOT_INODE, "/System") {
        let _ = write_file_in(
            sys_id,
            "kernel.cfg",
            b"[LutumOS Kernel]\narch=x86_64\npaging=4level_4kb\ntimer_hz=100\nfs=LutumFS_v3\nmax_file_mb=4\nmax_inodes=1024\n",
        );
        let _ = write_file_in(
            sys_id,
            "drivers.inf",
            b"[Loaded Drivers]\n1. ps2_kbd (EN/RU)\n2. ps2_mouse\n3. ata_pio (LBA28/48)\n4. pcie_nvme (DMA)\n5. vesa_fb (1920x1080)\n",
        );
    }

    if let Ok(usr_id) = resolve_dir_path(ROOT_INODE, "/Users") {
        let _ = write_file_in(
            usr_id,
            "profile.txt",
            b"Polzovatel: Admin\nTema: LutumOS Teal Dark\nRaskladka: EN / RU (Alt+Shift)\n",
        );
    }

    if let Ok(docs_id) = resolve_dir_path(ROOT_INODE, "/Docs") {
        let _ = write_file_in(
            docs_id,
            "welcome.txt",
            b"Dobro pozhalovat v LutumFS v3.0!\nFaily do 4 MB (12 pryamyh + 1 kosvennyy blok), do 1024 inode.\nIspolzuite komandy: ls, cd, pwd, mkdir, cat, write, touch, rm, df, mkfs.\n",
        );
    }
}

pub fn init() {
    let drives = ata::list_drives();
    let target = match drives.get(1) {
        Some(d) => d,
        None => return,
    };

    let drive_idx = target.index;
    let total_blocks = ((target.sectors / (SECTORS_PER_BLOCK as u64)) as u32).min(MAX_BLOCKS);
    if total_blocks <= DATA_START_BLOCK + 4 {
        return;
    }

    let mut sb_blk = [0u8; BLOCK_SIZE];
    if read_block(drive_idx, SUPERBLOCK_BLOCK, &mut sb_blk).is_err() {
        return;
    }

    let valid_magic = &sb_blk[0..8] == MAGIC;
    let disk_version = u32::from_le_bytes([sb_blk[8], sb_blk[9], sb_blk[10], sb_blk[11]]);

    let freshly_formatted = {
        let mut st = FS.lock();
        if !valid_magic || disk_version != FS_VERSION {
            if format_locked(&mut st, drive_idx, total_blocks).is_err() {
                return;
            }
            true
        } else {
            match load_state_from_disk(&mut st, drive_idx, total_blocks) {
                Ok(()) => false,
                Err(_) => {
                    if format_locked(&mut st, drive_idx, total_blocks).is_err() {
                        return;
                    }
                    true
                }
            }
        }
    };

    if freshly_formatted {
        populate_system_tree();
    }
}

pub fn load_state_from_disk(
    st: &mut LutumFsState,
    drive_idx: usize,
    total_blocks: u32,
) -> Result<(), &'static str> {
    let bitmap = load_bitmap_from_disk(drive_idx)?;
    let inodes = load_inodes_from_disk(drive_idx)?;
    st.mounted = true;
    st.drive_idx = drive_idx;
    st.total_blocks = total_blocks;
    st.bitmap = bitmap;
    st.inodes = inodes;
    Ok(())
}

pub fn format() -> Result<(), &'static str> {
    {
        let mut st = FS.lock();
        if !st.mounted {
            return Err("LutumFS не смонтирована");
        }
        let (drive_idx, total_blocks) = (st.drive_idx, st.total_blocks);
        format_locked(&mut st, drive_idx, total_blocks)?;
    }
    populate_system_tree();
    Ok(())
}
