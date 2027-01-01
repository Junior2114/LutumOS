//! Файловая система LutumFS v3.
//!
//! Модуль разделён на типы и суперблок (`types`), работу с блоками и
//! форматирование (`disk`), разрешение путей (`path`), операции с файлами
//! (`file`) и с папками/статистикой (`dir`).

mod dir;
mod disk;
mod file;
mod path;
mod types;

pub use dir::{create_dir_in, fsck, list_dir, remove_entry_in, rename_entry_in, stats};
pub use disk::{format, init};
pub use file::{read_file_in, write_file_in};
pub use path::{get_dir_path, get_parent_dir, resolve_dir_path};
pub use types::{EntryKind, FileEntry, FsStats, BLOCK_SIZE, MAX_FILE_SIZE, ROOT_INODE};
