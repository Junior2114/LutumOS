//! Блокнот: состояние, открытие и сохранение файлов.

use crate::graphics::{Color, Rect};
use crate::lutumfs::{self, FileEntry, ROOT_INODE};
use crate::sync::IrqMutex;
use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};

use super::text::push_u64;

pub(super) const MAX_TEXT_LEN: usize = 256 * 1024;

pub(super) const COL_TOOLBAR_BG: Color = Color::rgb(20, 27, 36);
pub(super) const COL_TEXT_BG: Color = Color::rgb(12, 17, 23);
pub(super) const COL_BORDER: Color = Color::rgb(42, 56, 74);
pub(super) const COL_BTN_BG: Color = Color::rgb(32, 45, 60);
pub(super) const COL_BTN_GREEN: Color = Color::rgb(22, 138, 108);
pub(super) const COL_TEXT_MAIN: Color = Color::rgb(236, 240, 241);
pub(super) const COL_TEXT_MUTED: Color = Color::rgb(149, 165, 166);
pub(super) const COL_CYAN: Color = Color::rgb(26, 188, 156);
pub(super) const COL_YELLOW: Color = Color::rgb(241, 196, 15);
pub(super) const COL_GREEN: Color = Color::rgb(46, 213, 115);
pub(super) const COL_CURSOR: Color = Color::rgb(46, 213, 115);
pub(super) const COL_PANEL_BG: Color = Color::rgb(17, 23, 31);
pub(super) const COL_ROW_HOVER: Color = Color::rgb(31, 44, 58);

pub(super) const ROW_H: i32 = 18;
pub(super) const GLYPH_W: i32 = 8;

pub(super) struct EditorState {
    pub(super) dir_inode: u16,
    pub(super) file_name: String,
    pub(super) text: String,
    pub(super) cursor: usize,
    pub(super) scroll_line: usize,
    pub(super) modified: bool,
    pub(super) unsaved: bool,
    pub(super) status_msg: String,
    pub(super) last_area: Rect,
    pub(super) last_visible_rows: usize,
    pub(super) picker_open: bool,
    pub(super) picker_dir: u16,
    pub(super) picker_entries: Vec<FileEntry>,
    pub(super) picker_scroll: usize,
    pub(super) new_counter: u32,
    pub(super) dirty: bool,
}

pub(super) static EDITOR: IrqMutex<EditorState> = IrqMutex::new(EditorState {
    dir_inode: ROOT_INODE,
    file_name: String::new(),
    text: String::new(),
    cursor: 0,
    scroll_line: 0,
    modified: false,
    unsaved: false,
    status_msg: String::new(),
    last_area: Rect::new(0, 0, 660, 460),
    last_visible_rows: 20,
    picker_open: false,
    picker_dir: ROOT_INODE,
    picker_entries: Vec::new(),
    picker_scroll: 0,
    new_counter: 1,
    dirty: true,
});

pub(super) static OPEN_REQUEST: AtomicBool = AtomicBool::new(false);

pub fn init() {
    let mut st = EDITOR.lock();
    st.dirty = true;
}

pub fn take_dirty() -> bool {
    let mut st = EDITOR.lock();
    let d = st.dirty;
    st.dirty = false;
    d
}

pub fn take_open_request() -> bool {
    OPEN_REQUEST.swap(false, Ordering::Relaxed)
}

/// Открывает файл из проводника и просит рабочий стол показать окно.
pub fn open_path(dir_inode: u16, name: &str) {
    {
        let mut st = EDITOR.lock();
        open_file_locked(&mut st, dir_inode, name);
        st.dirty = true;
    }
    OPEN_REQUEST.store(true, Ordering::Relaxed);
}

pub(super) fn load_picker_locked(st: &mut EditorState) {
    match lutumfs::list_dir(st.picker_dir) {
        Ok(list) => st.picker_entries = list,
        Err(e) => {
            st.picker_entries.clear();
            st.status_msg = String::from(e);
        }
    }
    st.picker_scroll = 0;
    st.dirty = true;
}

pub(super) fn new_file_locked(st: &mut EditorState) {
    let mut name = String::from("untitled_");
    push_u64(&mut name, st.new_counter as u64);
    name.push_str(".txt");
    st.new_counter += 1;

    st.dir_inode = ROOT_INODE;
    st.file_name = name;
    st.text.clear();
    st.cursor = 0;
    st.scroll_line = 0;
    st.modified = false;
    st.unsaved = true;
    st.picker_open = false;
    st.status_msg = String::from("Новый файл — нажмите «Сохранить»");
    st.dirty = true;
}

pub(super) fn open_file_locked(st: &mut EditorState, dir: u16, name: &str) {
    match lutumfs::read_file_in(dir, name) {
        Ok(bytes) => {
            if bytes.len() > MAX_TEXT_LEN {
                st.status_msg = String::from("Файл слишком большой для редактора (лимит 256 КБ)");
                st.picker_open = false;
            } else if let Ok(text) = core::str::from_utf8(&bytes) {
                st.dir_inode = dir;
                st.file_name = String::from(name);
                st.text = String::from(text);
                st.cursor = st.text.len();
                st.scroll_line = 0;
                st.modified = false;
                st.unsaved = false;
                st.picker_open = false;
                st.status_msg.clear();
                st.status_msg.push_str("Открыт: ");
                st.status_msg.push_str(name);
            } else {
                st.status_msg = String::from("Бинарный файл — нельзя редактировать");
                st.picker_open = false;
            }
        }
        Err(e) => {
            st.status_msg = String::from(e);
            st.picker_open = false;
        }
    }
    st.dirty = true;
}

pub(super) fn save_locked(st: &mut EditorState) {
    let result = lutumfs::write_file_in(st.dir_inode, &st.file_name, st.text.as_bytes());
    match result {
        Ok(()) => {
            st.modified = false;
            st.unsaved = false;
            st.status_msg = String::from("Сохранено: ");
            st.status_msg.push_str(&st.file_name);
        }
        Err(e) => {
            st.status_msg = String::from("Ошибка сохранения: ");
            st.status_msg.push_str(e);
        }
    }
    st.dirty = true;
}
