use super::*;

pub(super) fn draw_window_frame(
    canvas: &mut Canvas,
    win: Rect,
    title: &str,
    accent: Color,
    is_active: bool,
    hover_min: bool,
    hover_close: bool,
) {
    canvas.fill_rect_alpha(
        Rect::new(win.x + 4, win.y + 5, win.w, win.h),
        COL_SHADOW,
        if is_active { 115 } else { 75 },
    );
    canvas.fill_rect_alpha(
        Rect::new(win.x + 9, win.y + 11, win.w, win.h),
        COL_SHADOW,
        if is_active { 60 } else { 30 },
    );

    canvas.fill_rounded_rect(win, 6, COL_WIN_BODY);

    let title_bg = if is_active {
        COL_WIN_TITLE_ACTIVE
    } else {
        COL_WIN_TITLE_INACTIVE
    };
    let full_titlebar = Rect::new(win.x, win.y, win.w, TITLEBAR_HEIGHT);
    canvas.fill_rounded_rect(full_titlebar, 6, title_bg);
    canvas.fill_rect(
        Rect::new(win.x, win.y + TITLEBAR_HEIGHT - 6, win.w, 6),
        title_bg,
    );

    canvas.fill_rounded_rect(Rect::new(win.x + 12, win.y + 11, 10, 10), 5, accent);
    canvas.draw_text(
        win.x + 30,
        win.y + 8,
        title,
        if is_active { COL_TEXT_PRIMARY } else { COL_TEXT_SUBTLE },
        1,
    );

    let min_rect = Rect::new(win.x + win.w - WIN_CTRL_W * 2, win.y, WIN_CTRL_W, TITLEBAR_HEIGHT);
    let close_rect = Rect::new(win.x + win.w - WIN_CTRL_W, win.y, WIN_CTRL_W, TITLEBAR_HEIGHT);

    if hover_min {
        canvas.fill_rect(min_rect, COL_MIN_HOVER);
    }
    canvas.draw_text(min_rect.x + 12, min_rect.y + 8, "_", COL_TEXT_SUBTLE, 1);

    if hover_close {
        canvas.fill_rect(close_rect, COL_CLOSE_HOVER);
    }
    canvas.draw_text(
        close_rect.x + 12,
        close_rect.y + 8,
        "X",
        if hover_close { COL_TEXT_PRIMARY } else { COL_TEXT_SUBTLE },
        1,
    );

    canvas.fill_rect(
        Rect::new(win.x, win.y + TITLEBAR_HEIGHT, win.w, 1),
        COL_WIN_BORDER_INACTIVE,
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
}


pub(super) fn draw_taskbar_app_button(
    canvas: &mut Canvas,
    rect: Rect,
    label: &str,
    vis: WindowVisibility,
    is_active: bool,
    hovered: bool,
) {
    let btn_bg = match (vis, is_active, hovered) {
        (WindowVisibility::Open, true, _) => COL_BTN_ACTIVE,
        (_, _, true) => COL_BTN_HOVER,
        _ => COL_BTN_IDLE,
    };
    canvas.fill_rounded_rect(rect, 4, btn_bg);

    if vis != WindowVisibility::Closed {
        let ind_w = if is_active { 32 } else { 12 };
        let ind_x = rect.x + (rect.w - ind_w) / 2;
        let ind_y = rect.y + rect.h - 3;
        canvas.fill_rect(Rect::new(ind_x, ind_y, ind_w, 2), COL_TEXT_PRIMARY);
    }

    canvas.draw_text(rect.x + 12, rect.y + 7, label, COL_TEXT_PRIMARY, 1);
}


pub(super) fn draw_taskbar(
    canvas: &mut Canvas,
    layout: &StaticLayout,
    term_vis: WindowVisibility,
    res_vis: WindowVisibility,
    exp_vis: WindowVisibility,
    active_app: Option<AppId>,
    hover_term: bool,
    hover_res: bool,
    hover_exp: bool,
    hover_lang: bool,
    current_layout: Layout,
    seconds: u64,
) {
    canvas.fill_rect(layout.taskbar, COL_TASKBAR_BG);
    canvas.fill_rect(
        Rect::new(0, layout.taskbar.y, layout.taskbar.w, 1),
        COL_TASKBAR_BORDER,
    );

    draw_taskbar_app_button(
        canvas,
        layout.term_task_btn,
        ">_ Терминал",
        term_vis,
        active_app == Some(AppId::Terminal),
        hover_term,
    );

    draw_taskbar_app_button(
        canvas,
        layout.res_task_btn,
        "[] Ресурсы",
        res_vis,
        active_app == Some(AppId::Resources),
        hover_res,
    );

    draw_taskbar_app_button(
        canvas,
        layout.files_task_btn,
        "[] Файлы",
        exp_vis,
        active_app == Some(AppId::Files),
        hover_exp,
    );

    let lang_bg = if hover_lang {
        COL_BTN_HOVER
    } else {
        Color::rgb(28, 37, 48)
    };
    canvas.fill_rounded_rect(layout.lang_btn, 4, lang_bg);
    let lang_text = match current_layout {
        Layout::En => "EN",
        Layout::Ru => "RU",
    };
    let lang_color = match current_layout {
        Layout::En => COL_TEXT_SUBTLE,
        Layout::Ru => COL_ACCENT_TEAL,
    };
    canvas.draw_text(layout.lang_btn.x + 11, layout.lang_btn.y + 6, lang_text, lang_color, 1);

    let mut buf = [0u8; 5];
    let mins = (seconds / 60) % 100;
    let secs = seconds % 60;
    buf[0] = b'0' + (mins / 10) as u8;
    buf[1] = b'0' + (mins % 10) as u8;
    buf[2] = b':';
    buf[3] = b'0' + (secs / 10) as u8;
    buf[4] = b'0' + (secs % 10) as u8;

    if let Ok(time_str) = core::str::from_utf8(&buf) {
        canvas.fill_rounded_rect(layout.clock_box, 4, Color::rgb(28, 37, 48));
        canvas.draw_text(
            layout.clock_box.x + 12,
            layout.clock_box.y + 6,
            time_str,
            COL_TEXT_SUBTLE,
            1,
        );
    }
}


pub(super) fn draw_cursor(canvas: &mut Canvas, x: i32, y: i32, shape: CursorShape) {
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
                        b'X' => canvas.set_pixel(x + dx as i32, y + dy as i32, black),
                        b'O' => canvas.set_pixel(x + dx as i32, y + dy as i32, white),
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
                        b'X' => canvas.set_pixel(x - 8 + dx as i32, y - 4 + dy as i32, black),
                        b'O' => canvas.set_pixel(x - 8 + dx as i32, y - 4 + dy as i32, white),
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
                        b'X' => canvas.set_pixel(x - 4 + dx as i32, y - 8 + dy as i32, black),
                        b'O' => canvas.set_pixel(x - 4 + dx as i32, y - 8 + dy as i32, white),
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
                        b'X' => canvas.set_pixel(x - 6 + dx as i32, y - 6 + dy as i32, black),
                        b'O' => canvas.set_pixel(x - 6 + dx as i32, y - 6 + dy as i32, white),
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
                        b'X' => canvas.set_pixel(x - 6 + dx as i32, y - 6 + dy as i32, black),
                        b'O' => canvas.set_pixel(x - 6 + dx as i32, y - 6 + dy as i32, white),
                        _ => {}
                    }
                }
            }
        }
    }
}


