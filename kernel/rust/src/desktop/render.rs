//! Сборка и вывод кадра рабочего стола.

use crate::graphics::{self, Color, Rect};
use crate::keyboard;
use crate::{editor, explorer, rtc, sysmon, terminal, timer};

use super::chrome::*;
use super::icons::*;
use super::layout::*;
use super::state::*;
use super::widgets::*;
use super::window::*;

pub fn render(
    mx: i32,
    my: i32,
    left_btn: bool,
    wheel_delta: i32,
    mouse_changed: bool,
    mut ui_dirty: bool,
) {
    let ticks = timer::get_ticks();
    let now_sec = ticks / 100;
    let blink_on = (ticks / 50).is_multiple_of(2);

    let mut state = DESKTOP.lock();
    let dt = ticks.saturating_sub(state.last_tick).clamp(1, 10) as i32;
    state.last_tick = ticks;

    if state.term.tick_animation(dt) {
        ui_dirty = true;
    }
    if state.res.tick_animation(dt) {
        ui_dirty = true;
    }
    if state.files.tick_animation(dt) {
        ui_dirty = true;
    }
    if state.edit.tick_animation(dt) {
        ui_dirty = true;
    }

    if editor::take_open_request() {
        state.edit.start_open();
        state.bring_to_front(AppId::Editor);
        ui_dirty = true;
    }

    let just_pressed = left_btn && !state.prev_left_btn;
    let just_released = !left_btn && state.prev_left_btn;
    state.prev_left_btn = left_btn;

    let layout = StaticLayout::compute(state.width, state.height);
    let screen_w = state.width;
    let screen_h = state.height;
    let taskbar_y = layout.taskbar.y;

    let hover_term_task = layout.term_task_btn.contains(mx, my);
    let hover_files_task = layout.files_task_btn.contains(mx, my);

    let hover_res_task = layout.res_task_btn.contains(mx, my);
    let hover_edit_task = layout.editor_task_btn.contains(mx, my);
    let hover_lang = layout.lang_btn.contains(mx, my);

    // Всплеск (ripple) при клике мыши.
    if just_pressed {
        for r in state.ripples.iter_mut() {
            if !r.active {
                r.x = mx;
                r.y = my;
                r.age = 0;
                r.active = true;
                break;
            }
        }
    }
    for r in state.ripples.iter_mut() {
        if r.active {
            r.age = (r.age + dt * 35).min(1000);
            if r.age >= 1000 {
                r.active = false;
            }
            ui_dirty = true;
        }
    }

    // Плавающий индикатор активного приложения на панели задач.
    let active_btn_rect = match state.active_app {
        Some(AppId::Terminal) => Some(layout.term_task_btn),
        Some(AppId::Files) => Some(layout.files_task_btn),
        Some(AppId::Resources) => Some(layout.res_task_btn),
        Some(AppId::Editor) => Some(layout.editor_task_btn),
        None => None,
    };
    if let Some(r) = active_btn_rect {
        state.task_indicator_target = r.x + r.w / 2;
        if !state.task_indicator_ready {
            state.task_indicator_x = state.task_indicator_target;
            state.task_indicator_ready = true;
        }
    }
    if state.task_indicator_ready {
        let dx = state.task_indicator_target - state.task_indicator_x;
        if dx != 0 {
            let step = (dx * 22 / 100).clamp(-6, 6);
            let step = if step == 0 {
                if dx > 0 {
                    1
                } else {
                    -1
                }
            } else {
                step
            };
            state.task_indicator_x += step;
            if (state.task_indicator_target - state.task_indicator_x).abs() <= 1 {
                state.task_indicator_x = state.task_indicator_target;
            }
            ui_dirty = true;
        }
    }

    if just_pressed && hover_lang {
        keyboard::toggle_layout();
        ui_dirty = true;
    }

    // Переключение приложений с панели задач
    let taskbar_clicks = [
        (hover_term_task, AppId::Terminal),
        (hover_files_task, AppId::Files),
        (hover_res_task, AppId::Resources),
        (hover_edit_task, AppId::Editor),
    ];
    for (hovered, app) in taskbar_clicks {
        if just_pressed && hovered {
            let is_top_open = state.window(app).visibility == WindowVisibility::Open
                && state.window(app).anim_mode != AnimMode::Minimizing
                && state.active_app == Some(app);
            if is_top_open {
                state.window_mut(app).start_minimize();
                state.update_top_active();
            } else {
                state.window_mut(app).start_open();
                state.bring_to_front(app);
            }
            ui_dirty = true;
        }
    }

    // Обработка окон от верхнего к нижнему
    let top_to_bottom = [
        state.z_order[3],
        state.z_order[2],
        state.z_order[1],
        state.z_order[0],
    ];
    let mut press_consumed = layout.taskbar.contains(mx, my);
    let mut explorer_click_pending = false;
    let mut editor_click_pending = false;
    let mut term_click_pending = false;

    for app in top_to_bottom {
        let is_client = app == AppId::Files || app == AppId::Editor;
        let is_terminal = app == AppId::Terminal;
        let (changed, consumed, fwd_click, save_req) = process_window_mouse(
            state.window_mut(app),
            is_client,
            is_terminal,
            mx,
            my,
            left_btn,
            just_pressed && !press_consumed,
            just_released,
            screen_w,
            taskbar_y,
            ticks,
        );
        if changed {
            ui_dirty = true;
        }
        if fwd_click {
            if app == AppId::Editor {
                editor_click_pending = true;
            } else if app == AppId::Terminal {
                term_click_pending = true;
            } else {
                explorer_click_pending = true;
            }
        }
        if save_req {
            state.layout_save_pending = true;
        }
        if consumed {
            press_consumed = true;
            let stays_open = state.window(app).visibility == WindowVisibility::Open
                && state.window(app).anim_mode == AnimMode::None;
            if stays_open {
                state.bring_to_front(app);
            } else {
                state.update_top_active();
            }
        }
    }

    // Обработка иконок рабочего стола с привязкой к сетке
    let mut occupied = [(0i32, 0i32); ICON_COUNT];
    for (i, icon) in state.icons.iter().enumerate() {
        occupied[i] = (icon.grid_col, icon.grid_row);
    }

    let mut opened_app: Option<AppId> = None;
    let mut selected_icon_idx: Option<usize> = None;

    for i in 0..ICON_COUNT {
        let icon = &mut state.icons[i];
        if just_pressed && !press_consumed && icon.bounds.contains(mx, my) {
            press_consumed = true;
            icon.pressing = true;
            icon.dragging = false;
            icon.snap_anim = 0;
            icon.press_start_x = mx;
            icon.press_start_y = my;
            icon.drag_offset_x = mx - icon.bounds.x;
            icon.drag_offset_y = my - icon.bounds.y;
            selected_icon_idx = Some(i);
            ui_dirty = true;
        }

        if icon.pressing && left_btn {
            let dx = (mx - icon.press_start_x).abs();
            let dy = (my - icon.press_start_y).abs();
            if !icon.dragging && (dx >= DRAG_THRESHOLD_PX || dy >= DRAG_THRESHOLD_PX) {
                icon.dragging = true;
                icon.last_click_tick = 0;
            }
            if icon.dragging {
                let max_x = (screen_w - icon.bounds.w).max(0);
                let max_y = (taskbar_y - icon.bounds.h).max(0);
                let nx = (mx - icon.drag_offset_x).clamp(0, max_x);
                let ny = (my - icon.drag_offset_y).clamp(0, max_y);
                if nx != icon.bounds.x || ny != icon.bounds.y {
                    icon.bounds.x = nx;
                    icon.bounds.y = ny;
                    ui_dirty = true;
                }
            }
        }

        if just_released && icon.pressing {
            if icon.dragging {
                let (tc, tr) = snap_to_grid(icon.bounds.x, icon.bounds.y, screen_w, taskbar_y);
                let cell_busy = occupied
                    .iter()
                    .enumerate()
                    .any(|(j, &(oc, or))| j != i && oc == tc && or == tr);
                if !cell_busy {
                    icon.grid_col = tc;
                    icon.grid_row = tr;
                }
                let target = grid_cell_rect(icon.grid_col, icon.grid_row);
                if target.x != icon.bounds.x || target.y != icon.bounds.y {
                    icon.snap_from = icon.bounds;
                    icon.snap_to = target;
                    icon.snap_anim = 1;
                } else {
                    icon.bounds = target;
                }
                icon.dragging = false;
                ui_dirty = true;
            } else if icon.bounds.contains(mx, my) {
                if icon.last_click_tick > 0
                    && ticks.saturating_sub(icon.last_click_tick) <= DOUBLE_CLICK_TICKS
                {
                    opened_app = Some(icon.app);
                    icon.last_click_tick = 0;
                } else {
                    icon.last_click_tick = ticks;
                }
            }
            icon.pressing = false;
        }
    }

    if let Some(sel_i) = selected_icon_idx {
        for i in 0..ICON_COUNT {
            state.icons[i].selected = i == sel_i;
        }
    } else if just_pressed && !press_consumed {
        for i in 0..ICON_COUNT {
            if state.icons[i].selected {
                state.icons[i].selected = false;
                ui_dirty = true;
            }
        }
    }

    if let Some(app) = opened_app {
        state.window_mut(app).start_open();
        state.bring_to_front(app);
        ui_dirty = true;
    }

    // Плавное притягивание иконки к ячейке после перетаскивания
    for i in 0..ICON_COUNT {
        let icon = &mut state.icons[i];
        if icon.snap_anim > 0 {
            let speed = (dt * 90).max(55);
            icon.snap_anim = (icon.snap_anim + speed).min(1000);
            if icon.snap_anim >= 1000 {
                icon.bounds = icon.snap_to;
                icon.snap_anim = 0;
            } else {
                let t = ease_out_cubic(icon.snap_anim);
                icon.bounds = interpolate_rect(icon.snap_from, icon.snap_to, t);
            }
            ui_dirty = true;
        }
    }

    for i in 0..ICON_COUNT {
        let hov = state.icons[i].bounds.contains(mx, my);
        let target = if state.icons[i].dragging {
            70
        } else if state.icons[i].selected {
            56
        } else if hov {
            38
        } else {
            0
        };
        let next_a = step_alpha(state.icons[i].hover_alpha, target, dt);
        if next_a != state.icons[i].hover_alpha {
            state.icons[i].hover_alpha = next_a;
            ui_dirty = true;
        }
    }

    // Форма курсора мыши
    let cursor_shape = if state.term.resize_edge != ResizeEdge::None {
        CursorShape::from(state.term.resize_edge)
    } else if state.res.resize_edge != ResizeEdge::None {
        CursorShape::from(state.res.resize_edge)
    } else if state.files.resize_edge != ResizeEdge::None {
        CursorShape::from(state.files.resize_edge)
    } else if state.edit.resize_edge != ResizeEdge::None {
        CursorShape::from(state.edit.resize_edge)
    } else {
        let mut hovered_edge = ResizeEdge::None;
        for app in top_to_bottom {
            let w = state.window(app);
            let e = w.hit_test_resize(mx, my);
            if e != ResizeEdge::None {
                hovered_edge = e;
                break;
            }
            if w.visibility == WindowVisibility::Open && w.bounds.contains(mx, my) {
                break;
            }
        }
        CursorShape::from(hovered_edge)
    };

    let cursor_shape_id = match cursor_shape {
        CursorShape::Arrow => 0,
        CursorShape::SizeWE => 1,
        CursorShape::SizeNS => 2,
        CursorShape::SizeNWSE => 3,
        CursorShape::SizeNESW => 4,
    };

    // Скроллинг колёсиком мыши в верхнем окне под курсором
    let mut term_scroll = 0i32;
    let mut res_scroll = 0i32;
    let mut files_scroll = 0i32;
    let mut edit_scroll = 0i32;
    if wheel_delta != 0 {
        for app in top_to_bottom {
            let w = state.window(app);
            if w.visibility == WindowVisibility::Open && w.bounds.contains(mx, my) {
                match app {
                    AppId::Terminal => term_scroll = wheel_delta * 3,
                    AppId::Resources => res_scroll = wheel_delta,
                    AppId::Files => files_scroll = wheel_delta,
                    AppId::Editor => edit_scroll = wheel_delta,
                }
                ui_dirty = true;
                break;
            }
        }
    }

    let actual_layout = keyboard::get_layout();
    let term_open = state.term.visibility == WindowVisibility::Open;
    let res_open = state.res.visibility == WindowVisibility::Open;
    let files_open = state.files.visibility == WindowVisibility::Open;
    let edit_open = state.edit.visibility == WindowVisibility::Open;
    let sysmon_anim = res_open && sysmon::has_active_animation();
    let pulse_phase = (ticks / 5) != (ticks.saturating_sub(dt as u64) / 5);

    // Плавные переходы фокуса окна и кнопок заголовка
    {
        let t = if term_open && state.active_app == Some(AppId::Terminal) {
            255
        } else {
            0
        };
        let mut ch = tick_fade(&mut state.term.focus_alpha, t, dt);
        let t = if term_open && state.term.min_btn().contains(mx, my) {
            255
        } else {
            0
        };
        ch |= tick_fade(&mut state.term.min_hover_alpha, t, dt);
        let t = if term_open && state.term.max_btn().contains(mx, my) {
            255
        } else {
            0
        };
        ch |= tick_fade(&mut state.term.max_hover_alpha, t, dt);
        let t = if term_open && state.term.close_btn().contains(mx, my) {
            255
        } else {
            0
        };
        ch |= tick_fade(&mut state.term.close_hover_alpha, t, dt);

        let t = if res_open && state.active_app == Some(AppId::Resources) {
            255
        } else {
            0
        };
        let mut cr = tick_fade(&mut state.res.focus_alpha, t, dt);
        let t = if res_open && state.res.min_btn().contains(mx, my) {
            255
        } else {
            0
        };
        cr |= tick_fade(&mut state.res.min_hover_alpha, t, dt);
        let t = if res_open && state.res.max_btn().contains(mx, my) {
            255
        } else {
            0
        };
        cr |= tick_fade(&mut state.res.max_hover_alpha, t, dt);
        let t = if res_open && state.res.close_btn().contains(mx, my) {
            255
        } else {
            0
        };
        cr |= tick_fade(&mut state.res.close_hover_alpha, t, dt);

        let t = if files_open && state.active_app == Some(AppId::Files) {
            255
        } else {
            0
        };
        let mut cf = tick_fade(&mut state.files.focus_alpha, t, dt);
        let t = if files_open && state.files.min_btn().contains(mx, my) {
            255
        } else {
            0
        };
        cf |= tick_fade(&mut state.files.min_hover_alpha, t, dt);
        let t = if files_open && state.files.max_btn().contains(mx, my) {
            255
        } else {
            0
        };
        cf |= tick_fade(&mut state.files.max_hover_alpha, t, dt);
        let t = if files_open && state.files.close_btn().contains(mx, my) {
            255
        } else {
            0
        };
        cf |= tick_fade(&mut state.files.close_hover_alpha, t, dt);

        let t = if edit_open && state.active_app == Some(AppId::Editor) {
            255
        } else {
            0
        };
        let mut ce = tick_fade(&mut state.edit.focus_alpha, t, dt);
        let t = if edit_open && state.edit.min_btn().contains(mx, my) {
            255
        } else {
            0
        };
        ce |= tick_fade(&mut state.edit.min_hover_alpha, t, dt);
        let t = if edit_open && state.edit.max_btn().contains(mx, my) {
            255
        } else {
            0
        };
        ce |= tick_fade(&mut state.edit.max_hover_alpha, t, dt);
        let t = if edit_open && state.edit.close_btn().contains(mx, my) {
            255
        } else {
            0
        };
        ce |= tick_fade(&mut state.edit.close_hover_alpha, t, dt);

        if ch || cr || cf || ce {
            ui_dirty = true;
        }
    }

    // Плавное подсвечивание кнопок панели задач
    {
        let hov = [
            hover_term_task,
            hover_res_task,
            hover_files_task,
            hover_edit_task,
        ];
        for (i, is_hover) in hov.iter().enumerate() {
            let t = if *is_hover { 255 } else { 0 };
            if tick_fade(&mut state.task_hover[i], t, dt) {
                ui_dirty = true;
            }
        }
        let t = if hover_lang { 255 } else { 0 };
        if tick_fade(&mut state.lang_hover, t, dt) {
            ui_dirty = true;
        }
    }

    let scene_dirty = ui_dirty
        || sysmon_anim
        || pulse_phase
        || (now_sec != state.last_rendered_sec)
        || (actual_layout != state.last_layout)
        || (term_open && blink_on != state.last_blink_phase)
        || (files_open && blink_on != state.last_blink_phase)
        || (edit_open && blink_on != state.last_blink_phase);

    // Быстрый путь: курсор сдвинулся, но сцена не изменилась — перерисовываем
    // только область курсора, без полного кадра.
    let cursor_moved = mouse_changed
        || !state.cursor_valid
        || state.cursor_prev_x != mx
        || state.cursor_prev_y != my
        || state.cursor_prev_shape != cursor_shape_id;
    if !scene_dirty && !cursor_moved {
        return;
    }
    if !scene_dirty && cursor_moved {
        // Восстанавливаем старую область курсора из кэша и рисуем курсор заново.
        let old_x = state.cursor_prev_x;
        let old_y = state.cursor_prev_y;
        let old_valid = state.cursor_valid;
        state.cursor_prev_x = mx;
        state.cursor_prev_y = my;
        state.cursor_prev_shape = cursor_shape_id;
        state.cursor_valid = true;
        drop(state);
        let cursor_rect = Rect::new(mx - 8, my - 8, 24, 32);
        let old_rect = if old_valid {
            Rect::new(old_x - 8, old_y - 8, 24, 32)
        } else {
            cursor_rect
        };
        graphics::update_cursor(old_rect, cursor_rect, |canvas| {
            draw_cursor_canvas(canvas, mx, my, cursor_shape);
        });
        return;
    }

    // Запоминаем старую позицию курсора: после полной отрисовки сцены
    // её нужно стереть из видеопамяти, даже если сцена изменилась.
    let old_cursor_x = state.cursor_prev_x;
    let old_cursor_y = state.cursor_prev_y;
    let old_cursor_valid = state.cursor_valid;
    state.last_rendered_sec = now_sec;
    state.last_blink_phase = blink_on;
    state.last_layout = actual_layout;
    state.cursor_prev_x = mx;
    state.cursor_prev_y = my;
    state.cursor_prev_shape = cursor_shape_id;
    state.cursor_valid = true;

    let z_order = state.z_order;
    let active_app = state.active_app;
    let ripples = state.ripples;
    let task_indicator_x = state.task_indicator_x;
    let has_active_task = state.active_app.is_some();

    let term_anim_mode = state.term.anim_mode;
    let res_anim_mode = state.res.anim_mode;
    let files_anim_mode = state.files.anim_mode;
    let edit_anim_mode = state.edit.anim_mode;
    let icons_snap = [
        (
            state.icons[0].app,
            state.icons[0].bounds,
            state.icons[0].hover_alpha,
            state.icons[0].selected,
            state.icons[0].dragging,
        ),
        (
            state.icons[1].app,
            state.icons[1].bounds,
            state.icons[1].hover_alpha,
            state.icons[1].selected,
            state.icons[1].dragging,
        ),
        (
            state.icons[2].app,
            state.icons[2].bounds,
            state.icons[2].hover_alpha,
            state.icons[2].selected,
            state.icons[2].dragging,
        ),
        (
            state.icons[3].app,
            state.icons[3].bounds,
            state.icons[3].hover_alpha,
            state.icons[3].selected,
            state.icons[3].dragging,
        ),
    ];

    let term_vis = state.term.visibility;
    let term_anim = state.term.anim_permille;
    let term_bounds = state.term.bounds;
    let term_focus = state.term.focus_alpha;
    let term_min_hov = state.term.min_hover_alpha;
    let term_max_hov = state.term.max_hover_alpha;
    let term_close_hov = state.term.close_hover_alpha;
    let term_client = state.term.client_area();

    let res_vis = state.res.visibility;
    let res_anim = state.res.anim_permille;
    let res_bounds = state.res.bounds;
    let res_focus = state.res.focus_alpha;
    let res_min_hov = state.res.min_hover_alpha;
    let res_max_hov = state.res.max_hover_alpha;
    let res_close_hov = state.res.close_hover_alpha;
    let res_client = state.res.client_area();

    let files_vis = state.files.visibility;
    let files_anim = state.files.anim_permille;
    let files_bounds = state.files.bounds;
    let files_focus = state.files.focus_alpha;
    let files_min_hov = state.files.min_hover_alpha;
    let files_max_hov = state.files.max_hover_alpha;
    let files_close_hov = state.files.close_hover_alpha;
    let files_client = state.files.client_area();

    let edit_vis = state.edit.visibility;
    let edit_anim = state.edit.anim_permille;
    let edit_bounds = state.edit.bounds;
    let edit_focus = state.edit.focus_alpha;
    let edit_min_hov = state.edit.min_hover_alpha;
    let edit_max_hov = state.edit.max_hover_alpha;
    let edit_close_hov = state.edit.close_hover_alpha;
    let edit_client = state.edit.client_area();

    let task_hover = state.task_hover;
    let task_lang_hover = state.lang_hover;

    if state.layout_save_pending {
        save_layout(&state);
        state.layout_save_pending = false;
    }

    drop(state);

    if explorer_click_pending {
        explorer::handle_click(mx, my);
    }
    if editor_click_pending {
        editor::handle_click(mx, my);
    }
    if term_click_pending {
        terminal::handle_click(mx, my);
    }
    if term_scroll != 0 {
        terminal::scroll_by(term_scroll);
    }
    if res_scroll != 0 {
        sysmon::scroll_by(res_scroll);
    }
    if files_scroll != 0 {
        explorer::scroll_at(mx, my, files_scroll);
    }
    if edit_scroll != 0 {
        editor::scroll_at(mx, my, edit_scroll);
    }

    let clock = rtc::read_time();

    graphics::render_frame(|canvas| {
        let desktop_area = Rect::new(0, 0, screen_w, screen_h - TASKBAR_HEIGHT);
        canvas.fill_gradient_v3(desktop_area, COL_BG_TOP, COL_BG_MID, COL_BG_BOTTOM);
        // Крупные мягкие свечения для современного фона.
        canvas.fill_glow(
            screen_w / 3,
            screen_h / 3,
            220,
            Color::rgb(40, 120, 200),
            40,
        );
        canvas.fill_glow(
            (screen_w * 2) / 3,
            (screen_h * 2) / 3,
            260,
            Color::rgb(20, 180, 160),
            34,
        );
        draw_ambient(canvas, desktop_area, ticks);
        draw_subtle_grid(canvas, desktop_area);
        draw_system_widget(canvas, layout.status_card, actual_layout, ticks);

        // Предпросмотр ячейки сетки при перетаскивании иконки
        for (idx, (_, ibounds, _, _, dragging)) in icons_snap.iter().enumerate() {
            if *dragging {
                let (sc, sr) = snap_to_grid(ibounds.x, ibounds.y, screen_w, taskbar_y);
                let target_cell = grid_cell_rect(sc, sr);
                let busy = occupied
                    .iter()
                    .enumerate()
                    .any(|(j, &(oc, or))| j != idx && oc == sc && or == sr);
                let pcol = if !busy {
                    Color::rgb(255, 255, 255)
                } else {
                    Color::rgb(231, 76, 60)
                };
                canvas.fill_rect_alpha(target_cell, pcol, 26);
                canvas.draw_rect_outline_alpha(target_cell, 1, pcol, 150);
            }
        }

        // Отрисовка неперетаскиваемых иконок, затем перетаскиваемой поверх
        for &(app, ibounds, alpha, sel, dragging) in &icons_snap {
            if !dragging {
                // При наведении иконка плавно приподнимается
                let lift = (alpha as i32 * 4) / 70;
                let lifted = Rect::new(ibounds.x, ibounds.y - lift, ibounds.w, ibounds.h);
                draw_desktop_icon_by_app(canvas, app, lifted, alpha, sel);
            }
        }
        for &(app, ibounds, alpha, sel, dragging) in &icons_snap {
            if dragging {
                draw_desktop_icon_by_app(canvas, app, ibounds, alpha, sel);
            }
        }

        // Отрисовка окон от нижнего к верхнему
        for app in z_order {
            match app {
                AppId::Terminal if term_vis == WindowVisibility::Open => {
                    let is_active = active_app == Some(AppId::Terminal);
                    if term_anim >= 1000 {
                        draw_window_frame(
                            canvas,
                            term_bounds,
                            "Терминал — LutumOS",
                            COL_ACCENT_TEAL,
                            term_focus,
                            term_min_hov,
                            term_max_hov,
                            term_close_hov,
                        );
                        canvas.set_clip(term_client.inset(1, 1));
                        terminal::draw_into(canvas, term_client, mx, my, blink_on && is_active);
                        canvas.reset_clip();
                    } else {
                        draw_animated_window_ghost(
                            canvas,
                            layout.term_task_btn,
                            term_bounds,
                            term_anim,
                            COL_ACCENT_TEAL,
                            term_anim_mode == AnimMode::Opening,
                        );
                    }
                }
                AppId::Files if files_vis == WindowVisibility::Open => {
                    let is_active = active_app == Some(AppId::Files);
                    if files_anim >= 1000 {
                        draw_window_frame(
                            canvas,
                            files_bounds,
                            "Файлы — Проводник LutumOS",
                            COL_ACCENT_GOLD,
                            files_focus,
                            files_min_hov,
                            files_max_hov,
                            files_close_hov,
                        );
                        explorer::draw_into(canvas, files_client, mx, my, blink_on && is_active);
                    } else {
                        draw_animated_window_ghost(
                            canvas,
                            layout.files_task_btn,
                            files_bounds,
                            files_anim,
                            COL_ACCENT_GOLD,
                            files_anim_mode == AnimMode::Opening,
                        );
                    }
                }
                AppId::Editor if edit_vis == WindowVisibility::Open => {
                    let is_active = active_app == Some(AppId::Editor);
                    if edit_anim >= 1000 {
                        draw_window_frame(
                            canvas,
                            edit_bounds,
                            "Блокнот — LutumOS",
                            COL_ACCENT_VIOLET,
                            edit_focus,
                            edit_min_hov,
                            edit_max_hov,
                            edit_close_hov,
                        );
                        editor::draw_into(canvas, edit_client, mx, my, blink_on && is_active);
                    } else {
                        draw_animated_window_ghost(
                            canvas,
                            layout.editor_task_btn,
                            edit_bounds,
                            edit_anim,
                            COL_ACCENT_VIOLET,
                            edit_anim_mode == AnimMode::Opening,
                        );
                    }
                }
                AppId::Resources if res_vis == WindowVisibility::Open => {
                    if res_anim >= 1000 {
                        draw_window_frame(
                            canvas,
                            res_bounds,
                            "Ресурсы системы — LutumOS",
                            COL_ACCENT_BLUE,
                            res_focus,
                            res_min_hov,
                            res_max_hov,
                            res_close_hov,
                        );
                        sysmon::draw_into(canvas, res_client);
                    } else {
                        draw_animated_window_ghost(
                            canvas,
                            layout.res_task_btn,
                            res_bounds,
                            res_anim,
                            COL_ACCENT_BLUE,
                            res_anim_mode == AnimMode::Opening,
                        );
                    }
                }
                _ => {}
            }
        }

        draw_taskbar(
            canvas,
            &layout,
            term_vis,
            res_vis,
            files_vis,
            edit_vis,
            active_app,
            task_hover[0],
            task_hover[1],
            task_hover[2],
            task_hover[3],
            task_lang_hover,
            actual_layout,
            clock,
            task_indicator_x,
            has_active_task,
        );

        // Всплески кликов (ripple).
        for r in &ripples {
            if !r.active {
                continue;
            }
            let radius = 6 + (r.age * 46) / 1000;
            let alpha = ((1000 - r.age) * 180 / 1000) as u8;
            canvas.draw_circle_outline(r.x, r.y, radius, Color::rgb(180, 240, 230), alpha);
            canvas.draw_circle_outline(
                r.x,
                r.y,
                (radius * 2) / 3,
                Color::rgb(255, 255, 255),
                (alpha / 2).max(20),
            );
            canvas.fill_glow(
                r.x,
                r.y,
                radius / 3 + 2,
                Color::rgb(200, 255, 240),
                (alpha / 4).max(8),
            );
        }
    });

    // Курсор рисуется после кэширования сцены: кэш остаётся без курсора,
    // поэтому его можно быстро перерисовать на новом месте. Старую область
    // тоже восстанавливаем из кэша, чтобы не оставлять след в видеопамяти.
    let cursor_rect = Rect::new(mx - 8, my - 8, 24, 32);
    let old_cursor_rect = if old_cursor_valid {
        Rect::new(old_cursor_x - 8, old_cursor_y - 8, 24, 32)
    } else {
        cursor_rect
    };
    graphics::update_cursor(old_cursor_rect, cursor_rect, |canvas| {
        draw_cursor_canvas(canvas, mx, my, cursor_shape);
    });
}
