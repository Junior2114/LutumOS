use crate::sync::IrqMutex;
use crate::{ata, timer};
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

pub const BLOCK_SIZE: usize = 4096;
const SECTORS_PER_BLOCK: u8 = 8;
const MAGIC: &[u8; 8] = b"LUTUMFS3";
const FS_VERSION: u32 = 3;

const SUPERBLOCK_BLOCK: u32 = 0;
const BITMAP_START_BLOCK: u32 = 1;
const BITMAP_BLOCKS: u32 = 4;
const INODE_TABLE_START_BLOCK: u32 = 5;
const INODE_TABLE_BLOCKS: u32 = 64; // 64 * 4 КБ / 256 байт = 1024 inode
const DATA_START_BLOCK: u32 = INODE_TABLE_START_BLOCK + INODE_TABLE_BLOCKS;

const MAX_INODES: usize = 1024;
const INODE_SIZE: usize = 256;
const MAX_NAME_LEN: usize = 188;
const DIRECT_BLOCKS: usize = 12;
const POINTERS_PER_BLOCK: usize = BLOCK_SIZE / 4; // 1024 ссылки в косвенном блоке
pub const MAX_FILE_SIZE: usize = (DIRECT_BLOCKS + POINTERS_PER_BLOCK) * BLOCK_SIZE; // ~4 МБ
const MAX_BLOCKS: u32 = BITMAP_BLOCKS * (BLOCK_SIZE as u32) * 8; // 131072 блока = 512 МБ
pub const ROOT_INODE: u16 = 0xFFFF;

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum EntryKind {
    Free = 0,
    File = 1,
    Dir = 2,
}

#[derive(Clone, Debug)]
pub struct FileEntry {
    pub inode_idx: u16,
    pub parent_inode: u16,
    pub name: String,
    pub kind: EntryKind,
    pub size: u32,
    pub created_sec: u64,
}

#[derive(Clone, Debug)]
pub struct FsStats {
    pub drive_idx: usize,
    pub total_kb: u64,
    pub used_kb: u64,
    pub free_kb: u64,
    pub file_count: usize,
    pub dir_count: usize,
    pub max_files: usize,
}

#[repr(C, packed)]
#[derive(Copy, Clone)]
struct DiskSuperblock {
    magic: [u8; 8],
    version: u32,
    block_size: u32,
    total_blocks: u32,
    inode_count: u32,
    label: [u8; 32],
    reserved: [u8; 4040],
}

#[repr(C, packed)]
#[derive(Copy, Clone)]
struct DiskInode {
    kind: u8,
    name_len: u8,
    parent_inode: u16, // 0xFFFF для корня '/', иначе индекс родительского Inode
    size: u32,
    created_sec: u64,
    blocks: [u32; DIRECT_BLOCKS], // 48 байт
    indirect: u32,                // номер косвенного блока со ссылками на данные
    name: [u8; MAX_NAME_LEN],     // 188 байт -> итого ровно 256 байт
}

const _: () = assert!(core::mem::size_of::<DiskInode>() == INODE_SIZE);

impl DiskInode {
    const fn empty() -> Self {
        Self {
            kind: 0,
            name_len: 0,
            parent_inode: ROOT_INODE,
            size: 0,
            created_sec: 0,
            blocks: [0; DIRECT_BLOCKS],
            indirect: 0,
            name: [0; MAX_NAME_LEN],
        }
    }

    fn get_name(&self) -> String {
        let len = (self.name_len as usize).min(MAX_NAME_LEN);
        match core::str::from_utf8(&self.name[..len]) {
            Ok(s) => String::from(s),
            Err(_) => String::from("<invalid_utf8>"),
        }
    }

    fn set_name(&mut self, s: &str) {
        self.name = [0; MAX_NAME_LEN];
        let mut bytes_len = 0usize;
        for ch in s.chars() {
            let clen = ch.len_utf8();
            if bytes_len + clen > MAX_NAME_LEN {
                break;
            }
            bytes_len += clen;
        }
        self.name[..bytes_len].copy_from_slice(&s.as_bytes()[..bytes_len]);
        self.name_len = bytes_len as u8;
    }
}

struct LutumFsState {
    mounted: bool,
    drive_idx: usize,
    total_blocks: u32,
    inodes: Vec<DiskInode>,
    bitmap: Vec<u8>,
}

static FS: IrqMutex<LutumFsState> = IrqMutex::new(LutumFsState {
    mounted: false,
    drive_idx: 1,
    total_blocks: 0,
    inodes: Vec::new(),
    bitmap: Vec::new(),
});

fn read_block(drive_idx: usize, block_idx: u32, buf: &mut [u8; BLOCK_SIZE]) -> Result<(), &'static str> {
    let lba = (block_idx as u64) * (SECTORS_PER_BLOCK as u64);
    ata::read_sectors(drive_idx, lba, SECTORS_PER_BLOCK, buf)
}

fn write_block(drive_idx: usize, block_idx: u32, buf: &[u8; BLOCK_SIZE]) -> Result<(), &'static str> {
    let lba = (block_idx as u64) * (SECTORS_PER_BLOCK as u64);
    ata::write_sectors(drive_idx, lba, SECTORS_PER_BLOCK, buf)
}

fn bitmap_get(bitmap: &[u8], block: u32) -> bool {
    let idx = (block as usize) / 8;
    let bit = (block as usize) % 8;
    if idx >= bitmap.len() {
        return true;
    }
    (bitmap[idx] >> bit) & 1 != 0
}

fn bitmap_set(bitmap: &mut [u8], block: u32, used: bool) {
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

fn load_bitmap_from_disk(drive_idx: usize) -> Result<Vec<u8>, &'static str> {
    let mut bitmap = vec![0u8; (BITMAP_BLOCKS as usize) * BLOCK_SIZE];
    let mut blk = [0u8; BLOCK_SIZE];
    for i in 0..BITMAP_BLOCKS {
        read_block(drive_idx, BITMAP_START_BLOCK + i, &mut blk)?;
        let off = (i as usize) * BLOCK_SIZE;
        bitmap[off..off + BLOCK_SIZE].copy_from_slice(&blk);
    }
    Ok(bitmap)
}

fn save_bitmap_locked(st: &mut LutumFsState) -> Result<(), &'static str> {
    let drive_idx = st.drive_idx;
    let mut blk = [0u8; BLOCK_SIZE];
    for i in 0..BITMAP_BLOCKS {
        let off = (i as usize) * BLOCK_SIZE;
        blk.copy_from_slice(&st.bitmap[off..off + BLOCK_SIZE]);
        write_block(drive_idx, BITMAP_START_BLOCK + i, &blk)?;
    }
    Ok(())
}

fn load_inodes_from_disk(drive_idx: usize) -> Result<Vec<DiskInode>, &'static str> {
    let mut inodes = Vec::with_capacity(MAX_INODES);
    let per_block = BLOCK_SIZE / INODE_SIZE;

    for b in 0..INODE_TABLE_BLOCKS {
        let mut blk = [0u8; BLOCK_SIZE];
        read_block(drive_idx, INODE_TABLE_START_BLOCK + b, &mut blk)?;
        for slot in 0..per_block {
            let off = slot * INODE_SIZE;
            let inode = unsafe { core::ptr::read_unaligned(blk.as_ptr().add(off) as *const DiskInode) };
            inodes.push(inode);
        }
    }
    Ok(inodes)
}

/// Обновляет inode в кэше памяти и записывает его блок на диск.
fn save_inode_locked(st: &mut LutumFsState, inode_idx: usize, inode: &DiskInode) -> Result<(), &'static str> {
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

fn alloc_data_block(bitmap: &mut [u8], total_blocks: u32) -> Option<u32> {
    for b in DATA_START_BLOCK..total_blocks {
        if !bitmap_get(bitmap, b) {
            bitmap_set(bitmap, b, true);
            return Some(b);
        }
    }
    None
}

fn format_locked(st: &mut LutumFsState, drive_idx: usize, total_blocks: u32) -> Result<(), &'static str> {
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

fn populate_system_tree() {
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

fn load_state_from_disk(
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

/// Строит полный путь вида `/System/Drivers` по индексу директории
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

fn resolve_dir_path_locked(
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
fn is_valid_name(name: &str) -> bool {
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
fn resolve_parent_and_name_locked(
    st: &LutumFsState,
    cwd_inode: u16,
    raw_path: &str,
) -> Result<(u16, String), &'static str> {
    let trimmed = raw_path.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err("Пустое имя");
    }

    if let Some(slash_pos) = trimmed.rfind('/') {
        let dir_part = if slash_pos == 0 { "/" } else { &trimmed[..slash_pos] };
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

/// Освобождает все блоки файла (прямые, косвенный и его содержимое) в битовой карте.
fn free_inode_blocks_locked(st: &mut LutumFsState, inode: &DiskInode) -> Result<(), &'static str> {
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
                let b = u32::from_le_bytes([iblk[off], iblk[off + 1], iblk[off + 2], iblk[off + 3]]);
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

    let slot_idx = target_idx.or(free_idx).ok_or("Достигнут лимит файлов (1024)")?;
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
        let blk_num = alloc_data_block(&mut st.bitmap, total_blocks)
            .ok_or("Недостаточно места на диске")?;
        block_numbers.push(blk_num);
    }

    // Косвенный блок выделяем сразу, чтобы битовая карта сохранялась согласованно.
    let indirect_num = if needed_blocks > DIRECT_BLOCKS {
        let n = alloc_data_block(&mut st.bitmap, total_blocks)
            .ok_or("Недостаточно места на диске")?;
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

fn read_one_block(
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

    let file_count = st.inodes.iter().filter(|i| i.kind == EntryKind::File as u8).count();
    let dir_count = st.inodes.iter().filter(|i| i.kind == EntryKind::Dir as u8).count();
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
