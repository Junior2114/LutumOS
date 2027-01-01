//! LutumFS: константы, суперблок, inode и состояние ФС.

use crate::sync::IrqMutex;
use alloc::string::String;
use alloc::vec::Vec;

pub const BLOCK_SIZE: usize = 4096;
pub const SECTORS_PER_BLOCK: u8 = 8;
pub const MAGIC: &[u8; 8] = b"LUTUMFS3";
pub const FS_VERSION: u32 = 3;

pub const SUPERBLOCK_BLOCK: u32 = 0;
pub const BITMAP_START_BLOCK: u32 = 1;
pub const BITMAP_BLOCKS: u32 = 4;
pub const INODE_TABLE_START_BLOCK: u32 = 5;
pub const INODE_TABLE_BLOCKS: u32 = 64; // 64 * 4 КБ / 256 байт = 1024 inode
pub const DATA_START_BLOCK: u32 = INODE_TABLE_START_BLOCK + INODE_TABLE_BLOCKS;

pub const MAX_INODES: usize = 1024;
pub const INODE_SIZE: usize = 256;
pub const MAX_NAME_LEN: usize = 188;
pub const DIRECT_BLOCKS: usize = 12;
pub const POINTERS_PER_BLOCK: usize = BLOCK_SIZE / 4; // 1024 ссылки в косвенном блоке
pub const MAX_FILE_SIZE: usize = (DIRECT_BLOCKS + POINTERS_PER_BLOCK) * BLOCK_SIZE; // ~4 МБ
pub const MAX_BLOCKS: u32 = BITMAP_BLOCKS * (BLOCK_SIZE as u32) * 8; // 131072 блока = 512 МБ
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
pub struct DiskSuperblock {
    pub magic: [u8; 8],
    pub version: u32,
    pub block_size: u32,
    pub total_blocks: u32,
    pub inode_count: u32,
    pub label: [u8; 32],
    pub reserved: [u8; 4040],
}

#[repr(C, packed)]
#[derive(Copy, Clone)]
pub struct DiskInode {
    pub kind: u8,
    pub name_len: u8,
    pub parent_inode: u16, // 0xFFFF для корня '/', иначе индекс родительского Inode
    pub size: u32,
    pub created_sec: u64,
    pub blocks: [u32; DIRECT_BLOCKS], // 48 байт
    pub indirect: u32,                // номер косвенного блока со ссылками на данные
    pub name: [u8; MAX_NAME_LEN],     // 188 байт -> итого ровно 256 байт
}

const _: () = assert!(core::mem::size_of::<DiskInode>() == INODE_SIZE);

impl DiskInode {
    pub const fn empty() -> Self {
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

    pub fn get_name(&self) -> String {
        let len = (self.name_len as usize).min(MAX_NAME_LEN);
        match core::str::from_utf8(&self.name[..len]) {
            Ok(s) => String::from(s),
            Err(_) => String::from("<invalid_utf8>"),
        }
    }

    pub fn set_name(&mut self, s: &str) {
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

pub struct LutumFsState {
    pub mounted: bool,
    pub drive_idx: usize,
    pub total_blocks: u32,
    pub inodes: Vec<DiskInode>,
    pub bitmap: Vec<u8>,
}

pub static FS: IrqMutex<LutumFsState> = IrqMutex::new(LutumFsState {
    mounted: false,
    drive_idx: 1,
    total_blocks: 0,
    inodes: Vec::new(),
    bitmap: Vec::new(),
});
