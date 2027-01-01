use crate::graphics::{Canvas, Color, Rect};
use crate::keyboard::KeyEvent;
use crate::lutumfs::{self, EntryKind, FileEntry, ROOT_INODE};
use crate::sync::IrqMutex;
use crate::timer;
use alloc::string::String;
use alloc::vec::Vec;

const COL_TOOLBAR_BG: Color = Color::rgb(20, 27, 36);
const COL_PANEL_BG: Color = Color::rgb(17, 23, 31);
const COL_BORDER: Color = Color::rgb(42, 56, 74);
const COL_ROW_HOVER: Color = Color::rgb(31, 44, 58);
const COL_ROW_SELECTED: Color = Color::rgb(20, 115, 100);
const COL_BTN_BG: Color = Color::rgb(32, 45, 60);
const COL_BTN_GREEN: Color = Color::rgb(22, 138, 108);
const COL_BTN_RED: Color = Color::rgb(165, 52, 48);
const COL_BTN_BLUE: Color = Color::rgb(40, 116, 166);

const COL_TEXT_MAIN: Color = Color::rgb(236, 240, 241);
const COL_TEXT_MUTED: Color = Color::rgb(149, 165, 166);
const COL_CYAN: Color = Color::rgb(26, 188, 156);
const COL_YELLOW: Color = Color::rgb(241, 196, 15);
const COL_GREEN: Color = Color::rgb(46, 213, 115);

struct ExplorerState {
    cwd_inode: u16,
    cwd_path: String,
    entries: Vec<FileEntry>,
    selected_idx: Option<usize>,
    preview_title: String,
    preview_text: String,
    status_msg: String,
    new_counter: u32,
    folder_counter: u32,
    scroll_offset: usize,
    last_click_idx: Option<usize>,
    last_click_tick: u64,
    last_area: Rect,
    free_kb: u64,
    dirty: bool,
    rename_active: bool,
    rename_input: String,
    rename_target: Option<(u16, String)>,
    rename_error: String,
}

static EXPLORER: IrqMutex<ExplorerState> = IrqMutex::new(ExplorerState {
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

fn push_u64(s: &mut String, mut n: u64) {
    if n == 0 {
        s.push('0');
        return;
    }
    let mut buf = [0u8; 20];
    let mut i = 0;
    while n > 0 {
        buf[i] = b'0' + (n % 10) as u8;
        i += 1;
        n /= 10;
    }
    while i > 0 {
        i -= 1;
        s.push(buf[i] as char);
    }
}

fn draw_text_clipped(canvas: &mut Canvas, x: i32, y: i32, max_w: i32, text: &str, color: Color) {
    if max_w <= 8 {
        return;
    }
    let max_chars = (max_w / 8) as usize;
    let mut cx = x;
    for (idx, ch) in text.chars().enumerate() {
        if idx >= max_chars {
            break;
        }
        canvas.draw_char(cx, y, ch, color, 1);
        cx += 8;
    }
}

fn load_preview_locked(st: &mut ExplorerState, idx: usize) {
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

fn toolbar_rects(area: Rect) -> (Rect, Rect, Rect, Rect, Rect, Rect, Rect) {
    let toolbar = Rect::new(area.x + 1, area.y, area.w - 2, 34);
    (
        Rect::new(toolbar.x + 8, toolbar.y + 5, 76, 24),
        Rect::new(toolbar.x + 90, toolbar.y + 5, 82, 24),
        Rect::new(toolbar.x + 178, toolbar.y + 5, 82, 24),
        Rect::new(toolbar.x + 266, toolbar.y + 5, 78, 24),
        Rect::new(toolbar.x + 350, toolbar.y + 5, 86, 24),
        Rect::new(toolbar.x + 442, toolbar.y + 5, 122, 24),
        Rect::new(toolbar.x + 570, toolbar.y + 5, 88, 24),
    )
}

fn rename_dialog(area: Rect) -> Rect {
    let w = (area.w - 60).clamp(300, 430);
    let h = 166;
    Rect::new(
        area.x + (area.w - w) / 2,
        area.y + (area.h - h) / 2,
        w,
        h,
    )
}

fn rename_buttons(dialog: Rect) -> (Rect, Rect) {
    let ok = Rect::new(dialog.x + dialog.w - 178, dialog.y + dialog.h - 34, 78, 24);
    let cancel = Rect::new(dialog.x + dialog.w - 92, dialog.y + dialog.h - 34, 78, 24);
    (ok, cancel)
}

fn cancel_rename() {
    let mut st = EXPLORER.lock();
    st.rename_active = false;
    st.rename_target = None;
    st.rename_error.clear();
    st.rename_input.clear();
    st.dirty = true;
}

fn confirm_rename() {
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

pub fn handle_key_event(ev: KeyEvent) -> bool {
    let mut st = EXPLORER.lock();
    if !st.rename_active {
        return false;
    }
    match ev {
        KeyEvent::LayoutChanged(_) => {
            st.dirty = true;
            true
        }
        KeyEvent::Char('\n') => {
            drop(st);
            confirm_rename();
            true
        }
        KeyEvent::Char('\x1B') => {
            st.rename_active = false;
            st.rename_target = None;
            st.rename_error.clear();
            st.rename_input.clear();
            st.dirty = true;
            true
        }
        KeyEvent::Char('\x08') => {
            if st.rename_input.pop().is_some() {
                st.rename_error.clear();
                st.dirty = true;
            }
            true
        }
        KeyEvent::Char(ch) if !ch.is_control() => {
            if st.rename_input.chars().count() < 120 {
                st.rename_input.push(ch);
                st.rename_error.clear();
                st.dirty = true;
            }
            true
        }
        _ => false,
    }
}

pub fn scroll_at(mx: i32, my: i32, wheel_delta: i32) {
    let mut st = EXPLORER.lock();
    if st.rename_active {
        return;
    }
    if !st.last_area.contains(mx, my) || wheel_delta == 0 {
        return;
    }
    let total = st.entries.len();
    if wheel_delta < 0 {
        st.scroll_offset = st
            .scroll_offset
            .saturating_add((-wheel_delta) as usize)
            .min(total.saturating_sub(1));
    } else {
        st.scroll_offset = st.scroll_offset.saturating_sub(wheel_delta as usize);
    }
    st.dirty = true;
}

pub fn handle_click(mx: i32, my: i32) -> bool {
    let area = EXPLORER.lock().last_area;
    if !area.contains(mx, my) {
        return false;
    }

    {
        let st = EXPLORER.lock();
        if st.rename_active {
            drop(st);
            let dialog = rename_dialog(area);
            let (ok, cancel) = rename_buttons(dialog);
            if ok.contains(mx, my) {
                confirm_rename();
            } else if cancel.contains(mx, my) {
                cancel_rename();
            }
            return true;
        }
    }

    let addr_bar = Rect::new(area.x + 1, area.y + 34, area.w - 2, 26);

    let (btn_up, btn_new_file, btn_new_dir, btn_del, btn_refresh, btn_rename, btn_editor) =
        toolbar_rects(area);

    if btn_up.contains(mx, my) {
        let mut st = EXPLORER.lock();
        if st.cwd_inode != ROOT_INODE {
            st.cwd_inode = lutumfs::get_parent_dir(st.cwd_inode);
            st.selected_idx = None;
            st.scroll_offset = 0;
            st.preview_title.clear();
            st.preview_text.clear();
            drop(st);
            refresh();
        }
        return true;
    }

    if btn_refresh.contains(mx, my) {
        refresh();
        let mut st = EXPLORER.lock();
        st.status_msg = String::from("Список обновлён");
        st.dirty = true;
        return true;
    }

    if btn_new_file.contains(mx, my) {
        let (cwd, fname) = {
            let mut st = EXPLORER.lock();
            let mut name = String::from("note_");
            push_u64(&mut name, st.new_counter as u64);
            name.push_str(".txt");
            st.new_counter += 1;
            (st.cwd_inode, name)
        };
        match lutumfs::write_file_in(cwd, &fname, b"Novyi fail sozdan v provodnike LutumOS.\n") {
            Ok(()) => {
                refresh();
                let mut st = EXPLORER.lock();
                st.status_msg = String::from("Создан файл: ");
                st.status_msg.push_str(&fname);
                if let Some(pos) = st.entries.iter().position(|f| f.name == fname) {
                    load_preview_locked(&mut st, pos);
                }
            }
            Err(e) => {
                let mut st = EXPLORER.lock();
                st.status_msg = String::from(e);
                st.dirty = true;
            }
        }
        return true;
    }

    if btn_new_dir.contains(mx, my) {
        let (cwd, dname) = {
            let mut st = EXPLORER.lock();
            let mut name = String::from("Folder_");
            push_u64(&mut name, st.folder_counter as u64);
            st.folder_counter += 1;
            (st.cwd_inode, name)
        };
        match lutumfs::create_dir_in(cwd, &dname) {
            Ok(_) => {
                refresh();
                let mut st = EXPLORER.lock();
                st.status_msg = String::from("Создана папка: ");
                st.status_msg.push_str(&dname);
            }
            Err(e) => {
                let mut st = EXPLORER.lock();
                st.status_msg = String::from(e);
                st.dirty = true;
            }
        }
        return true;
    }

    if btn_del.contains(mx, my) {
        let target = {
            let st = EXPLORER.lock();
            st.selected_idx
                .and_then(|i| st.entries.get(i).map(|f| (st.cwd_inode, f.name.clone())))
        };
        if let Some((cwd, name)) = target {
            match lutumfs::remove_entry_in(cwd, &name) {
                Ok(()) => {
                    refresh();
                    let mut st = EXPLORER.lock();
                    st.selected_idx = None;
                    st.preview_title.clear();
                    st.preview_text.clear();
                    st.status_msg = String::from("Удалено: ");
                    st.status_msg.push_str(&name);
                }
                Err(e) => {
                    let mut st = EXPLORER.lock();
                    st.status_msg = String::from(e);
                    st.dirty = true;
                }
            }
        }
        return true;
    }

    if btn_rename.contains(mx, my) {
        let mut st = EXPLORER.lock();
        let target = st
            .selected_idx
            .and_then(|i| st.entries.get(i).map(|f| (st.cwd_inode, f.name.clone())));
        if let Some((cwd, name)) = target {
            st.rename_active = true;
            st.rename_input.clear();
            st.rename_target = Some((cwd, name));
            st.rename_error.clear();
            st.dirty = true;
        }
        return true;
    }

    if btn_editor.contains(mx, my) {
        let target = {
            let st = EXPLORER.lock();
            st.selected_idx.and_then(|i| {
                st.entries
                    .get(i)
                    .filter(|f| f.kind == EntryKind::File)
                    .map(|f| (st.cwd_inode, f.name.clone()))
            })
        };
        if let Some((cwd, name)) = target {
            crate::editor::open_path(cwd, &name);
        }
        return true;
    }

    let status_h = 24;
    let body_y = addr_bar.y + addr_bar.h;
    let body_h = (area.h - 34 - 26 - status_h).max(40);
    let left_w = ((area.w * 46) / 100).max(160);
    let left_panel = Rect::new(area.x + 8, body_y + 6, left_w - 12, body_h - 12);

    if left_panel.contains(mx, my) {
        let rel_y = my - (left_panel.y + 28);
        if rel_y >= 0 {
            let row = (rel_y / 22) as usize;
            let ticks = timer::get_ticks();
            let mut st = EXPLORER.lock();
            let idx = st.scroll_offset + row;
            if idx < st.entries.len() {
                let is_double = st.last_click_idx == Some(idx)
                    && ticks.saturating_sub(st.last_click_tick) <= 45;
                st.last_click_idx = Some(idx);
                st.last_click_tick = ticks;

                if is_double && st.entries[idx].kind == EntryKind::Dir {
                    st.cwd_inode = st.entries[idx].inode_idx;
                    st.selected_idx = None;
                    st.scroll_offset = 0;
                    st.preview_title.clear();
                    st.preview_text.clear();
                    st.last_click_idx = None;
                    drop(st);
                    refresh();
                } else {
                    load_preview_locked(&mut st, idx);
                }
                return true;
            }
        }
    }

    false
}

pub fn draw_into(canvas: &mut Canvas, area: Rect, mx: i32, my: i32, blink_on: bool) {
    canvas.set_clip(area.inset(1, 1));

    let mut st = EXPLORER.lock();
    st.last_area = area;

    let toolbar = Rect::new(area.x + 1, area.y, area.w - 2, 34);
    canvas.fill_rect(toolbar, COL_TOOLBAR_BG);
    canvas.fill_rect(
        Rect::new(toolbar.x, toolbar.y + toolbar.h - 1, toolbar.w, 1),
        COL_BORDER,
    );

    let (btn_up, btn_new_file, btn_new_dir, btn_del, btn_refresh, btn_rename, btn_editor) =
        toolbar_rects(area);

    let has_selection = st.selected_idx.is_some();
    let selection_is_file = st
        .selected_idx
        .and_then(|i| st.entries.get(i))
        .map(|f| f.kind == EntryKind::File)
        .unwrap_or(false);
    let can_go_up = st.cwd_inode != ROOT_INODE;
    let rename_active = st.rename_active;

    let draw_btn = |c: &mut Canvas, r: Rect, label: &str, base_col: Color, enabled: bool| {
        let hovered = enabled && r.contains(mx, my);
        let bg = if !enabled {
            Color::rgb(24, 30, 38)
        } else if hovered {
            Color::rgb(
                base_col.r().saturating_add(18),
                base_col.g().saturating_add(18),
                base_col.b().saturating_add(18),
            )
        } else {
            base_col
        };
        c.fill_rounded_rect(r, 4, bg);
        c.draw_text(
            r.x + 8,
            r.y + 4,
            label,
            if enabled { COL_TEXT_MAIN } else { COL_TEXT_MUTED },
            1,
        );
    };

    draw_btn(canvas, btn_up, "^ Наверх", COL_BTN_BG, can_go_up);
    draw_btn(canvas, btn_new_file, "+ Файл", COL_BTN_GREEN, true);
    draw_btn(canvas, btn_new_dir, "+ Папка", COL_BTN_BG, true);
    draw_btn(canvas, btn_del, "Удалить", COL_BTN_RED, has_selection);
    draw_btn(canvas, btn_refresh, "Обновить", COL_BTN_BG, true);
    draw_btn(canvas, btn_rename, "Переименовать", COL_BTN_BG, has_selection);
    draw_btn(canvas, btn_editor, "Редактор", COL_BTN_BLUE, selection_is_file);

    let addr_bar = Rect::new(area.x + 1, area.y + 34, area.w - 2, 26);
    canvas.fill_rect(addr_bar, Color::rgb(15, 20, 27));
    canvas.fill_rect(
        Rect::new(addr_bar.x, addr_bar.y + addr_bar.h - 1, addr_bar.w, 1),
        COL_BORDER,
    );
    let mut win_path = String::from("Диск C:");
    let cur_p = if st.cwd_path.is_empty() { "/" } else { st.cwd_path.as_str() };
    for ch in cur_p.chars() {
        win_path.push(if ch == '/' { '\\' } else { ch });
    }
    draw_text_clipped(
        canvas,
        addr_bar.x + 12,
        addr_bar.y + 5,
        addr_bar.w - 24,
        &win_path,
        COL_CYAN,
    );

    let status_h = 24;
    let body_y = addr_bar.y + addr_bar.h;
    let body_h = (area.h - 34 - 26 - status_h).max(40);
    let left_w = ((area.w * 46) / 100).max(160);

    let left_panel = Rect::new(area.x + 8, body_y + 6, left_w - 12, body_h - 12);
    let right_panel = Rect::new(
        area.x + left_w + 2,
        body_y + 6,
        area.w - left_w - 10,
        body_h - 12,
    );

    canvas.fill_rounded_rect(left_panel, 5, COL_PANEL_BG);
    canvas.draw_rect_outline(left_panel, 1, COL_BORDER);
    draw_text_clipped(
        canvas,
        left_panel.x + 10,
        left_panel.y + 6,
        left_panel.w - 20,
        "Папки и файлы",
        COL_CYAN,
    );
    canvas.fill_rect(
        Rect::new(left_panel.x + 1, left_panel.y + 24, left_panel.w - 2, 1),
        COL_BORDER,
    );

    let mut row_y = left_panel.y + 28;
    let max_row_y = left_panel.y + left_panel.h - 20;

    for (idx, entry) in st.entries.iter().enumerate().skip(st.scroll_offset) {
        if row_y > max_row_y {
            break;
        }
        let row_rect = Rect::new(left_panel.x + 4, row_y, left_panel.w - 8, 20);
        let is_selected = st.selected_idx == Some(idx);
        let is_hovered = row_rect.contains(mx, my);

        if is_selected {
            canvas.fill_rounded_rect(row_rect, 3, COL_ROW_SELECTED);
        } else if is_hovered {
            canvas.fill_rounded_rect(row_rect, 3, COL_ROW_HOVER);
        }

        if entry.kind == EntryKind::Dir {
            canvas.fill_rounded_rect(Rect::new(row_rect.x + 6, row_rect.y + 4, 14, 11), 2, COL_YELLOW);
            draw_text_clipped(
                canvas,
                row_rect.x + 26,
                row_rect.y + 2,
                row_rect.w - 76,
                &entry.name,
                COL_TEXT_MAIN,
            );
            canvas.draw_text(
                row_rect.x + row_rect.w - 46,
                row_rect.y + 2,
                "<DIR>",
                COL_YELLOW,
                1,
            );
        } else {
            let mut size_str = String::new();
            push_u64(&mut size_str, entry.size as u64);
            size_str.push_str(" B");
            let size_w = (size_str.chars().count() as i32) * 8;

            draw_text_clipped(
                canvas,
                row_rect.x + 8,
                row_rect.y + 2,
                row_rect.w - size_w - 20,
                &entry.name,
                if is_selected { COL_TEXT_MAIN } else { COL_GREEN },
            );
            canvas.draw_text(
                row_rect.x + row_rect.w - size_w - 6,
                row_rect.y + 2,
                &size_str,
                COL_TEXT_MUTED,
                1,
            );
        }

        row_y += 22;
    }

    canvas.fill_rounded_rect(right_panel, 5, COL_PANEL_BG);
    canvas.draw_rect_outline(right_panel, 1, COL_BORDER);

    let header_title = if st.preview_title.is_empty() {
        "Предпросмотр"
    } else {
        st.preview_title.as_str()
    };
    draw_text_clipped(
        canvas,
        right_panel.x + 10,
        right_panel.y + 6,
        right_panel.w - 20,
        header_title,
        COL_YELLOW,
    );
    canvas.fill_rect(
        Rect::new(right_panel.x + 1, right_panel.y + 24, right_panel.w - 2, 1),
        COL_BORDER,
    );

    if st.preview_title.is_empty() {
        draw_text_clipped(
            canvas,
            right_panel.x + 10,
            right_panel.y + 34,
            right_panel.w - 20,
            "Выберите файл или откройте папку",
            COL_TEXT_MUTED,
        );
    } else {
        let mut text_y = right_panel.y + 32;
        let max_text_y = right_panel.y + right_panel.h - 18;
        let line_w = right_panel.w - 20;

        for line in st.preview_text.lines() {
            if text_y > max_text_y {
                break;
            }
            draw_text_clipped(canvas, right_panel.x + 10, text_y, line_w, line, COL_TEXT_MAIN);
            text_y += 18;
        }
    }

    let status_bar = Rect::new(area.x + 1, area.y + area.h - status_h, area.w - 2, status_h - 1);
    canvas.fill_rect(status_bar, COL_TOOLBAR_BG);
    canvas.fill_rect(
        Rect::new(status_bar.x, status_bar.y, status_bar.w, 1),
        COL_BORDER,
    );

    let mut status_line = String::from("Элементов: ");
    push_u64(&mut status_line, st.entries.len() as u64);
    if !st.status_msg.is_empty() {
        status_line.push_str(" | ");
        status_line.push_str(&st.status_msg);
    } else {
        status_line.push_str(" | Свободно: ");
        push_u64(&mut status_line, st.free_kb / 1024);
        status_line.push_str(" MB");
    }

    draw_text_clipped(
        canvas,
        status_bar.x + 10,
        status_bar.y + 4,
        status_bar.w - 20,
        &status_line,
        COL_TEXT_MUTED,
    );

    if rename_active {
        canvas.fill_rect_alpha(area, Color::rgb(4, 8, 12), 150);
        let dialog = rename_dialog(area);
        canvas.fill_rounded_rect(dialog, 8, COL_PANEL_BG);
        canvas.draw_rounded_rect_outline(dialog, 8, 1, COL_BORDER);

        canvas.draw_text(dialog.x + 14, dialog.y + 12, "Переименовать", COL_CYAN, 1);
        let old_name = st
            .rename_target
            .as_ref()
            .map(|(_, n)| n.as_str())
            .unwrap_or("");
        if !old_name.is_empty() {
            let mut was = String::from("Было: ");
            was.push_str(old_name);
            draw_text_clipped(
                canvas,
                dialog.x + 14,
                dialog.y + 32,
                dialog.w - 28,
                &was,
                COL_YELLOW,
            );
        }
        draw_text_clipped(
            canvas,
            dialog.x + 14,
            dialog.y + 50,
            dialog.w - 28,
            "Новое имя (Enter — ОК, Esc — отмена)",
            COL_TEXT_MUTED,
        );

        let input_rect = Rect::new(dialog.x + 14, dialog.y + 72, dialog.w - 28, 28);
        canvas.fill_rounded_rect(input_rect, 4, Color::rgb(10, 15, 21));
        canvas.draw_rounded_rect_outline(input_rect, 4, 1, COL_CYAN);
        draw_text_clipped(
            canvas,
            input_rect.x + 8,
            input_rect.y + 7,
            input_rect.w - 16,
            &st.rename_input,
            COL_TEXT_MAIN,
        );
        if blink_on {
            let tw = (st.rename_input.chars().count() as i32) * 8;
            let cx = input_rect.x + 8 + tw;
            if cx < input_rect.x + input_rect.w - 8 {
                canvas.fill_rect(Rect::new(cx, input_rect.y + 7, 2, 14), COL_CYAN);
            }
        }

        if !st.rename_error.is_empty() {
            draw_text_clipped(
                canvas,
                dialog.x + 14,
                dialog.y + 106,
                dialog.w - 28,
                &st.rename_error,
                Color::rgb(255, 107, 107),
            );
        }

        let (ok, cancel) = rename_buttons(dialog);
        let draw_btn = |c: &mut Canvas, r: Rect, label: &str, base: Color| {
            let bg = if r.contains(mx, my) {
                Color::rgb(
                    base.r().saturating_add(18),
                    base.g().saturating_add(18),
                    base.b().saturating_add(18),
                )
            } else {
                base
            };
            c.fill_rounded_rect(r, 4, bg);
            c.draw_text(r.x + 8, r.y + 4, label, COL_TEXT_MAIN, 1);
        };
        draw_btn(canvas, ok, "ОК", COL_BTN_GREEN);
        draw_btn(canvas, cancel, "Отмена", COL_BTN_BG);
    }

    canvas.reset_clip();
}
