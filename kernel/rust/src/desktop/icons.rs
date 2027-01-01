//! Отрисовка значков рабочего стола.

use crate::graphics::{Canvas, Color, Rect};

use super::state::*;

pub(super) fn draw_desktop_icon_by_app(
    canvas: &mut Canvas,
    app: AppId,
    bounds: Rect,
    alpha: u8,
    sel: bool,
) {
    match app {
        AppId::Terminal => draw_terminal_icon(canvas, bounds, alpha, sel),
        AppId::Files => draw_files_icon(canvas, bounds, alpha, sel),
        AppId::Resources => draw_resources_icon(canvas, bounds, alpha, sel),
        AppId::Editor => draw_editor_icon(canvas, bounds, alpha, sel),
    }
}

pub(super) fn draw_icon_selection(
    canvas: &mut Canvas,
    bounds: Rect,
    hover_alpha: u8,
    selected: bool,
) {
    if hover_alpha > 0 {
        canvas.fill_rounded_rect_alpha(bounds, 8, Color::rgb(255, 255, 255), hover_alpha);
        let border_alpha = if selected {
            210
        } else {
            hover_alpha.saturating_mul(3)
        };
        canvas.draw_rounded_rect_outline_alpha(
            bounds,
            8,
            1,
            Color::rgb(180, 240, 230),
            border_alpha,
        );
    }
}

pub(super) fn draw_terminal_icon(
    canvas: &mut Canvas,
    bounds: Rect,
    hover_alpha: u8,
    selected: bool,
) {
    draw_icon_selection(canvas, bounds, hover_alpha, selected);
    let icon_box = Rect::new(bounds.x + 20, bounds.y + 8, 44, 36);
    canvas.fill_rect_alpha(
        Rect::new(icon_box.x + 2, icon_box.y + 3, icon_box.w, icon_box.h),
        COL_SHADOW,
        100,
    );
    canvas.fill_rounded_rect(icon_box, 5, Color::rgb(22, 31, 42));
    canvas.fill_rect(
        Rect::new(icon_box.x, icon_box.y, icon_box.w, 8),
        Color::rgb(44, 62, 80),
    );
    canvas.draw_rect_outline(icon_box, 1, Color::rgb(127, 140, 141));
    canvas.draw_text(icon_box.x + 8, icon_box.y + 16, ">_", COL_ACCENT_TEAL, 1);

    let label_x = bounds.x + (bounds.w - 64) / 2;
    let label_y = bounds.y + 52;
    canvas.draw_text(
        label_x + 1,
        label_y + 1,
        "Терминал",
        Color::rgb(8, 42, 38),
        1,
    );
    canvas.draw_text(label_x, label_y, "Терминал", COL_TEXT_PRIMARY, 1);
}

pub(super) fn draw_files_icon(canvas: &mut Canvas, bounds: Rect, hover_alpha: u8, selected: bool) {
    draw_icon_selection(canvas, bounds, hover_alpha, selected);
    let icon_box = Rect::new(bounds.x + 20, bounds.y + 8, 44, 36);
    canvas.fill_rect_alpha(
        Rect::new(icon_box.x + 2, icon_box.y + 3, icon_box.w, icon_box.h),
        COL_SHADOW,
        100,
    );
    // Жёлтая папка в стиле Windows Explorer
    canvas.fill_rounded_rect(
        Rect::new(icon_box.x + 2, icon_box.y + 4, 18, 8),
        2,
        Color::rgb(212, 160, 23),
    );
    canvas.fill_rounded_rect(
        Rect::new(icon_box.x + 2, icon_box.y + 9, 40, 25),
        4,
        Color::rgb(241, 196, 15),
    );
    canvas.fill_rect(
        Rect::new(icon_box.x + 4, icon_box.y + 13, 36, 3),
        Color::rgb(249, 224, 118),
    );

    let label_x = bounds.x + (bounds.w - 40) / 2;
    let label_y = bounds.y + 52;
    canvas.draw_text(label_x + 1, label_y + 1, "Файлы", Color::rgb(8, 42, 38), 1);
    canvas.draw_text(label_x, label_y, "Файлы", COL_TEXT_PRIMARY, 1);
}

pub(super) fn draw_editor_icon(canvas: &mut Canvas, bounds: Rect, hover_alpha: u8, selected: bool) {
    draw_icon_selection(canvas, bounds, hover_alpha, selected);
    let icon_box = Rect::new(bounds.x + 20, bounds.y + 8, 44, 36);
    canvas.fill_rect_alpha(
        Rect::new(icon_box.x + 2, icon_box.y + 3, icon_box.w, icon_box.h),
        COL_SHADOW,
        100,
    );
    // Лист бумаги в тёмной обложке
    canvas.fill_rounded_rect(icon_box, 5, Color::rgb(22, 31, 42));
    canvas.draw_rect_outline(icon_box, 1, Color::rgb(127, 140, 141));
    let page = Rect::new(icon_box.x + 9, icon_box.y + 5, 26, 27);
    canvas.fill_rect(page, Color::rgb(236, 240, 241));
    canvas.fill_rect(
        Rect::new(page.x, page.y, 4, page.h),
        Color::rgb(155, 89, 182),
    );
    let line_col = Color::rgb(120, 144, 156);
    for i in 0..4 {
        canvas.fill_rect(
            Rect::new(page.x + 8, page.y + 6 + i * 5, 14 - (i % 2) * 4, 2),
            line_col,
        );
    }

    let label_x = bounds.x + (bounds.w - 56) / 2;
    let label_y = bounds.y + 52;
    canvas.draw_text(
        label_x + 1,
        label_y + 1,
        "Блокнот",
        Color::rgb(8, 42, 38),
        1,
    );
    canvas.draw_text(label_x, label_y, "Блокнот", COL_TEXT_PRIMARY, 1);
}

pub(super) fn draw_resources_icon(
    canvas: &mut Canvas,
    bounds: Rect,
    hover_alpha: u8,
    selected: bool,
) {
    draw_icon_selection(canvas, bounds, hover_alpha, selected);
    let icon_box = Rect::new(bounds.x + 20, bounds.y + 8, 44, 36);
    canvas.fill_rect_alpha(
        Rect::new(icon_box.x + 2, icon_box.y + 3, icon_box.w, icon_box.h),
        COL_SHADOW,
        100,
    );
    canvas.fill_rounded_rect(icon_box, 5, Color::rgb(22, 31, 42));
    canvas.draw_rect_outline(icon_box, 1, Color::rgb(127, 140, 141));
    canvas.fill_rect(
        Rect::new(icon_box.x + 8, icon_box.y + 20, 5, 10),
        COL_ACCENT_BLUE,
    );
    canvas.fill_rect(
        Rect::new(icon_box.x + 16, icon_box.y + 13, 5, 17),
        COL_ACCENT_TEAL,
    );
    canvas.fill_rect(
        Rect::new(icon_box.x + 24, icon_box.y + 17, 5, 13),
        Color::rgb(241, 196, 15),
    );
    canvas.fill_rect(
        Rect::new(icon_box.x + 32, icon_box.y + 10, 5, 20),
        Color::rgb(155, 89, 182),
    );

    let label_x = bounds.x + (bounds.w - 56) / 2;
    let label_y = bounds.y + 52;
    canvas.draw_text(
        label_x + 1,
        label_y + 1,
        "Ресурсы",
        Color::rgb(8, 42, 38),
        1,
    );
    canvas.draw_text(label_x, label_y, "Ресурсы", COL_TEXT_PRIMARY, 1);
}
