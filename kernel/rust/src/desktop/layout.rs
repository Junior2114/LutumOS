//! Раскладка рабочего стола, сохранение позиций окон и анимации.

use crate::graphics::Rect;
use crate::lutumfs;
use crate::timer;

use super::render::render;
use super::state::*;
use super::widgets::push_num;

pub(super) fn ease_out_cubic(t: i32) -> i32 {
    let t = t.clamp(0, 1000) as i64;
    let inv = 1000 - t;
    let eased = 1000 - (inv * inv * inv) / 1_000_000;
    eased as i32
}

pub(super) fn ease_out_back(t: i32) -> i32 {
    let t = (t.clamp(0, 1000) as f32) / 1000.0;
    let c1 = 1.70158_f32;
    let c3 = c1 + 1.0;
    let u = t - 1.0;
    let v = 1.0 + c3 * u * u * u + c1 * u * u;
    (v * 1000.0) as i32
}

pub(super) fn push_i32(s: &mut alloc::string::String, n: i32) {
    if n < 0 {
        s.push('-');
        let mut v = (-(n as i64)) as u64;
        // reuse push_num logic
        if v == 0 {
            s.push('0');
            return;
        }
        let mut buf = [0u8; 12];
        let mut i = 0;
        while v > 0 {
            buf[i] = b'0' + (v % 10) as u8;
            i += 1;
            v /= 10;
        }
        while i > 0 {
            i -= 1;
            s.push(buf[i] as char);
        }
    } else {
        push_num(s, n as u64);
    }
}

pub(super) fn save_layout(state: &DesktopState) {
    let mut buf = alloc::string::String::new();
    let wins: [(AppId, &AppWindow); 4] = [
        (AppId::Terminal, &state.term),
        (AppId::Resources, &state.res),
        (AppId::Files, &state.files),
        (AppId::Editor, &state.edit),
    ];
    for (app, w) in wins {
        let name = match app {
            AppId::Terminal => "term",
            AppId::Resources => "res",
            AppId::Files => "files",
            AppId::Editor => "edit",
        };
        buf.push_str(name);
        buf.push(' ');
        push_i32(&mut buf, w.bounds.x);
        buf.push(' ');
        push_i32(&mut buf, w.bounds.y);
        buf.push(' ');
        push_i32(&mut buf, w.bounds.w);
        buf.push(' ');
        push_i32(&mut buf, w.bounds.h);
        buf.push(' ');
        buf.push(if w.maximized { '1' } else { '0' });
        buf.push(' ');
        let vis = match w.visibility {
            WindowVisibility::Closed => 0u8,
            WindowVisibility::Minimized => 1,
            WindowVisibility::Open => 2,
        };
        buf.push(if vis == 0 {
            '0'
        } else if vis == 1 {
            '1'
        } else {
            '2'
        });
        buf.push('\n');
    }
    let _ = lutumfs::write_file_in(lutumfs::ROOT_INODE, "desktop.cfg", buf.as_bytes());
}

pub(super) fn load_layout(state: &mut DesktopState) {
    let data = match lutumfs::read_file_in(lutumfs::ROOT_INODE, "desktop.cfg") {
        Ok(d) => d,
        Err(_) => return,
    };
    let text = match core::str::from_utf8(&data) {
        Ok(s) => s,
        Err(_) => return,
    };
    let taskbar_y = state.height - TASKBAR_HEIGHT;
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let name = match parts.next() {
            Some(n) => n,
            None => continue,
        };
        let parse = |p: Option<&str>| -> Option<i32> { p?.parse().ok() };
        let x = parse(parts.next());
        let y = parse(parts.next());
        let w = parse(parts.next());
        let h = parse(parts.next());
        let max = parts.next().and_then(|s| s.parse::<u8>().ok());
        let vis = parts.next().and_then(|s| s.parse::<u8>().ok());
        if x.is_none() || y.is_none() || w.is_none() || h.is_none() {
            continue;
        }
        let x = x.unwrap().clamp(0, state.width - 40);
        let y = y.unwrap().clamp(0, taskbar_y - 40);
        let w = w.unwrap().clamp(MIN_WIN_W, state.width);
        let h = h.unwrap().clamp(MIN_WIN_H, taskbar_y);
        let maximized = max == Some(1);
        let visibility = match vis.unwrap_or(0) {
            1 => WindowVisibility::Minimized,
            2 => WindowVisibility::Open,
            _ => WindowVisibility::Closed,
        };

        let win = match name {
            "term" => &mut state.term,
            "res" => &mut state.res,
            "files" => &mut state.files,
            "edit" => &mut state.edit,
            _ => continue,
        };
        if maximized {
            win.restore_bounds = Rect::new(x, y, w, h);
            win.bounds = Rect::new(0, 0, state.width, taskbar_y);
            win.maximized = true;
        } else {
            win.bounds = Rect::new(x, y, w, h);
            win.restore_bounds = win.bounds;
            win.maximized = false;
        }
        win.resize_start_bounds = win.bounds;
        win.visibility = visibility;
        if visibility == WindowVisibility::Open {
            win.anim_permille = 1000;
            win.anim_mode = AnimMode::None;
        } else {
            win.anim_permille = 0;
            win.anim_mode = AnimMode::None;
        }
    }
}

pub(super) fn lerp_i32(a: i32, b: i32, t_permille: i32) -> i32 {
    a + (((b - a) as i64 * (t_permille as i64)) / 1000) as i32
}

pub(super) fn interpolate_rect(from: Rect, to: Rect, t_permille: i32) -> Rect {
    Rect::new(
        lerp_i32(from.x, to.x, t_permille),
        lerp_i32(from.y, to.y, t_permille),
        lerp_i32(from.w, to.w, t_permille).max(20),
        lerp_i32(from.h, to.h, t_permille).max(20),
    )
}

pub(super) fn step_alpha(cur: u8, target: u8, dt: i32) -> u8 {
    if cur == target {
        return cur;
    }
    let step = (dt * 14).clamp(6, 60) as u8;
    if cur < target {
        cur.saturating_add(step).min(target)
    } else {
        cur.saturating_sub(step).max(target)
    }
}

pub(super) fn tick_fade(cur: &mut u8, target: u8, dt: i32) -> bool {
    let next = step_alpha(*cur, target, dt);
    if next != *cur {
        *cur = next;
        true
    } else {
        false
    }
}

pub fn is_terminal_open() -> bool {
    let state = DESKTOP.lock();
    state.term.visibility == WindowVisibility::Open
        && state.term.anim_mode == AnimMode::None
        && state.active_app == Some(AppId::Terminal)
}

pub fn is_explorer_input_active() -> bool {
    let state = DESKTOP.lock();
    state.files.visibility == WindowVisibility::Open
        && state.files.anim_mode == AnimMode::None
        && state.active_app == Some(AppId::Files)
}

pub fn is_editor_input_active() -> bool {
    let state = DESKTOP.lock();
    state.edit.visibility == WindowVisibility::Open
        && state.edit.anim_mode == AnimMode::None
        && state.active_app == Some(AppId::Editor)
}

pub fn init(width: usize, height: usize) {
    let mut state = DESKTOP.lock();
    state.width = width as i32;
    state.height = height as i32;
    state.last_tick = timer::get_ticks();
    state.icons[0] = DesktopIcon::new(AppId::Terminal, 0, 0);
    state.icons[1] = DesktopIcon::new(AppId::Files, 0, 1);
    state.icons[2] = DesktopIcon::new(AppId::Resources, 0, 2);
    state.icons[3] = DesktopIcon::new(AppId::Editor, 0, 3);

    // Запуск сразу в полноэкранном окне терминала.
    let taskbar_y = state.height - TASKBAR_HEIGHT;
    state.term.visibility = WindowVisibility::Open;
    state.term.anim_permille = 1000;
    state.term.anim_mode = AnimMode::None;
    state.term.bounds = Rect::new(0, 0, state.width, taskbar_y);
    state.term.resize_start_bounds = state.term.bounds;
    state.term.maximized = true;
    state.term.restore_bounds = Rect::new(140, 62, 680, 490);
    state.active_app = Some(AppId::Terminal);
    state.z_order = [
        AppId::Editor,
        AppId::Resources,
        AppId::Files,
        AppId::Terminal,
    ];

    load_layout(&mut state);

    drop(state);
    render(width as i32 / 2, height as i32 / 2, false, 0, true, true);
}
