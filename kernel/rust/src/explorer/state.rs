//! Проводник: состояние, обновление списка и переименование.

use crate::graphics::{Color, Rect};
use crate::lutumfs::{self, EntryKind, FileEntry, ROOT_INODE};
use crate::sync::IrqMutex;
use alloc::string::String;
use alloc::vec::Vec;

pub(super) const COL_TOOLBAR_BG: Color = Color::rgb(20, 27, 36);
pub(super) const COL_PANEL_BG: Color = Color::rgb(17, 23, 31);
pub(super) const COL_BORDER: Color = Color::rgb(42, 56, 74);
pub(super) const COL_ROW_HOVER: Color = Color::rgb(31, 44, 58);
pub(super) const COL_ROW_SELECTED: Color = Color::rgb(20, 115, 100);
pub(super) const COL_BTN_BG: Color = Color::rgb(32, 45, 60);
pub(super) const COL_BTN_GREEN: Color = Color::rgb(22, 138, 108);
pub(super) const COL_BTN_RED: Color = Color::rgb(165, 52, 48);
pub(super) const COL_BTN_BLUE: Color = Color::rgb(40, 116, 166);

pub(super) const COL_TEXT_MAIN: Color = Color::rgb(236, 240, 241);
pub(super) const COL_TEXT_MUTED: Color = Color::rgb(149, 165, 166);
pub(super) const COL_CYAN: Color = Color::rgb(26, 188, 156);
pub(super) const COL_YELLOW: Color = Color::rgb(241, 196, 15);

pub(super) struct ExplorerState {
    pub(super) cwd_inode: u16,
    pub(super) cwd_path: String,
    pub(super) entries: Vec<FileEntry>,
    pub(super) selected_idx: Option<usize>,
    pub(super) preview_title: String,
    pub(super) preview_text: String,
    pub(super) status_msg: String,
    pub(super) new_counter: u32,
    pub(super) folder_counter: u32,
    pub(super) scroll_offset: usize,
    pub(super) last_visible_rows: usize,
    pub(super) last_click_idx: Option<usize>,
    pub(super) last_click_tick: u64,
    pub(super) last_area: Rect,
    pub(super) free_kb: u64,
    pub(super) dirty: bool,
    pub(super) rename_active: bool,
    pub(super) rename_input: String,
    pub(super) rename_target: Option<(u16, String)>,
    pub(super) rename_error: String,
}

pub(super) static EXPLORER: IrqMutex<ExplorerState> = IrqMutex::new(ExplorerState {
    cwd_inode: ROOT_INODE,
    cwd_path: String::new(),
    entries: Vec::new(),
    selected_idx: None,
    preview_title: String::new(),
    preview_text: String::new(),
    status_msg: String::new(),
    new_counter: 1,
    folder_counter: 1,
    scroll_offset: 0,
    last_visible_rows: 10,
    last_click_idx: None,
    last_click_tick: 0,
    last_area: Rect::new(0, 0, 620, 440),
    free_kb: 0,
    dirty: true,
    rename_active: false,
    rename_input: String::new(),
    rename_target: None,
    rename_error: String::new(),
});

pub fn init() {
    refresh();
}

pub fn take_dirty() -> bool {
    let mut st = EXPLORER.lock();
    let d = st.dirty;
    st.dirty = false;
    d
}

pub fn refresh() {
    let mut st = EXPLORER.lock();
    st.cwd_path = lutumfs::get_dir_path(st.cwd_inode);
    match lutumfs::list_dir(st.cwd_inode) {
        Ok(list) => {
            st.entries = list;
            if let Some(sel) = st.selected_idx {
                if sel >= st.entries.len() {
                    st.selected_idx = None;
                    st.preview_title.clear();
                    st.preview_text.clear();
                }
            }
        }
        Err(e) => {
            st.status_msg = String::from(e);
        }
    }
    // Статистику ФС читаем только при обновлении, а не на каждом кадре.
    if let Ok(fs_st) = lutumfs::stats() {
        st.free_kb = fs_st.free_kb;
    }
    st.dirty = true;
}

pub(super) fn load_preview_locked(st: &mut ExplorerState, idx: usize) {
    let entry = match st.entries.get(idx) {
        Some(e) => e.clone(),
        None => return,
    };
    st.selected_idx = Some(idx);
    st.preview_title = entry.name.clone();
    st.dirty = true;

    if entry.kind == EntryKind::Dir {
        st.preview_text = String::from("[Системная / пользовательская папка]\n\nСделайте двойной клик по папке,\nчтобы открыть её содержимое.");
        return;
    }

    match lutumfs::read_file_in(st.cwd_inode, &entry.name) {
        Ok(bytes) => {
            if bytes.is_empty() {
                st.preview_text = String::from("<Файл пуст (0 байт)>");
            } else if let Ok(text) = core::str::from_utf8(&bytes) {
                st.preview_text = String::from(text);
            } else {
                st.preview_text = String::from("<Бинарный файл>");
            }
        }
        Err(e) => {
            st.preview_text = String::from(e);
        }
    }
}

pub(super) fn cancel_rename() {
    let mut st = EXPLORER.lock();
    st.rename_active = false;
    st.rename_target = None;
    st.rename_error.clear();
    st.rename_input.clear();
    st.dirty = true;
}

pub(super) fn confirm_rename() {
    let (cwd, old, new_name) = {
        let st = EXPLORER.lock();
        match (&st.rename_target, st.rename_input.trim()) {
            (Some((cwd, old)), new) => (*cwd, old.clone(), String::from(new)),
            _ => return,
        }
    };
    match lutumfs::rename_entry_in(cwd, &old, &new_name) {
        Ok(()) => {
            refresh();
            let mut st = EXPLORER.lock();
            st.rename_active = false;
            st.rename_target = None;
            st.rename_error.clear();
            st.rename_input.clear();
            st.status_msg = String::from("Переименовано: ");
            st.status_msg.push_str(&old);
            st.status_msg.push_str(" -> ");
            st.status_msg.push_str(&new_name);
            if let Some(pos) = st.entries.iter().position(|f| f.name == new_name) {
                load_preview_locked(&mut st, pos);
            }
            st.dirty = true;
        }
        Err(e) => {
            let mut st = EXPLORER.lock();
            st.rename_error = String::from(e);
            st.dirty = true;
        }
    }
}
