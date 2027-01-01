//! Отрисовка рамок окон, панели задач и курсора.

use crate::graphics::{Canvas, Color, Rect};
use crate::keyboard::Layout;

use super::state::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_window_frame(
    canvas: &mut Canvas,
    win: Rect,
    title: &str,
    accent: Color,
    focus: u8,
    hover_min: u8,
    hover_max: u8,
    hover_close: u8,
) {
    // Мягкая глубокая тень: четыре слоя со смещением вниз и вправо.
    let shadow_base = 34 + (focus as u16 * 90 / 255) as u8;
    canvas.fill_rounded_rect_alpha(
        Rect::new(win.x + 18, win.y + 22, win.w, win.h),
        18,
        COL_SHADOW,
        shadow_base / 4,
    );
    canvas.fill_rounded_rect_alpha(
        Rect::new(win.x + 12, win.y + 16, win.w, win.h),
        15,
        COL_SHADOW,
        shadow_base / 2,
    );
    canvas.fill_rounded_rect_alpha(
        Rect::new(win.x + 7, win.y + 10, win.w, win.h),
        12,
        COL_SHADOW,
        (shadow_base * 3) / 4,
    );
    canvas.fill_rounded_rect_alpha(
        Rect::new(win.x + 3, win.y + 5, win.w, win.h),
        10,
        COL_SHADOW,
        shadow_base,
    );

    // Тонкая внешняя подсветка (rim light) для объёма.
    canvas.draw_rounded_rect_outline_alpha(
        Rect::new(win.x - 1, win.y - 1, win.w + 2, win.h + 2),
        12,
        1,
        Color::rgb(255, 255, 255),
        10 + focus / 12,
    );

    canvas.fill_rounded_rect(win, 12, COL_WIN_BODY);
    // Лёгкий градиент по телу окна: верх чуть светлее.
    canvas.fill_gradient_v(
        Rect::new(
            win.x + 1,
            win.y + TITLEBAR_HEIGHT + 1,
            win.w - 2,
            win.h - TITLEBAR_HEIGHT - 2,
        ),
        Color::rgb(26, 36, 48),
        COL_WIN_BODY,
    );

    let title_bg = COL_WIN_TITLE_INACTIVE.lerp(COL_WIN_TITLE_ACTIVE, focus);
    let border = COL_WIN_BORDER_INACTIVE.lerp(COL_WIN_BORDER_ACTIVE, focus);
    let full_titlebar = Rect::new(win.x, win.y, win.w, TITLEBAR_HEIGHT);
    canvas.fill_rounded_rect(full_titlebar, 12, title_bg);
    canvas.fill_rect(
        Rect::new(win.x, win.y + TITLEBAR_HEIGHT - 10, win.w, 10),
        title_bg,
    );
    // Стеклянный градиент заголовка.
    canvas.fill_gradient_v(
        Rect::new(win.x + 1, win.y + 1, win.w - 2, TITLEBAR_HEIGHT - 2),
        Color::rgb(255, 255, 255).blend_over(title_bg, 18),
        title_bg,
    );
    // Верхний блик заголовка.
    canvas.fill_rounded_rect_alpha(
        Rect::new(win.x + 2, win.y + 1, win.w - 4, 3),
        8,
        Color::rgb(255, 255, 255),
        18 + focus / 8,
    );

    canvas.fill_glow(win.x + 17, win.y + 16, 9, accent, 22 + focus / 4);
    canvas.fill_rounded_rect(Rect::new(win.x + 12, win.y + 11, 10, 10), 5, accent);
    canvas.draw_text(
        win.x + 30,
        win.y + 8,
        title,
        COL_TEXT_SUBTLE.lerp(COL_TEXT_PRIMARY, focus),
        1,
    );

    let max_rect = Rect::new(
        win.x + win.w - WIN_CTRL_W * 3,
        win.y,
        WIN_CTRL_W,
        TITLEBAR_HEIGHT,
    );
    let min_rect = Rect::new(
        win.x + win.w - WIN_CTRL_W * 2,
        win.y,
        WIN_CTRL_W,
        TITLEBAR_HEIGHT,
    );
    let close_rect = Rect::new(
        win.x + win.w - WIN_CTRL_W,
        win.y,
        WIN_CTRL_W,
        TITLEBAR_HEIGHT,
    );

    // Закруглённые подложки кнопок управления.
    canvas.fill_rounded_rect_alpha(max_rect.inset(4, 4), 6, COL_BTN_HOVER, hover_max);
    canvas.fill_rounded_rect_alpha(min_rect.inset(4, 4), 6, COL_MIN_HOVER, hover_min);
    canvas.fill_rounded_rect_alpha(close_rect.inset(4, 4), 6, COL_CLOSE_HOVER, hover_close);

    // Иконка «развернуть»: квадрат с внутренним квадратом.
    let sq = Rect::new(max_rect.x + 10, max_rect.y + 10, 12, 12);
    canvas.draw_rounded_rect_outline(sq, 2, 1, COL_TEXT_SUBTLE.lerp(COL_TEXT_PRIMARY, hover_max));
    canvas.draw_rounded_rect_outline(
        Rect::new(sq.x + 3, sq.y + 3, 6, 6),
        1,
        1,
        COL_TEXT_SUBTLE.lerp(COL_TEXT_PRIMARY, hover_max),
    );

    // Иконка «свернуть»: горизонтальная линия.
    canvas.fill_rect(
        Rect::new(min_rect.x + 9, min_rect.y + 15, 14, 2),
        COL_TEXT_SUBTLE.lerp(COL_TEXT_PRIMARY, hover_min),
    );

    // Иконка «закрыть»: крестик.
    for i in 0..11i32 {
        canvas.set_pixel(
            close_rect.x + 10 + i,
            close_rect.y + 10 + i,
            COL_TEXT_SUBTLE.lerp(COL_TEXT_PRIMARY, hover_close),
        );
        canvas.set_pixel(
            close_rect.x + 10 + i,
            close_rect.y + 20 - i,
            COL_TEXT_SUBTLE.lerp(COL_TEXT_PRIMARY, hover_close),
        );
    }

    canvas.fill_rect(
        Rect::new(win.x, win.y + TITLEBAR_HEIGHT, win.w, 1),
        COL_WIN_BORDER_INACTIVE.lerp(COL_WIN_BORDER_ACTIVE, focus / 3),
    );

    let gx = win.x + win.w - 4;
    let gy = win.y + win.h - 4;
    let grip_col = Color::rgb(95, 115, 138);
    canvas.set_pixel(gx, gy, grip_col);
    canvas.set_pixel(gx - 3, gy, grip_col);
    canvas.set_pixel(gx, gy - 3, grip_col);
    canvas.set_pixel(gx - 6, gy, grip_col);
    canvas.set_pixel(gx - 3, gy - 3, grip_col);
    canvas.set_pixel(gx, gy - 6, grip_col);

    // Мягкое «дыхание» активного окна: пульсирующее свечение акцента.
    if focus > 200 {
        let ticks = crate::timer::get_ticks();
        let phase = (ticks % 90) as i32;
        let tri = if phase < 45 { phase } else { 90 - phase };
        let pulse_alpha = (28 + (tri * 40) / 45) as u8;
        let glow_r = 16 + (tri / 9);
        canvas.fill_glow(
            win.x + win.w / 2,
            win.y + win.h / 2,
            win.w.min(win.h) / 3 + glow_r,
            accent,
            pulse_alpha / 4,
        );
        canvas.fill_glow(win.x + 17, win.y + 16, 12 + tri / 6, accent, pulse_alpha);
    }

    canvas.draw_rounded_rect_outline(win, 12, 1, border);
}

const TASKBAR_BTN_RADIUS: i32 = 10;

/// Тонкий вертикальный разделитель в панели задач: светлая грань и тёмная тень.
fn draw_taskbar_separator(canvas: &mut Canvas, x: i32, y_top: i32, h: i32) {
    canvas.fill_rect_alpha(Rect::new(x, y_top, 1, h), Color::rgb(255, 255, 255), 16);
    canvas.fill_rect_alpha(Rect::new(x + 1, y_top, 1, h), Color::rgb(0, 0, 0), 70);
}

/// Маленькая иконка приложения 20x20 для панели задач.
fn draw_taskbar_icon(canvas: &mut Canvas, x: i32, y: i32, app: AppId, accent: Color, hover: u8) {
    let dark = Color::rgb(10, 16, 24);
    match app {
        AppId::Terminal => {
            let box_r = Rect::new(x, y, 20, 20);
            canvas.fill_rounded_rect(box_r, 5, accent.blend_over(dark, 65 + hover / 8));
            canvas.draw_rounded_rect_outline_alpha(box_r, 5, 1, accent, 160);
            canvas.draw_text(x + 2, y + 2, ">_", Color::rgb(240, 250, 248), 1);
        }
        AppId::Files => {
            let base = accent.blend_over(dark, 85 + hover / 8);
            canvas.fill_rounded_rect(Rect::new(x + 1, y + 3, 10, 6), 2, base);
            canvas.fill_rounded_rect(Rect::new(x, y + 6, 20, 12), 3, base);
            canvas.fill_rect_alpha(
                Rect::new(x + 2, y + 8, 16, 1),
                Color::rgb(255, 255, 255),
                70,
            );
        }
        AppId::Resources => {
            let bars = [(2, 6), (8, 10), (14, 14)];
            for (i, &(dx, h)) in bars.iter().enumerate() {
                let col = accent.lerp(Color::rgb(255, 255, 255), (20 + i * 25) as u8);
                canvas.fill_rounded_rect(Rect::new(x + dx, y + 19 - h, 4, h), 1, col);
            }
        }
        AppId::Editor => {
            let paper = Color::rgb(232, 238, 244);
            canvas.fill_rounded_rect(Rect::new(x + 4, y + 1, 13, 18), 2, paper);
            canvas.fill_rect(Rect::new(x + 6, y + 6, 9, 2), accent);
            canvas.fill_rect(
                Rect::new(x + 6, y + 10, 9, 2),
                accent.blend_over(paper, 150),
            );
            canvas.fill_rect(
                Rect::new(x + 6, y + 14, 6, 2),
                accent.blend_over(paper, 150),
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_taskbar_app_button(
    canvas: &mut Canvas,
    rect: Rect,
    app: AppId,
    label: &str,
    accent: Color,
    vis: WindowVisibility,
    is_active: bool,
    hover: u8,
) {
    let active = vis == WindowVisibility::Open && is_active;
    let running = vis == WindowVisibility::Open;

    // Активная кнопка подсвечена цветом своего приложения.
    let base = if active {
        accent.blend_over(COL_BTN_IDLE, 72 + hover / 4)
    } else if hover > 0 {
        COL_BTN_IDLE.lerp(COL_BTN_HOVER, hover)
    } else {
        COL_BTN_IDLE
    };

    if active {
        canvas.fill_glow(rect.x + 26, rect.y + rect.h / 2, 20, accent, 30 + hover / 8);
    }

    canvas.fill_rounded_rect(rect, TASKBAR_BTN_RADIUS, base);
    // Верхний блик даёт лёгкий объём.
    canvas.fill_rounded_rect_alpha(
        Rect::new(rect.x + 2, rect.y + 1, rect.w - 4, 12),
        8,
        Color::rgb(255, 255, 255),
        if active { 20 } else { 8 + hover / 12 },
    );

    let (outline_col, outline_alpha) = if active {
        (accent, (150 + hover / 3).min(220))
    } else {
        (Color::rgb(255, 255, 255), (16 + hover / 3).min(90))
    };
    canvas.draw_rounded_rect_outline_alpha(rect, TASKBAR_BTN_RADIUS, 1, outline_col, outline_alpha);

    let icon_y = rect.y + (rect.h - 20) / 2;
    draw_taskbar_icon(canvas, rect.x + 12, icon_y, app, accent, hover);

    let text_col = if active {
        COL_TEXT_PRIMARY
    } else {
        COL_TEXT_SUBTLE.lerp(COL_TEXT_PRIMARY, hover)
    };
    canvas.draw_text(rect.x + 40, rect.y + (rect.h - 16) / 2, label, text_col, 1);

    // Индикатор под капсулой: короткая — окно открыто, точка — свёрнуто.
    // Активное окно отмечается отдельным плавающим индикатором.
    if vis != WindowVisibility::Closed && !active {
        let (ind_w, ind_col, ind_a) = if running {
            (12, accent, 190)
        } else {
            (6, COL_TEXT_SUBTLE, 150)
        };
        let ind_x = rect.x + (rect.w - ind_w) / 2;
        let ind_y = rect.y + rect.h + 1;
        if active {
            canvas.fill_glow(ind_x + ind_w / 2, ind_y + 1, 10, accent, 70);
        }
        canvas.fill_rounded_rect_alpha(Rect::new(ind_x, ind_y, ind_w, 3), 1, ind_col, ind_a);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_taskbar(
    canvas: &mut Canvas,
    layout: &StaticLayout,
    term_vis: WindowVisibility,
    res_vis: WindowVisibility,
    exp_vis: WindowVisibility,
    edit_vis: WindowVisibility,
    active_app: Option<AppId>,
    hover_term: u8,
    hover_res: u8,
    hover_exp: u8,
    hover_edit: u8,
    hover_lang: u8,
    current_layout: Layout,
    clock: Option<crate::rtc::RtcTime>,
    indicator_x: i32,
    has_active: bool,
) {
    let tb = layout.taskbar;

    // Мягкая тень над панелью: отделяет панель от рабочего стола.
    for i in 0..8 {
        let a = (40 - i * 5) as u8;
        canvas.fill_rect_alpha(Rect::new(tb.x, tb.y - i - 1, tb.w, 1), COL_SHADOW, a);
    }

    // Глубокий трёхцветный градиент фона.
    canvas.fill_gradient_v3(
        tb,
        Color::rgb(22, 31, 42),
        Color::rgb(14, 20, 28),
        Color::rgb(9, 13, 19),
    );
    // Верхняя кромка с бирюзовым отливом.
    canvas.fill_rect(Rect::new(tb.x, tb.y, tb.w, 1), Color::rgb(54, 96, 108));
    canvas.fill_rect_alpha(
        Rect::new(tb.x, tb.y + 1, tb.w, 1),
        Color::rgb(180, 240, 235),
        10,
    );

    // Знак системы слева: светящийся скруглённый квадрат с буквой L.
    let brand = layout.brand_box;
    let brand_col = Color::rgb(30, 172, 148);
    canvas.fill_glow(
        brand.x + brand.w / 2,
        brand.y + brand.h / 2,
        18,
        brand_col,
        36,
    );
    canvas.fill_rounded_rect(brand, 9, Color::rgb(20, 118, 108));
    canvas.fill_rounded_rect_alpha(
        Rect::new(brand.x + 2, brand.y + 1, brand.w - 4, 14),
        8,
        Color::rgb(255, 255, 255),
        24,
    );
    canvas.draw_rounded_rect_outline_alpha(brand, 9, 1, Color::rgb(120, 236, 214), 120);
    canvas.draw_text(brand.x + 12, brand.y + 8, "L", Color::rgb(244, 255, 252), 1);

    draw_taskbar_separator(canvas, 54, tb.y + 12, tb.h - 24);

    draw_taskbar_app_button(
        canvas,
        layout.term_task_btn,
        AppId::Terminal,
        "Терминал",
        COL_ACCENT_TEAL,
        term_vis,
        active_app == Some(AppId::Terminal),
        hover_term,
    );

    draw_taskbar_app_button(
        canvas,
        layout.files_task_btn,
        AppId::Files,
        "Файлы",
        COL_ACCENT_GOLD,
        exp_vis,
        active_app == Some(AppId::Files),
        hover_exp,
    );

    draw_taskbar_app_button(
        canvas,
        layout.res_task_btn,
        AppId::Resources,
        "Ресурсы",
        COL_ACCENT_BLUE,
        res_vis,
        active_app == Some(AppId::Resources),
        hover_res,
    );

    draw_taskbar_app_button(
        canvas,
        layout.editor_task_btn,
        AppId::Editor,
        "Блокнот",
        COL_ACCENT_VIOLET,
        edit_vis,
        active_app == Some(AppId::Editor),
        hover_edit,
    );

    draw_taskbar_separator(canvas, layout.lang_btn.x - 12, tb.y + 12, tb.h - 24);

    // Переключатель раскладки: капсула с рамкой; RU выделен бирюзовым.
    let lang_box = layout.lang_btn;
    let lang_bg = Color::rgb(27, 37, 49).lerp(COL_BTN_HOVER, hover_lang);
    canvas.fill_rounded_rect(lang_box, TASKBAR_BTN_RADIUS, lang_bg);
    let (lang_text, lang_col, lang_border, border_a) = match current_layout {
        Layout::En => (
            "EN",
            COL_TEXT_SUBTLE.lerp(COL_TEXT_PRIMARY, hover_lang),
            Color::rgb(255, 255, 255),
            (18 + hover_lang / 3).min(110),
        ),
        Layout::Ru => (
            "RU",
            COL_ACCENT_TEAL,
            COL_ACCENT_TEAL,
            (90 + hover_lang / 3).min(200),
        ),
    };
    canvas.fill_rounded_rect_alpha(
        Rect::new(lang_box.x + 2, lang_box.y + 1, lang_box.w - 4, 12),
        8,
        Color::rgb(255, 255, 255),
        8 + hover_lang / 12,
    );
    canvas.draw_rounded_rect_outline_alpha(lang_box, TASKBAR_BTN_RADIUS, 1, lang_border, border_a);
    canvas.draw_text(
        lang_box.x + (lang_box.w - 16) / 2,
        lang_box.y + (lang_box.h - 16) / 2,
        lang_text,
        lang_col,
        1,
    );

    // Плавающий индикатор активного приложения: скользит между кнопками.
    if has_active {
        let ind_w = 30;
        let ind_h = 3;
        let ind_x = indicator_x - ind_w / 2;
        let ind_y = tb.y + tb.h - 6;
        canvas.fill_glow(indicator_x, ind_y + 1, 14, COL_ACCENT_TEAL, 90);
        canvas.fill_rounded_rect_alpha(
            Rect::new(ind_x, ind_y, ind_w, ind_h),
            1,
            COL_ACCENT_TEAL,
            255,
        );
        canvas.fill_rounded_rect_alpha(
            Rect::new(ind_x + 2, ind_y - 1, ind_w - 4, 1),
            1,
            Color::rgb(255, 255, 255),
            120,
        );
    }

    // Часы: точка «система активна», время и дата из CMOS RTC.
    let clock_box = layout.clock_box;
    canvas.fill_rounded_rect(clock_box, TASKBAR_BTN_RADIUS, Color::rgb(27, 37, 49));
    canvas.draw_rounded_rect_outline_alpha(
        clock_box,
        TASKBAR_BTN_RADIUS,
        1,
        Color::rgb(255, 255, 255),
        14,
    );
    canvas.fill_rounded_rect_alpha(
        Rect::new(clock_box.x + 2, clock_box.y + 1, clock_box.w - 4, 12),
        8,
        Color::rgb(255, 255, 255),
        8,
    );
    let dot_x = clock_box.x + 15;
    let dot_y = clock_box.y + 12;
    canvas.fill_glow(dot_x, dot_y, 9, COL_ACCENT_TEAL, 80);
    canvas.fill_rounded_rect(Rect::new(dot_x - 3, dot_y - 3, 6, 6), 3, COL_ACCENT_TEAL);

    let mut time_buf = [b'-'; 8];
    let mut date_buf = [b'-'; 8];
    if let Some(t) = clock {
        time_buf = [
            b'0' + (t.hour / 10) % 10,
            b'0' + t.hour % 10,
            b':',
            b'0' + (t.minute / 10) % 10,
            b'0' + t.minute % 10,
            b':',
            b'0' + (t.second / 10) % 10,
            b'0' + t.second % 10,
        ];
        let yy = (t.year % 100) as u8;
        date_buf = [
            b'0' + (t.day / 10) % 10,
            b'0' + t.day % 10,
            b'.',
            b'0' + (t.month / 10) % 10,
            b'0' + t.month % 10,
            b'.',
            b'0' + (yy / 10) % 10,
            b'0' + yy % 10,
        ];
    }
    let time_str = core::str::from_utf8(&time_buf).unwrap_or("--:--:--");
    let date_str = core::str::from_utf8(&date_buf).unwrap_or("--.--.--");
    let clock_col = if clock.is_some() {
        COL_TEXT_PRIMARY
    } else {
        COL_TEXT_SUBTLE
    };
    let clock_text_x = clock_box.x + 25;
    canvas.draw_text(clock_text_x, clock_box.y + 2, time_str, clock_col, 1);
    canvas.draw_text(clock_text_x, clock_box.y + 18, date_str, COL_TEXT_SUBTLE, 1);
}

pub(super) fn draw_cursor<F: FnMut(i32, i32, Color)>(
    x: i32,
    y: i32,
    shape: CursorShape,
    mut set_pixel: F,
) {
    let black = Color::rgb(0, 0, 0);
    let white = Color::rgb(255, 255, 255);

    match shape {
        CursorShape::Arrow => {
            const ARROW: [&[u8; 12]; 19] = [
                b"X...........",
                b"XX..........",
                b"XOX.........",
                b"XOOX........",
                b"XOOOX.......",
                b"XOOOOX......",
                b"XOOOOOX.....",
                b"XOOOOOOX....",
                b"XOOOOOOOX...",
                b"XOOOOOOOOX..",
                b"XOOOOOOOOOX.",
                b"XOOOOOOXXXXX",
                b"XOOOXOOX....",
                b"XOOX.XOOX...",
                b"XOX..XOOX...",
                b"XX....XOOX..",
                b"X.....XOOX..",
                b".......XX...",
                b"............",
            ];
            for (dy, row) in ARROW.iter().enumerate() {
                for (dx, &pixel) in row.iter().enumerate() {
                    match pixel {
                        b'X' => set_pixel(x + dx as i32, y + dy as i32, black),
                        b'O' => set_pixel(x + dx as i32, y + dy as i32, white),
                        _ => {}
                    }
                }
            }
        }
        CursorShape::SizeWE => {
            const WE: [&[u8; 17]; 9] = [
                b"....X.......X....",
                b"...XX.......XX...",
                b"..XOX.......XOX..",
                b".XOOXXXXXXXXXOOX.",
                b"XOOOOOOOOOOOOOOOX",
                b".XOOXXXXXXXXXOOX.",
                b"..XOX.......XOX..",
                b"...XX.......XX...",
                b"....X.......X....",
            ];
            for (dy, row) in WE.iter().enumerate() {
                for (dx, &pixel) in row.iter().enumerate() {
                    match pixel {
                        b'X' => set_pixel(x - 8 + dx as i32, y - 4 + dy as i32, black),
                        b'O' => set_pixel(x - 8 + dx as i32, y - 4 + dy as i32, white),
                        _ => {}
                    }
                }
            }
        }
        CursorShape::SizeNS => {
            const NS: [&[u8; 9]; 17] = [
                b"....X....",
                b"...XOX...",
                b"..XOOOX..",
                b".XOOOOOX.",
                b"XOOXXXOOX",
                b".XX.X.XX.",
                b"....X....",
                b"....X....",
                b"....X....",
                b"....X....",
                b"....X....",
                b".XX.X.XX.",
                b"XOOXXXOOX",
                b".XOOOOOX.",
                b"..XOOOX..",
                b"...XOX...",
                b"....X....",
            ];
            for (dy, row) in NS.iter().enumerate() {
                for (dx, &pixel) in row.iter().enumerate() {
                    match pixel {
                        b'X' => set_pixel(x - 4 + dx as i32, y - 8 + dy as i32, black),
                        b'O' => set_pixel(x - 4 + dx as i32, y - 8 + dy as i32, white),
                        _ => {}
                    }
                }
            }
        }
        CursorShape::SizeNWSE => {
            const NWSE: [&[u8; 13]; 13] = [
                b"XXXXXX.......",
                b"XOOOOX.......",
                b"XOOOX........",
                b"XOOOX........",
                b"XOX.X........",
                b"XX...X.......",
                b"......X......",
                b".......X...XX",
                b"........X.XOX",
                b"........XOOOX",
                b"........XOOOX",
                b".......XOOOOX",
                b".......XXXXXX",
            ];
            for (dy, row) in NWSE.iter().enumerate() {
                for (dx, &pixel) in row.iter().enumerate() {
                    match pixel {
                        b'X' => set_pixel(x - 6 + dx as i32, y - 6 + dy as i32, black),
                        b'O' => set_pixel(x - 6 + dx as i32, y - 6 + dy as i32, white),
                        _ => {}
                    }
                }
            }
        }
        CursorShape::SizeNESW => {
            const NESW: [&[u8; 13]; 13] = [
                b".......XXXXXX",
                b".......XOOOOX",
                b"........XOOOX",
                b"........XOOOX",
                b"........X.XOX",
                b".......X...XX",
                b"......X......",
                b"XX...X.......",
                b"XOX.X........",
                b"XOOOX........",
                b"XOOOX........",
                b"XOOOOX.......",
                b"XXXXXX.......",
            ];
            for (dy, row) in NESW.iter().enumerate() {
                for (dx, &pixel) in row.iter().enumerate() {
                    match pixel {
                        b'X' => set_pixel(x - 6 + dx as i32, y - 6 + dy as i32, black),
                        b'O' => set_pixel(x - 6 + dx as i32, y - 6 + dy as i32, white),
                        _ => {}
                    }
                }
            }
        }
    }
}

pub(super) fn draw_cursor_canvas(canvas: &mut Canvas, x: i32, y: i32, shape: CursorShape) {
    // Мягкая тень под курсором: полупрозрачный сдвиг на 1 пиксель вправо
    // и на 2 вниз. Она рисуется только под непрозрачными пикселями курсора.
    draw_cursor(x, y, shape, |px, py, _| {
        canvas.blend_pixel(px + 1, py + 2, Color::rgb(0, 0, 0), 110);
    });
    draw_cursor(x, y, shape, |px, py, c| canvas.set_pixel(px, py, c));
}
