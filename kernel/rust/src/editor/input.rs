//! Блокнот: обработка клавиш, прокрутки и кликов.

use crate::graphics::Rect;
use crate::keyboard::KeyEvent;
use crate::lutumfs::{self, EntryKind, ROOT_INODE};
use alloc::string::String;

use super::render::{picker_buttons, picker_panel, toolbar_rects};
use super::state::*;
use super::text::*;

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
