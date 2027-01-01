//! Проводник: отрисовка списка файлов, предпросмотра и диалога.

use crate::graphics::{Canvas, Color, Rect};
use crate::lutumfs::{EntryKind, ROOT_INODE};
use alloc::string::String;

use super::state::*;

const COLOR_FOLDER_TAB: Color = Color::rgb(214, 168, 20);
const COL_FILE_ICON: Color = Color::rgb(64, 104, 132);
const COL_FILE_LINE: Color = Color::rgb(188, 220, 232);

pub(super) fn push_u64(s: &mut String, mut n: u64) {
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

pub(super) struct ToolbarLayout {
    pub rect: Rect,
    pub up: Rect,
    pub new_file: Rect,
    pub new_dir: Rect,
    pub del: Rect,
    pub refresh: Rect,
    pub rename: Rect,
    pub editor: Rect,
}

const TOOLBAR_LABELS: [&str; 7] = [
    "^ Наверх",
    "+ Файл",
    "+ Папка",
    "Удалить",
    "Обновить",
    "Переименовать",
    "Редактор",
];

pub(super) fn toolbar_layout(area: Rect) -> ToolbarLayout {
    let toolbar_w = area.w - 2;
    let mut rects = [Rect::new(0, 0, 0, 0); 7];
    let mut row = 0i32;
    let mut x = 8i32;
    for (i, label) in TOOLBAR_LABELS.iter().enumerate() {
        let w = (label.chars().count() as i32) * 8 + 18;
        if x + w > toolbar_w - 8 && x > 8 {
            row += 1;
            x = 8;
        }
        rects[i] = Rect::new(x, 5 + row * 30, w, 24);
        x += w + 6;
    }
    let h = 5 + (row + 1) * 24 + row * 6 + 5;
    let toolbar = Rect::new(area.x + 1, area.y, toolbar_w, h);
    for r in rects.iter_mut() {
        r.x += toolbar.x;
        r.y += toolbar.y;
    }
    ToolbarLayout {
        rect: toolbar,
        up: rects[0],
        new_file: rects[1],
        new_dir: rects[2],
        del: rects[3],
        refresh: rects[4],
        rename: rects[5],
        editor: rects[6],
    }
}

pub(super) fn rename_dialog(area: Rect) -> Rect {
    let w = (area.w - 60).clamp(300, 430);
    let h = 166;
    Rect::new(area.x + (area.w - w) / 2, area.y + (area.h - h) / 2, w, h)
}

pub(super) fn rename_buttons(dialog: Rect) -> (Rect, Rect) {
    let ok = Rect::new(dialog.x + dialog.w - 178, dialog.y + dialog.h - 34, 78, 24);
    let cancel = Rect::new(dialog.x + dialog.w - 92, dialog.y + dialog.h - 34, 78, 24);
    (ok, cancel)
}

pub fn draw_into(canvas: &mut Canvas, area: Rect, mx: i32, my: i32, blink_on: bool) {
    canvas.set_clip(area.inset(1, 1));

    let mut st = EXPLORER.lock();
    st.last_area = area;

    let tb = toolbar_layout(area);
    let toolbar = tb.rect;
    canvas.fill_rect(toolbar, COL_TOOLBAR_BG);
    canvas.fill_rect(
        Rect::new(toolbar.x, toolbar.y + toolbar.h - 1, toolbar.w, 1),
        COL_BORDER,
    );

    let (btn_up, btn_new_file, btn_new_dir, btn_del, btn_refresh, btn_rename, btn_editor) = (
        tb.up,
        tb.new_file,
        tb.new_dir,
        tb.del,
        tb.refresh,
        tb.rename,
        tb.editor,
    );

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
        let text_w = (label.chars().count() as i32) * 8;
        c.draw_text(
            r.x + ((r.w - text_w) / 2).max(4),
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

    draw_btn(canvas, btn_up, "^ Наверх", COL_BTN_BG, can_go_up);
    draw_btn(canvas, btn_new_file, "+ Файл", COL_BTN_GREEN, true);
    draw_btn(canvas, btn_new_dir, "+ Папка", COL_BTN_BG, true);
    draw_btn(canvas, btn_del, "Удалить", COL_BTN_RED, has_selection);
    draw_btn(canvas, btn_refresh, "Обновить", COL_BTN_BG, true);
    draw_btn(
        canvas,
        btn_rename,
        "Переименовать",
        COL_BTN_BG,
        has_selection,
    );
    draw_btn(
        canvas,
        btn_editor,
        "Редактор",
        COL_BTN_BLUE,
        selection_is_file,
    );

    let addr_bar = Rect::new(area.x + 1, toolbar.y + toolbar.h, area.w - 2, 26);
    canvas.fill_rect(addr_bar, Color::rgb(15, 20, 27));
    canvas.fill_rect(
        Rect::new(addr_bar.x, addr_bar.y + addr_bar.h - 1, addr_bar.w, 1),
        COL_BORDER,
    );
    let mut win_path = String::from("Диск C:");
    let cur_p = if st.cwd_path.is_empty() {
        "/"
    } else {
        st.cwd_path.as_str()
    };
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
    let body_h = (area.h - toolbar.h - 26 - status_h).max(40);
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
    let visible_rows = (((max_row_y - row_y) / 22) + 1).max(1) as usize;
    st.last_visible_rows = visible_rows;
    let max_scroll = st.entries.len().saturating_sub(visible_rows);
    if st.scroll_offset > max_scroll {
        st.scroll_offset = max_scroll;
    }
    let scroll_offset = st.scroll_offset;

    for (idx, entry) in st.entries.iter().enumerate().skip(scroll_offset) {
        if row_y > max_row_y {
            break;
        }
        let row_rect = Rect::new(left_panel.x + 4, row_y, left_panel.w - 16, 20);
        let is_selected = st.selected_idx == Some(idx);
        let is_hovered = row_rect.contains(mx, my);

        if is_selected {
            canvas.fill_rounded_rect(row_rect, 3, COL_ROW_SELECTED);
        } else if is_hovered {
            canvas.fill_rounded_rect(row_rect, 3, COL_ROW_HOVER);
        }

        if entry.kind == EntryKind::Dir {
            canvas.fill_rounded_rect(
                Rect::new(row_rect.x + 6, row_rect.y + 3, 14, 11),
                2,
                COL_YELLOW,
            );
            canvas.fill_rect(
                Rect::new(row_rect.x + 6, row_rect.y + 6, 14, 5),
                COLOR_FOLDER_TAB,
            );
            draw_text_clipped(
                canvas,
                row_rect.x + 26,
                row_rect.y + 2,
                row_rect.w - 74,
                &entry.name,
                COL_TEXT_MAIN,
            );
            canvas.draw_text(
                row_rect.x + row_rect.w - 44,
                row_rect.y + 2,
                "<DIR>",
                COL_YELLOW,
                1,
            );
        } else {
            canvas.fill_rounded_rect(
                Rect::new(row_rect.x + 7, row_rect.y + 3, 12, 14),
                2,
                COL_FILE_ICON,
            );
            canvas.fill_rect(
                Rect::new(row_rect.x + 9, row_rect.y + 6, 8, 1),
                COL_FILE_LINE,
            );
            canvas.fill_rect(
                Rect::new(row_rect.x + 9, row_rect.y + 9, 8, 1),
                COL_FILE_LINE,
            );
            canvas.fill_rect(
                Rect::new(row_rect.x + 9, row_rect.y + 12, 6, 1),
                COL_FILE_LINE,
            );

            let mut size_str = String::new();
            if entry.size >= 1024 {
                push_u64(&mut size_str, (entry.size as u64 + 512) / 1024);
                size_str.push_str(" KB");
            } else {
                push_u64(&mut size_str, entry.size as u64);
                size_str.push_str(" B");
            }
            let size_w = (size_str.chars().count() as i32) * 8;

            draw_text_clipped(
                canvas,
                row_rect.x + 26,
                row_rect.y + 2,
                row_rect.w - size_w - 40,
                &entry.name,
                COL_TEXT_MAIN,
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

    let total = st.entries.len();
    if total > visible_rows {
        let track = Rect::new(
            left_panel.x + left_panel.w - 10,
            left_panel.y + 28,
            4,
            (visible_rows as i32 * 22 - 2).max(18),
        );
        canvas.fill_rounded_rect(track, 2, Color::rgb(24, 32, 42));
        let thumb_h = ((visible_rows * track.h as usize) / total).max(18) as i32;
        let travel = (track.h - thumb_h).max(0);
        let thumb_y = if max_scroll > 0 {
            track.y + ((scroll_offset as i32 * travel) / max_scroll as i32)
        } else {
            track.y
        };
        canvas.fill_rounded_rect(Rect::new(track.x, thumb_y, 4, thumb_h), 2, COL_CYAN);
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
            draw_text_clipped(
                canvas,
                right_panel.x + 10,
                text_y,
                line_w,
                line,
                COL_TEXT_MAIN,
            );
            text_y += 18;
        }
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
            let text_w = (label.chars().count() as i32) * 8;
            c.draw_text(
                r.x + ((r.w - text_w) / 2).max(4),
                r.y + 4,
                label,
                COL_TEXT_MAIN,
                1,
            );
        };
        draw_btn(canvas, ok, "ОК", COL_BTN_GREEN);
        draw_btn(canvas, cancel, "Отмена", COL_BTN_BG);
    }

    canvas.reset_clip();
}
