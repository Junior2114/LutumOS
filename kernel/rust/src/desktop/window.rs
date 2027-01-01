//! Обработка мыши над окнами: перетаскивание, размер, кнопки.

use crate::graphics::Rect;

use super::state::*;

fn apply_resize(win: &mut AppWindow, mx: i32, my: i32, screen_w: i32, taskbar_y: i32) -> bool {
    let dx = mx - win.resize_start_mx;
    let dy = my - win.resize_start_my;
    let sb = win.resize_start_bounds;

    let mut left = sb.x;
    let mut right = sb.x + sb.w;
    let mut top = sb.y;
    let mut bottom = sb.y + sb.h;

    match win.resize_edge {
        ResizeEdge::Left | ResizeEdge::TopLeft | ResizeEdge::BottomLeft => {
            left = (sb.x + dx).clamp(0, right - MIN_WIN_W);
        }
        ResizeEdge::Right | ResizeEdge::TopRight | ResizeEdge::BottomRight => {
            right = (sb.x + sb.w + dx).clamp(left + MIN_WIN_W, screen_w);
        }
        _ => {}
    }

    match win.resize_edge {
        ResizeEdge::Top | ResizeEdge::TopLeft | ResizeEdge::TopRight => {
            top = (sb.y + dy).clamp(0, bottom - MIN_WIN_H);
        }
        ResizeEdge::Bottom | ResizeEdge::BottomLeft | ResizeEdge::BottomRight => {
            bottom = (sb.y + sb.h + dy).clamp(top + MIN_WIN_H, taskbar_y);
        }
        _ => {}
    }

    let next = Rect::new(left, top, right - left, bottom - top);
    if next != win.bounds {
        win.bounds = next;
        true
    } else {
        false
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn process_window_mouse(
    win: &mut AppWindow,
    is_files_app: bool,
    is_terminal_app: bool,
    mx: i32,
    my: i32,
    left_btn: bool,
    just_pressed: bool,
    just_released: bool,
    screen_w: i32,
    taskbar_y: i32,
    now_tick: u64,
) -> (bool, bool, bool, bool) {
    if win.visibility != WindowVisibility::Open || win.is_animating() {
        return (false, false, false, false);
    }

    let mut changed = false;
    let mut consumed_press = false;
    let mut forward_client_click = false;
    let mut save_needed = false;

    let edge = win.hit_test_resize(mx, my);

    if just_pressed && (edge != ResizeEdge::None || win.bounds.contains(mx, my)) {
        consumed_press = true;
        if win.close_btn().contains(mx, my) {
            win.start_close();
            changed = true;
        } else if win.min_btn().contains(mx, my) {
            win.start_minimize();
            changed = true;
        } else if win.max_btn().contains(mx, my) {
            if win.maximized {
                win.bounds = win.restore_bounds;
                win.maximized = false;
            } else {
                win.restore_bounds = win.bounds;
                win.bounds = Rect::new(0, 0, screen_w, taskbar_y);
                win.maximized = true;
            }
            win.resize_start_bounds = win.bounds;
            changed = true;
            save_needed = true;
        } else if edge != ResizeEdge::None {
            win.resize_edge = edge;
            win.resize_start_mx = mx;
            win.resize_start_my = my;
            win.resize_start_bounds = win.bounds;
            changed = true;
        } else if win.titlebar_drag_area().contains(mx, my) {
            // Двойной клик по заголовку разворачивает или восстанавливает окно.
            let double_click = now_tick.saturating_sub(win.last_title_click) <= DOUBLE_CLICK_TICKS;
            win.last_title_click = now_tick;
            if double_click {
                if win.maximized {
                    win.bounds = win.restore_bounds;
                    win.maximized = false;
                } else {
                    win.restore_bounds = win.bounds;
                    win.bounds = Rect::new(0, 0, screen_w, taskbar_y);
                    win.maximized = true;
                }
                win.resize_start_bounds = win.bounds;
                win.dragging = false;
                changed = true;
                save_needed = true;
            } else if !win.maximized {
                win.dragging = true;
                win.drag_offset_x = mx - win.bounds.x;
                win.drag_offset_y = my - win.bounds.y;
                changed = true;
            }
        } else if (is_files_app || is_terminal_app) && win.client_area().contains(mx, my) {
            forward_client_click = true;
            changed = true;
        }
    }

    if just_released {
        if win.dragging {
            win.dragging = false;
            changed = true;
            save_needed = true;
        }
        if win.resize_edge != ResizeEdge::None {
            win.resize_edge = ResizeEdge::None;
            changed = true;
            save_needed = true;
        }
    }

    if win.resize_edge != ResizeEdge::None && left_btn {
        if apply_resize(win, mx, my, screen_w, taskbar_y) {
            changed = true;
        }
    } else if win.dragging && left_btn {
        let max_x = (screen_w - win.bounds.w).max(0);
        let max_y = (taskbar_y - win.bounds.h).max(0);
        let nx = (mx - win.drag_offset_x).clamp(0, max_x);
        let ny = (my - win.drag_offset_y).clamp(0, max_y);
        if nx != win.bounds.x || ny != win.bounds.y {
            win.bounds.x = nx;
            win.bounds.y = ny;
            changed = true;
        }
    }

    (changed, consumed_press, forward_client_click, save_needed)
}
