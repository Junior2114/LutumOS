//! Блокнот: отрисовка панели, текста и выбора файла.

use crate::graphics::{Canvas, Color, Rect};
use crate::lutumfs::{self, EntryKind};
use alloc::string::String;

use super::state::*;
use super::text::*;

pub(super) fn draw_text_clipped(
    canvas: &mut Canvas,
    x: i32,
    y: i32,
    max_w: i32,
    text: &str,
    color: Color,
) {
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

pub(super) fn toolbar_rects(area: Rect) -> (Rect, Rect, Rect, Rect) {
    let toolbar = Rect::new(area.x + 1, area.y, area.w - 2, 34);
    let btn_open = Rect::new(toolbar.x + 8, toolbar.y + 5, 82, 24);
    let btn_new = Rect::new(toolbar.x + 98, toolbar.y + 5, 76, 24);
    let btn_save = Rect::new(toolbar.x + 182, toolbar.y + 5, 96, 24);
    (toolbar, btn_open, btn_new, btn_save)
}

pub(super) fn picker_panel(area: Rect) -> Rect {
    let w = (area.w - 80).clamp(300, 520);
    let h = (area.h - 90).clamp(200, 420);
    Rect::new(area.x + (area.w - w) / 2, area.y + (area.h - h) / 2, w, h)
}

pub(super) fn picker_buttons(panel: Rect) -> (Rect, Rect) {
    let up = Rect::new(panel.x + 12, panel.y + 36, 86, 24);
    let cancel = Rect::new(panel.x + panel.w - 104, panel.y + 36, 92, 24);
    (up, cancel)
}

pub(super) fn push_path_label(st: &EditorState, out: &mut String) {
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
            if enabled {
                COL_TEXT_MAIN
            } else {
                COL_TEXT_MUTED
            },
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
    for (row, (li, line)) in st
        .text
        .split('\n')
        .enumerate()
        .skip(st.scroll_line)
        .enumerate()
    {
        if row >= visible_rows {
            break;
        }
        let y = inner.y + row as i32 * ROW_H;
        let mut x = inner.x;
        for (drawn, ch) in line.chars().enumerate() {
            if drawn >= max_cols {
                break;
            }
            let color = if ch == '\t' {
                COL_TEXT_MUTED
            } else {
                COL_TEXT_MAIN
            };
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
        let track = Rect::new(
            text_area.x + text_area.w - 8,
            text_area.y + 6,
            4,
            text_area.h - 12,
        );
        canvas.fill_rounded_rect(track, 2, Color::rgb(24, 32, 42));
        let thumb_h = ((visible_rows * track.h as usize) / total_lines.max(1)).max(18) as i32;
        let travel = (track.h - thumb_h).max(0);
        let thumb_y = track.y + ((st.scroll_line as i32 * travel) / max_scroll as i32);
        canvas.fill_rounded_rect(Rect::new(track.x, thumb_y, 4, thumb_h), 2, COL_CYAN);
    }

    let status_bar = Rect::new(
        area.x + 1,
        area.y + area.h - status_h,
        area.w - 2,
        status_h - 1,
    );
    canvas.fill_rect(status_bar, COL_TOOLBAR_BG);
    canvas.fill_rect(
        Rect::new(status_bar.x, status_bar.y, status_bar.w, 1),
        COL_BORDER,
    );

    let mut status_line = String::new();
    if st.status_msg.is_empty() {
        status_line.push_str(&path_label);
        status_line.push_str(if st.modified {
            " | Изменено"
        } else {
            " | Сохранено"
        });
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
        if st.modified {
            COL_YELLOW
        } else {
            COL_TEXT_MUTED
        },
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
