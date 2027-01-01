//! «Блокнот» — простое приложение для просмотра и правки текстовых файлов
//! на LutumFS. Открывает файлы, сохраняет изменения, создаёт новые файлы.

use crate::graphics::{Canvas, Color, Rect};
use crate::keyboard::KeyEvent;
use crate::lutumfs::{self, EntryKind, FileEntry, ROOT_INODE};
use crate::sync::IrqMutex;
use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};

const MAX_TEXT_LEN: usize = 256 * 1024;

const COL_TOOLBAR_BG: Color = Color::rgb(20, 27, 36);
const COL_TEXT_BG: Color = Color::rgb(12, 17, 23);
const COL_BORDER: Color = Color::rgb(42, 56, 74);
const COL_BTN_BG: Color = Color::rgb(32, 45, 60);
const COL_BTN_GREEN: Color = Color::rgb(22, 138, 108);
const COL_TEXT_MAIN: Color = Color::rgb(236, 240, 241);
const COL_TEXT_MUTED: Color = Color::rgb(149, 165, 166);
const COL_CYAN: Color = Color::rgb(26, 188, 156);
const COL_YELLOW: Color = Color::rgb(241, 196, 15);
const COL_GREEN: Color = Color::rgb(46, 213, 115);
const COL_CURSOR: Color = Color::rgb(46, 213, 115);
const COL_PANEL_BG: Color = Color::rgb(17, 23, 31);
const COL_ROW_HOVER: Color = Color::rgb(31, 44, 58);

const ROW_H: i32 = 18;
const GLYPH_W: i32 = 8;

struct EditorState {
    dir_inode: u16,
    file_name: String,
    text: String,
    cursor: usize,
    scroll_line: usize,
    modified: bool,
    unsaved: bool,
    status_msg: String,
    last_area: Rect,
    last_visible_rows: usize,
    picker_open: bool,
    picker_dir: u16,
    picker_entries: Vec<FileEntry>,
    picker_scroll: usize,
    new_counter: u32,
    dirty: bool,
}

static EDITOR: IrqMutex<EditorState> = IrqMutex::new(EditorState {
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

static OPEN_REQUEST: AtomicBool = AtomicBool::new(false);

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
    let max_chars = (max_w / GLYPH_W) as usize;
    let mut cx = x;
    for (idx, ch) in text.chars().enumerate() {
        if idx >= max_chars {
            break;
        }
        canvas.draw_char(cx, y, ch, color, 1);
        cx += GLYPH_W;
    }
}

fn toolbar_rects(area: Rect) -> (Rect, Rect, Rect, Rect) {
    let toolbar = Rect::new(area.x + 1, area.y, area.w - 2, 34);
    let btn_open = Rect::new(toolbar.x + 8, toolbar.y + 5, 82, 24);
    let btn_new = Rect::new(toolbar.x + 98, toolbar.y + 5, 76, 24);
    let btn_save = Rect::new(toolbar.x + 182, toolbar.y + 5, 96, 24);
    (toolbar, btn_open, btn_new, btn_save)
}

fn picker_panel(area: Rect) -> Rect {
    let w = (area.w - 80).clamp(300, 520);
    let h = (area.h - 90).clamp(200, 420);
    Rect::new(
        area.x + (area.w - w) / 2,
        area.y + (area.h - h) / 2,
        w,
        h,
    )
}

fn picker_buttons(panel: Rect) -> (Rect, Rect) {
    let up = Rect::new(panel.x + 12, panel.y + 36, 86, 24);
    let cancel = Rect::new(panel.x + panel.w - 104, panel.y + 36, 92, 24);
    (up, cancel)
}

fn prev_boundary(s: &str, mut i: usize) -> usize {
    if i == 0 {
        return 0;
    }
    i -= 1;
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn next_boundary(s: &str, i: usize) -> usize {
    let len = s.len();
    if i >= len {
        return len;
    }
    let mut j = i + 1;
    while j < len && !s.is_char_boundary(j) {
        j += 1;
    }
    j
}

fn line_col(text: &str, cursor: usize) -> (usize, usize) {
    let cursor = cursor.min(text.len());
    let upto = &text[..cursor];
    let line = upto.matches('\n').count();
    let col = upto
        .rsplit('\n')
        .next()
        .map(|l| l.chars().count())
        .unwrap_or(0);
    (line, col)
}

fn offset_for_line_col(text: &str, line: usize, col: usize) -> usize {
    let mut cur_line = 0usize;
    let mut start = 0usize;
    for (idx, b) in text.bytes().enumerate() {
        if cur_line >= line {
            break;
        }
        if b == b'\n' {
            cur_line += 1;
            start = idx + 1;
        }
    }
    let mut end = text.len();
    for (idx, b) in text[start..].bytes().enumerate() {
        if b == b'\n' {
            end = start + idx;
            break;
        }
    }
    let mut off = start;
    for (count, ch) in text[start..end].chars().enumerate() {
        if count >= col {
            break;
        }
        off += ch.len_utf8();
    }
    off
}

fn line_start(text: &str, cursor: usize) -> usize {
    let cursor = cursor.min(text.len());
    match text[..cursor].rfind('\n') {
        Some(pos) => pos + 1,
        None => 0,
    }
}

fn line_end(text: &str, cursor: usize) -> usize {
    let cursor = cursor.min(text.len());
    match text[cursor..].find('\n') {
        Some(pos) => cursor + pos,
        None => text.len(),
    }
}

fn ensure_cursor_visible(st: &mut EditorState) {
    let (line, _) = line_col(&st.text, st.cursor);
    let rows = st.last_visible_rows.max(1);
    if line < st.scroll_line {
        st.scroll_line = line;
    } else if line >= st.scroll_line + rows {
        st.scroll_line = line + 1 - rows;
    }
}

fn load_picker_locked(st: &mut EditorState) {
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

fn new_file_locked(st: &mut EditorState) {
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

fn open_file_locked(st: &mut EditorState, dir: u16, name: &str) {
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

fn save_locked(st: &mut EditorState) {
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

fn move_vertical(st: &mut EditorState, delta: i32) {
    let (line, col) = line_col(&st.text, st.cursor);
    let total_lines = st.text.split('\n').count();
    let target = (line as i32 + delta).clamp(0, total_lines.saturating_sub(1) as i32) as usize;
    st.cursor = offset_for_line_col(&st.text, target, col);
}

pub fn handle_key_event(ev: KeyEvent) -> bool {
    let mut st = EDITOR.lock();
    if st.picker_open {
        match ev {
            KeyEvent::LayoutChanged(_) => {
                st.dirty = true;
                return true;
            }
            KeyEvent::Char('\x1B') => {
                st.picker_open = false;
                st.dirty = true;
                return true;
            }
            _ => return false,
        }
    }

    match ev {
        KeyEvent::LayoutChanged(_) => {
            st.dirty = true;
            true
        }
        KeyEvent::ArrowLeft => {
            st.cursor = prev_boundary(&st.text, st.cursor);
            ensure_cursor_visible(&mut st);
            st.dirty = true;
            true
        }
        KeyEvent::ArrowRight => {
            st.cursor = next_boundary(&st.text, st.cursor);
            ensure_cursor_visible(&mut st);
            st.dirty = true;
            true
        }
        KeyEvent::ArrowUp => {
            move_vertical(&mut st, -1);
            ensure_cursor_visible(&mut st);
            st.dirty = true;
            true
        }
        KeyEvent::ArrowDown => {
            move_vertical(&mut st, 1);
            ensure_cursor_visible(&mut st);
            st.dirty = true;
            true
        }
        KeyEvent::PageUp => {
            move_vertical(&mut st, -10);
            ensure_cursor_visible(&mut st);
            st.dirty = true;
            true
        }
        KeyEvent::PageDown => {
            move_vertical(&mut st, 10);
            ensure_cursor_visible(&mut st);
            st.dirty = true;
            true
        }
        KeyEvent::Home => {
            st.cursor = line_start(&st.text, st.cursor);
            ensure_cursor_visible(&mut st);
            st.dirty = true;
            true
        }
        KeyEvent::End => {
            st.cursor = line_end(&st.text, st.cursor);
            ensure_cursor_visible(&mut st);
            st.dirty = true;
            true
        }
        KeyEvent::Char('\x08') => {
            if st.cursor > 0 {
                let prev = prev_boundary(&st.text, st.cursor);
                st.text.remove(prev);
                st.cursor = prev;
                st.modified = true;
                ensure_cursor_visible(&mut st);
                st.dirty = true;
                return true;
            }
            false
        }
        KeyEvent::Char('\n') => {
            if st.text.len() + 1 > MAX_TEXT_LEN {
                st.status_msg = String::from("Достигнут лимит размера (256 КБ)");
                st.dirty = true;
                return true;
            }
            let pos = st.cursor;
            st.text.insert(pos, '\n');
            st.cursor = pos + 1;
            st.modified = true;
            ensure_cursor_visible(&mut st);
            st.dirty = true;
            true
        }
        KeyEvent::Char('\t') => {
            let mut changed = false;
            for _ in 0..4 {
                if st.text.len() + 1 > MAX_TEXT_LEN {
                    break;
                }
                let pos = st.cursor;
                st.text.insert(pos, ' ');
                st.cursor = pos + 1;
                changed = true;
            }
            if changed {
                st.modified = true;
                ensure_cursor_visible(&mut st);
                st.dirty = true;
            }
            changed
        }
        KeyEvent::Char(ch) if !ch.is_control() => {
            if st.text.len() + ch.len_utf8() > MAX_TEXT_LEN {
                st.status_msg = String::from("Достигнут лимит размера (256 КБ)");
                st.dirty = true;
                return true;
            }
            let pos = st.cursor;
            st.text.insert(pos, ch);
            st.cursor = pos + ch.len_utf8();
            st.modified = true;
            ensure_cursor_visible(&mut st);
            st.dirty = true;
            true
        }
        _ => false,
    }
}

pub fn scroll_at(mx: i32, my: i32, wheel_delta: i32) {
    let mut st = EDITOR.lock();
    if !st.last_area.contains(mx, my) || st.picker_open || wheel_delta == 0 {
        return;
    }
    let total_lines = st.text.split('\n').count();
    let max_scroll = total_lines.saturating_sub(st.last_visible_rows.max(1));
    if wheel_delta < 0 {
        st.scroll_line = (st.scroll_line + (-wheel_delta) as usize * 3).min(max_scroll);
    } else {
        st.scroll_line = st.scroll_line.saturating_sub(wheel_delta as usize * 3);
    }
    st.dirty = true;
}

pub fn handle_click(mx: i32, my: i32) -> bool {
    let mut st = EDITOR.lock();
    let area = st.last_area;
    if !area.contains(mx, my) {
        return false;
    }

    if st.picker_open {
        let panel = picker_panel(area);
        let (up, cancel) = picker_buttons(panel);
        if up.contains(mx, my) {
            st.picker_dir = lutumfs::get_parent_dir(st.picker_dir);
            load_picker_locked(&mut st);
            return true;
        }
        if cancel.contains(mx, my) {
            st.picker_open = false;
            st.dirty = true;
            return true;
        }
        let list_y = panel.y + 70;
        let list_h = (panel.h - 70 - 12).max(22);
        if my >= list_y && my < list_y + list_h {
            let row = ((my - list_y) / 22) as usize + st.picker_scroll;
            if let Some(entry) = st.picker_entries.get(row).cloned() {
                if entry.kind == EntryKind::Dir {
                    st.picker_dir = entry.inode_idx;
                    load_picker_locked(&mut st);
                } else {
                    let dir = st.picker_dir;
                    open_file_locked(&mut st, dir, &entry.name);
                }
                return true;
            }
        }
        return true;
    }

    let (toolbar, btn_open, btn_new, btn_save) = toolbar_rects(area);
    if btn_open.contains(mx, my) {
        st.picker_open = true;
        st.picker_dir = if st.dir_inode == ROOT_INODE {
            ROOT_INODE
        } else {
            st.dir_inode
        };
        load_picker_locked(&mut st);
        return true;
    }
    if btn_new.contains(mx, my) {
        new_file_locked(&mut st);
        return true;
    }
    if btn_save.contains(mx, my) {
        save_locked(&mut st);
        return true;
    }

    let status_h = 24;
    let text_area = Rect::new(
        area.x + 1,
        toolbar.y + toolbar.h,
        area.w - 2,
        area.h - toolbar.h - status_h,
    );
    if text_area.contains(mx, my) {
        let inner = text_area.inset(14, 10);
        if my >= inner.y && mx >= inner.x {
            let row = ((my - inner.y) / ROW_H) as usize;
            let col = ((mx - inner.x) / GLYPH_W) as usize;
            let line = st.scroll_line + row;
            st.cursor = offset_for_line_col(&st.text, line, col);
            st.dirty = true;
            return true;
        }
    }
    false
}

fn push_path_label(st: &EditorState, out: &mut String) {
    out.push_str("C:");
    let dir_path = lutumfs::get_dir_path(st.dir_inode);
    for ch in dir_path.chars() {
        out.push(if ch == '/' { '\\' } else { ch });
    }
    if !out.ends_with('\\') {
        out.push('\\');
    }
    if st.file_name.is_empty() {
        out.push_str("(новый файл)");
    } else {
        out.push_str(&st.file_name);
    }
}

pub fn draw_into(canvas: &mut Canvas, area: Rect, mx: i32, my: i32, blink_on: bool) {
    canvas.set_clip(area.inset(1, 1));

    let mut st = EDITOR.lock();
    st.last_area = area;

    let (toolbar, btn_open, btn_new, btn_save) = toolbar_rects(area);

    canvas.fill_rect(toolbar, COL_TOOLBAR_BG);
    canvas.fill_rect(
        Rect::new(toolbar.x, toolbar.y + toolbar.h - 1, toolbar.w, 1),
        COL_BORDER,
    );

    let picker_open = st.picker_open;
    let draw_btn = |c: &mut Canvas, r: Rect, label: &str, base_col: Color, enabled: bool| {
        let hovered = enabled && !picker_open && r.contains(mx, my);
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

    draw_btn(canvas, btn_open, "Открыть", COL_BTN_BG, true);
    draw_btn(canvas, btn_new, "Новый", COL_BTN_BG, true);
    draw_btn(canvas, btn_save, "Сохранить", COL_BTN_GREEN, true);

    let mut path_label = String::new();
    push_path_label(&st, &mut path_label);
    if st.unsaved {
        path_label.push_str("  (не сохранён)");
    }
    let label_x = btn_save.x + btn_save.w + 14;
    draw_text_clipped(
        canvas,
        label_x,
        toolbar.y + 9,
        toolbar.x + toolbar.w - label_x - 8,
        &path_label,
        COL_CYAN,
    );

    let status_h = 24;
    let text_area = Rect::new(
        area.x + 1,
        toolbar.y + toolbar.h,
        area.w - 2,
        area.h - toolbar.h - status_h,
    );
    canvas.fill_rect(text_area, COL_TEXT_BG);

    let inner = Rect::new(
        text_area.x + 14,
        text_area.y + 10,
        (text_area.w - 28).max(40),
        (text_area.h - 20).max(18),
    );
    let visible_rows = (inner.h / ROW_H).max(1) as usize;
    st.last_visible_rows = visible_rows;

    let total_lines = st.text.split('\n').count();
    let max_scroll = total_lines.saturating_sub(visible_rows);
    if st.scroll_line > max_scroll {
        st.scroll_line = max_scroll;
    }

    let max_cols = (inner.w / GLYPH_W).max(10) as usize;
    let (cursor_line, cursor_col) = line_col(&st.text, st.cursor);

    canvas.set_clip(Rect::new(inner.x, inner.y, inner.w, inner.h));
    for (row, (li, line)) in st.text.split('\n').enumerate().skip(st.scroll_line).enumerate() {
        if row >= visible_rows {
            break;
        }
        let y = inner.y + row as i32 * ROW_H;
        let mut x = inner.x;
        for (drawn, ch) in line.chars().enumerate() {
            if drawn >= max_cols {
                break;
            }
            let color = if ch == '\t' { COL_TEXT_MUTED } else { COL_TEXT_MAIN };
            canvas.draw_char(x, y, ch, color, 1);
            x += GLYPH_W;
        }
        if blink_on && li == cursor_line && cursor_line >= st.scroll_line {
            let cx = inner.x + cursor_col.min(max_cols.saturating_sub(1)) as i32 * GLYPH_W;
            canvas.fill_rect(Rect::new(cx, y, 2, 14), COL_CURSOR);
        }
    }
    canvas.set_clip(area.inset(1, 1));

    if max_scroll > 0 {
        let track = Rect::new(text_area.x + text_area.w - 8, text_area.y + 6, 4, text_area.h - 12);
        canvas.fill_rounded_rect(track, 2, Color::rgb(24, 32, 42));
        let thumb_h = ((visible_rows * track.h as usize) / total_lines.max(1)).max(18) as i32;
        let travel = (track.h - thumb_h).max(0);
        let thumb_y = track.y + ((st.scroll_line as i32 * travel) / max_scroll as i32);
        canvas.fill_rounded_rect(Rect::new(track.x, thumb_y, 4, thumb_h), 2, COL_CYAN);
    }

    let status_bar = Rect::new(area.x + 1, area.y + area.h - status_h, area.w - 2, status_h - 1);
    canvas.fill_rect(status_bar, COL_TOOLBAR_BG);
    canvas.fill_rect(
        Rect::new(status_bar.x, status_bar.y, status_bar.w, 1),
        COL_BORDER,
    );

    let mut status_line = String::new();
    if st.status_msg.is_empty() {
        status_line.push_str(&path_label);
        status_line.push_str(if st.modified { " | Изменено" } else { " | Сохранено" });
    } else {
        status_line.push_str(&st.status_msg);
    }

    let right_text = {
        let mut s = String::from("Стр ");
        push_u64(&mut s, cursor_line as u64 + 1);
        s.push_str(", кол ");
        push_u64(&mut s, cursor_col as u64 + 1);
        s.push_str(" | ");
        push_u64(&mut s, st.text.len() as u64);
        s.push_str(" Б");
        s
    };
    let right_w = (right_text.chars().count() as i32) * GLYPH_W;
    draw_text_clipped(
        canvas,
        status_bar.x + 10,
        status_bar.y + 5,
        status_bar.w - right_w - 28,
        &status_line,
        if st.modified { COL_YELLOW } else { COL_TEXT_MUTED },
    );
    draw_text_clipped(
        canvas,
        status_bar.x + status_bar.w - right_w - 10,
        status_bar.y + 5,
        right_w + 4,
        &right_text,
        COL_TEXT_MUTED,
    );

    if st.picker_open {
        canvas.fill_rect_alpha(area, Color::rgb(4, 8, 12), 150);
        let panel = picker_panel(area);
        canvas.fill_rounded_rect(panel, 8, COL_PANEL_BG);
        canvas.draw_rounded_rect_outline(panel, 8, 1, COL_BORDER);

        canvas.draw_text(panel.x + 14, panel.y + 10, "Открыть файл", COL_CYAN, 1);
        let (up, cancel) = picker_buttons(panel);

        let draw_small_btn = |c: &mut Canvas, r: Rect, label: &str, base: Color| {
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
        draw_small_btn(canvas, up, "^ Наверх", COL_BTN_BG);
        draw_small_btn(canvas, cancel, "Отмена", COL_BTN_BG);

        let mut dir_label = String::from("C:");
        let cur_p = lutumfs::get_dir_path(st.picker_dir);
        for ch in cur_p.chars() {
            dir_label.push(if ch == '/' { '\\' } else { ch });
        }
        let path_x = up.x + up.w + 10;
        draw_text_clipped(
            canvas,
            path_x,
            panel.y + 42,
            cancel.x - path_x - 8,
            &dir_label,
            COL_YELLOW,
        );

        canvas.fill_rect(
            Rect::new(panel.x + 1, panel.y + 64, panel.w - 2, 1),
            COL_BORDER,
        );

        let list_y = panel.y + 70;
        let list_h = (panel.h - 70 - 12).max(22);
        let rows = (list_h / 22) as usize;
        if st.picker_entries.is_empty() {
            draw_text_clipped(
                canvas,
                panel.x + 14,
                list_y + 4,
                panel.w - 28,
                "В этой папке нет файлов",
                COL_TEXT_MUTED,
            );
        }
        for (idx, entry) in st.picker_entries.iter().enumerate().skip(st.picker_scroll) {
            let rel = idx - st.picker_scroll;
            if rel >= rows {
                break;
            }
            let row_rect = Rect::new(panel.x + 8, list_y + rel as i32 * 22, panel.w - 16, 20);
            if row_rect.contains(mx, my) {
                canvas.fill_rounded_rect(row_rect, 3, COL_ROW_HOVER);
            }
            if entry.kind == EntryKind::Dir {
                canvas.fill_rounded_rect(
                    Rect::new(row_rect.x + 6, row_rect.y + 4, 14, 11),
                    2,
                    COL_YELLOW,
                );
                draw_text_clipped(
                    canvas,
                    row_rect.x + 26,
                    row_rect.y + 2,
                    row_rect.w - 82,
                    &entry.name,
                    COL_TEXT_MAIN,
                );
                canvas.draw_text(row_rect.x + row_rect.w - 46, row_rect.y + 2, "<DIR>", COL_YELLOW, 1);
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
                    COL_GREEN,
                );
                canvas.draw_text(
                    row_rect.x + row_rect.w - size_w - 6,
                    row_rect.y + 2,
                    &size_str,
                    COL_TEXT_MUTED,
                    1,
                );
            }
        }
    }

    canvas.reset_clip();
}
