//! Проводник: обработка клавиш, прокрутки и кликов.

use crate::graphics::Rect;
use crate::keyboard::KeyEvent;
use crate::lutumfs::{self, EntryKind, ROOT_INODE};
use crate::timer;
use alloc::string::String;

use super::render::{push_u64, rename_buttons, rename_dialog, toolbar_layout};
use super::state::*;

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
    let max_scroll = st.entries.len().saturating_sub(st.last_visible_rows.max(1));
    let next = if wheel_delta < 0 {
        st.scroll_offset
            .saturating_add((-wheel_delta) as usize)
            .min(max_scroll)
    } else {
        st.scroll_offset.saturating_sub(wheel_delta as usize)
    };
    if next != st.scroll_offset {
        st.scroll_offset = next;
        st.dirty = true;
    }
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

    let tb = toolbar_layout(area);
    let toolbar_h = tb.rect.h;
    let addr_bar = Rect::new(area.x + 1, area.y + toolbar_h, area.w - 2, 26);

    let (btn_up, btn_new_file, btn_new_dir, btn_del, btn_refresh, btn_rename, btn_editor) = (
        tb.up,
        tb.new_file,
        tb.new_dir,
        tb.del,
        tb.refresh,
        tb.rename,
        tb.editor,
    );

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
    let body_h = (area.h - toolbar_h - 26 - status_h).max(40);
    let left_w = ((area.w * 46) / 100).max(160);
    let left_panel = Rect::new(area.x + 8, body_y + 6, left_w - 12, body_h - 12);

    if left_panel.contains(mx, my) {
        let rel_y = my - (left_panel.y + 28);
        if rel_y >= 0 && my <= left_panel.y + left_panel.h - 20 {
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
