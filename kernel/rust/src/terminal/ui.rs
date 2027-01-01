//! Терминал: ввод с клавиатуры, клики и отрисовка.

use crate::graphics::{Canvas, Color, Rect};
use crate::keyboard::{self, KeyEvent, Layout};
use crate::lutumfs::{self, ROOT_INODE};
use alloc::string::String;
use alloc::vec::Vec;

use super::commands::execute_command;
use super::output::*;
use super::state::*;

pub fn init() {
    let mut state = TerminalState {
        lines: Vec::new(),
        input: String::with_capacity(128),
        cmd_history: Vec::new(),
        history_pos: None,
        scroll_offset: 0,
        scroll_target: 0,
        last_visible_rows: 22,
        cwd_inode: ROOT_INODE,
        current_color: COL_FG_DEFAULT,
        dirty: true,
        theme: 0,
        settings_open: false,
        last_area: Rect::new(0, 0, 0, 0),
    };
    state.lines.push(TermLine::new());
    push_text_unlocked(
        &mut state,
        "LutumOS 64-bit Graphical Terminal\n",
        COL_FG_CYAN,
    );
    push_text_unlocked(
        &mut state,
        "Alt+Shift: EN/RU | Up/Down: история команд | Колесо мыши: скролл\n\n",
        COL_FG_MUTED,
    );
    *TERM.lock() = Some(state);
}

pub fn handle_click(mx: i32, my: i32) -> bool {
    let area = {
        let guard = TERM.lock();
        match *guard {
            Some(ref s) => s.last_area,
            None => return false,
        }
    };
    if !area.contains(mx, my) {
        return false;
    }

    let status_bar = Rect::new(area.x + 1, area.y + area.h - 26, area.w - 2, 25);
    let settings_btn = Rect::new(status_bar.x + status_bar.w - 118, status_bar.y + 4, 106, 18);
    if settings_btn.contains(mx, my) {
        let mut guard = TERM.lock();
        if let Some(ref mut s) = *guard {
            s.settings_open = !s.settings_open;
            s.dirty = true;
        }
        return true;
    }

    // Если панель открыта — обрабатываем выбор темы и клик вне панели.
    let settings_open = {
        let guard = TERM.lock();
        guard.as_ref().map(|s| s.settings_open).unwrap_or(false)
    };
    if settings_open {
        let panel_w = 280i32;
        let panel_h = 36 + (THEMES.len() as i32) * 22 + 28;
        let panel = Rect::new(
            area.x + (area.w - panel_w) / 2,
            area.y + 16,
            panel_w,
            panel_h,
        );
        if !panel.contains(mx, my) {
            let mut guard = TERM.lock();
            if let Some(ref mut s) = *guard {
                s.settings_open = false;
                s.dirty = true;
            }
            return true;
        }
        for i in 0..THEMES.len() {
            let row = Rect::new(
                panel.x + 12,
                panel.y + 30 + (i as i32) * 22,
                panel.w - 24,
                18,
            );
            if row.contains(mx, my) {
                let mut guard = TERM.lock();
                if let Some(ref mut s) = *guard {
                    s.theme = i;
                    s.settings_open = false;
                    s.dirty = true;
                }
                return true;
            }
        }
        let close_btn = Rect::new(panel.x + panel.w - 74, panel.y + panel.h - 22, 62, 16);
        if close_btn.contains(mx, my) {
            let mut guard = TERM.lock();
            if let Some(ref mut s) = *guard {
                s.settings_open = false;
                s.dirty = true;
            }
            return true;
        }
        return true;
    }

    false
}

pub fn take_dirty() -> bool {
    let mut guard = TERM.lock();
    if let Some(ref mut state) = *guard {
        let d = state.dirty;
        state.dirty = false;
        return d;
    }
    false
}

pub fn handle_key_event(ev: KeyEvent) -> bool {
    match ev {
        KeyEvent::LayoutChanged(_) => {
            let mut guard = TERM.lock();
            if let Some(ref mut state) = *guard {
                state.dirty = true;
            }
            true
        }
        KeyEvent::ArrowUp => {
            let mut guard = TERM.lock();
            if let Some(ref mut state) = *guard {
                if state.cmd_history.is_empty() {
                    return false;
                }
                let next_idx = match state.history_pos {
                    None => state.cmd_history.len() - 1,
                    Some(idx) => idx.saturating_sub(1),
                };
                state.history_pos = Some(next_idx);
                state.input = state.cmd_history[next_idx].clone();
                state.scroll_offset = 0;
                state.scroll_target = 0;
                state.dirty = true;
                return true;
            }
            false
        }
        KeyEvent::ArrowDown => {
            let mut guard = TERM.lock();
            if let Some(ref mut state) = *guard {
                if let Some(idx) = state.history_pos {
                    if idx + 1 < state.cmd_history.len() {
                        let next_idx = idx + 1;
                        state.history_pos = Some(next_idx);
                        state.input = state.cmd_history[next_idx].clone();
                    } else {
                        state.history_pos = None;
                        state.input.clear();
                    }
                    state.scroll_offset = 0;
                    state.scroll_target = 0;
                    state.dirty = true;
                    return true;
                }
            }
            false
        }
        KeyEvent::PageUp => {
            scroll_by(-6);
            true
        }
        KeyEvent::PageDown => {
            scroll_by(6);
            true
        }
        KeyEvent::Char('\n') => {
            let cmd = {
                let mut guard = TERM.lock();
                if let Some(ref mut state) = *guard {
                    let line = state.input.clone();
                    let cwd_path = lutumfs::get_dir_path(state.cwd_inode);
                    push_text_unlocked(state, "LutumOS:", COL_FG_GREEN);
                    push_text_unlocked(state, &cwd_path, COL_FG_CYAN);
                    push_text_unlocked(state, "> ", COL_FG_GREEN);
                    push_text_unlocked(state, &line, COL_FG_DEFAULT);
                    push_text_unlocked(state, "\n", COL_FG_DEFAULT);

                    if !line.trim().is_empty() {
                        let should_save = state
                            .cmd_history
                            .last()
                            .map(|last| last != &line)
                            .unwrap_or(true);
                        if should_save {
                            state.cmd_history.push(line.clone());
                            const SLACK: usize = 10;
                            if state.cmd_history.len() > MAX_CMD_HISTORY + SLACK {
                                let extra = state.cmd_history.len() - MAX_CMD_HISTORY;
                                state.cmd_history.drain(0..extra);
                            }
                        }
                    }

                    state.input.clear();
                    state.history_pos = None;
                    state.scroll_offset = 0;
                    state.scroll_target = 0;
                    line
                } else {
                    return false;
                }
            };
            execute_command(&cmd);
            true
        }
        KeyEvent::Char('\x08') => {
            let mut guard = TERM.lock();
            if let Some(ref mut state) = *guard {
                if state.input.pop().is_some() {
                    state.dirty = true;
                    return true;
                }
            }
            false
        }
        KeyEvent::Char(ch) if !ch.is_control() => {
            let mut guard = TERM.lock();
            if let Some(ref mut state) = *guard {
                if state.input.chars().count() < 120 {
                    state.input.push(ch);
                    state.scroll_offset = 0;
                    state.scroll_target = 0;
                    state.dirty = true;
                    return true;
                }
            }
            false
        }
        _ => false,
    }
}

pub fn draw_into(canvas: &mut Canvas, area: Rect, mx: i32, my: i32, blink_on: bool) {
    let mut guard = TERM.lock();
    let state = match *guard {
        Some(ref mut s) => s,
        None => return,
    };

    state.last_area = area;

    let status_h = 26;
    let text_area = Rect::new(area.x, area.y, area.w, area.h - status_h);
    let inner = text_area.inset(14, 12);

    let theme = THEMES[state.theme.min(THEMES.len() - 1)];

    // Плавный скролл: подтягиваем текущее смещение к целевому.
    let visible_rows_tmp = (inner.h / 18).max(1) as usize;
    let max_scroll_tmp = state
        .lines
        .len()
        .saturating_sub(visible_rows_tmp.saturating_sub(1));
    if state.scroll_target > max_scroll_tmp {
        state.scroll_target = max_scroll_tmp;
    }
    if state.scroll_offset > max_scroll_tmp {
        state.scroll_offset = max_scroll_tmp;
    }
    if state.scroll_offset != state.scroll_target {
        let diff = state.scroll_target as isize - state.scroll_offset as isize;
        let step = if diff > 0 { diff.min(2) } else { diff.max(-2) };
        state.scroll_offset = (state.scroll_offset as isize + step) as usize;
        state.dirty = true;
    }
    let glyph_w = 8;
    let row_h = 18;

    // Фон терминала: мягкий градиент и лёгкая виньетка по краям.
    canvas.fill_gradient_v(text_area, theme.bg.lerp(Color::rgb(0, 0, 0), 40), theme.bg);
    canvas.fill_rect_alpha(
        Rect::new(text_area.x, text_area.y, text_area.w, 3),
        Color::rgb(255, 255, 255),
        12,
    );
    // Тонкая внутренняя рамка.
    canvas.draw_rounded_rect_outline(text_area, 6, 1, theme.muted.blend_over(theme.bg, 120));

    let visible_rows = (inner.h / row_h).max(1) as usize;
    state.last_visible_rows = visible_rows;
    let max_cols = ((inner.w - 10) / glyph_w).max(10) as usize;

    let total_history = state.lines.len();
    let show_prompt_row = state.scroll_offset == 0;
    let history_slots = if show_prompt_row {
        visible_rows.saturating_sub(1)
    } else {
        visible_rows
    };

    let end_idx = total_history.saturating_sub(state.scroll_offset);
    let start_idx = end_idx.saturating_sub(history_slots);

    let mut cur_y = inner.y;
    for line in &state.lines[start_idx..end_idx] {
        let mut cur_x = inner.x;
        let mut drawn_chars = 0usize;
        for span in &line.spans {
            for ch in span.text.chars() {
                if drawn_chars >= max_cols {
                    break;
                }
                canvas.draw_char(cur_x, cur_y, ch, span.color, 1);
                cur_x += glyph_w;
                drawn_chars += 1;
            }
        }
        cur_y += row_h;
    }

    if show_prompt_row {
        let cwd_path = lutumfs::get_dir_path(state.cwd_inode);
        let mut input_x = inner.x;
        let mut drawn = 0usize;

        for ch in "LutumOS:".chars() {
            if drawn >= max_cols {
                break;
            }
            canvas.draw_char(input_x, cur_y, ch, theme.prompt, 1);
            input_x += glyph_w;
            drawn += 1;
        }
        for ch in cwd_path.chars() {
            if drawn >= max_cols {
                break;
            }
            canvas.draw_char(input_x, cur_y, ch, theme.accent, 1);
            input_x += glyph_w;
            drawn += 1;
        }
        for ch in "> ".chars() {
            if drawn >= max_cols {
                break;
            }
            canvas.draw_char(input_x, cur_y, ch, theme.prompt, 1);
            input_x += glyph_w;
            drawn += 1;
        }

        let avail_input_chars = max_cols.saturating_sub(drawn);
        let input_chars = state.input.chars().count();
        let skip = input_chars.saturating_sub(avail_input_chars);
        for ch in state.input.chars().skip(skip) {
            canvas.draw_char(input_x, cur_y, ch, COL_FG_DEFAULT, 1);
            input_x += glyph_w;
        }

        if blink_on && input_x + glyph_w <= inner.x + inner.w - 4 {
            canvas.fill_rect(Rect::new(input_x, cur_y, 7, 14), COL_FG_GREEN);
        }
    }

    let max_scroll = total_history.saturating_sub(visible_rows.saturating_sub(1));
    if max_scroll > 0 {
        let track = Rect::new(
            text_area.x + text_area.w - 10,
            text_area.y + 8,
            6,
            text_area.h - 16,
        );
        canvas.fill_rounded_rect(track, 3, COL_SCROLL_TRACK);
        canvas.fill_rounded_rect_alpha(track, 3, Color::rgb(255, 255, 255), 8);

        let thumb_h = ((visible_rows * track.h as usize) / total_history.max(1)).max(20) as i32;
        let travel = (track.h - thumb_h).max(0);
        let thumb_y =
            track.y + travel - ((state.scroll_offset as i32 * travel) / max_scroll as i32);
        let thumb = Rect::new(track.x, thumb_y, 6, thumb_h);
        canvas.fill_rounded_rect(thumb, 3, theme.accent);
        canvas.fill_glow(thumb.x + 3, thumb.y + thumb_h / 2, 8, theme.accent, 60);
    }

    let status_bar = Rect::new(
        area.x + 1,
        area.y + area.h - status_h,
        area.w - 2,
        status_h - 1,
    );
    canvas.fill_gradient_v(status_bar, Color::rgb(24, 34, 46), COL_STATUS_BAR);
    canvas.fill_rect(
        Rect::new(status_bar.x, status_bar.y, status_bar.w, 1),
        theme.accent.blend_over(COL_STATUS_BAR, 80),
    );
    canvas.fill_rect(
        Rect::new(status_bar.x, status_bar.y, status_bar.w, 1),
        Color::rgb(38, 50, 65),
    );

    let lang_label = match keyboard::get_layout() {
        Layout::En => "Раскладка: EN (Alt+Shift)",
        Layout::Ru => "Раскладка: RU (Alt+Shift)",
    };
    canvas.draw_text(
        status_bar.x + 12,
        status_bar.y + 5,
        lang_label,
        theme.muted,
        1,
    );
    let theme_label = THEMES[state.theme.min(THEMES.len() - 1)].name;
    canvas.draw_text(
        status_bar.x + 12 + (lang_label.chars().count() as i32) * 8 + 12,
        status_bar.y + 5,
        theme_label,
        theme.accent,
        1,
    );

    // Кнопка «Параметры» справа в строке состояния.
    let settings_btn = Rect::new(status_bar.x + status_bar.w - 118, status_bar.y + 4, 106, 18);
    let settings_hover = settings_btn.contains(mx, my);
    let settings_bg = if state.settings_open {
        theme.accent
    } else if settings_hover {
        Color::rgb(46, 60, 78)
    } else {
        Color::rgb(34, 45, 58)
    };
    canvas.fill_rounded_rect(settings_btn, 4, settings_bg);
    canvas.draw_rounded_rect_outline(settings_btn, 4, 1, theme.accent);
    canvas.draw_text(
        settings_btn.x + 8,
        settings_btn.y + 2,
        "Параметры",
        if state.settings_open {
            theme.bg
        } else {
            theme.fg
        },
        1,
    );

    // Панель выбора темы.
    if state.settings_open {
        let panel_w = 280i32;
        let panel_h = 36 + (THEMES.len() as i32) * 22 + 28;
        let panel = Rect::new(
            area.x + (area.w - panel_w) / 2,
            area.y + 16,
            panel_w,
            panel_h,
        );
        canvas.fill_rounded_rect_alpha(panel, 8, Color::rgb(8, 12, 18), 235);
        canvas.draw_rounded_rect_outline(panel, 8, 1, theme.accent);
        canvas.draw_text(panel.x + 12, panel.y + 10, "Тема терминала", theme.fg, 1);
        for (i, th) in THEMES.iter().enumerate() {
            let row = Rect::new(
                panel.x + 12,
                panel.y + 30 + (i as i32) * 22,
                panel.w - 24,
                18,
            );
            let row_hover = row.contains(mx, my);
            let row_bg = if i == state.theme {
                theme.accent
            } else if row_hover {
                Color::rgb(34, 46, 60)
            } else {
                Color::rgb(24, 32, 42)
            };
            canvas.fill_rounded_rect(row, 4, row_bg);
            canvas.draw_text(
                row.x + 8,
                row.y + 2,
                th.name,
                if i == state.theme { theme.bg } else { theme.fg },
                1,
            );
        }
        let close_btn = Rect::new(panel.x + panel.w - 74, panel.y + panel.h - 22, 62, 16);
        canvas.fill_rounded_rect(close_btn, 4, Color::rgb(70, 34, 34));
        canvas.draw_text(
            close_btn.x + 8,
            close_btn.y + 1,
            "Закрыть",
            Color::rgb(255, 200, 200),
            1,
        );
    }

    if state.scroll_offset > 0 && status_bar.w > 340 {
        canvas.draw_text(
            status_bar.x + status_bar.w - 120,
            status_bar.y + 5,
            "[История вверх]",
            COL_FG_YELLOW,
            1,
        );
    }
}
