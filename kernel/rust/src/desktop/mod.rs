use crate::graphics::{self, Canvas, Color, Rect};
use crate::keyboard::{self, Layout};
use crate::sync::SpinMutex;
use crate::{editor, explorer, lutumfs, pmm, rtc, sysmon, terminal, timer};

mod chrome;
mod icons;
mod widgets;

use chrome::*;
use icons::*;
use widgets::*;

const COL_BG_TOP: Color = Color::rgb(6, 18, 40);
const COL_BG_MID: Color = Color::rgb(12, 52, 96);
const COL_BG_BOTTOM: Color = Color::rgb(18, 110, 150);


const COL_BTN_IDLE: Color = Color::rgb(31, 43, 56);
const COL_BTN_HOVER: Color = Color::rgb(45, 62, 80);
const COL_ACCENT_TEAL: Color = Color::rgb(46, 213, 115);
const COL_ACCENT_BLUE: Color = Color::rgb(52, 152, 219);
const COL_ACCENT_GOLD: Color = Color::rgb(241, 196, 15);
const COL_ACCENT_VIOLET: Color = Color::rgb(155, 89, 182);

const COL_WIN_BODY: Color = Color::rgb(14, 19, 25);
const COL_WIN_TITLE_ACTIVE: Color = Color::rgb(28, 39, 54);
const COL_WIN_TITLE_INACTIVE: Color = Color::rgb(21, 28, 37);
const COL_WIN_BORDER_ACTIVE: Color = Color::rgb(46, 160, 140);
const COL_WIN_BORDER_INACTIVE: Color = Color::rgb(48, 64, 82);
const COL_SHADOW: Color = Color::rgb(4, 10, 14);

const COL_CLOSE_HOVER: Color = Color::rgb(231, 76, 60);
const COL_MIN_HOVER: Color = Color::rgb(52, 73, 94);
const COL_TEXT_PRIMARY: Color = Color::rgb(236, 240, 241);
const COL_TEXT_SUBTLE: Color = Color::rgb(165, 177, 194);

const TASKBAR_HEIGHT: i32 = 48;
const TITLEBAR_HEIGHT: i32 = 32;
const WIN_CTRL_W: i32 = 32;
const RESIZE_MARGIN: i32 = 6;
const MIN_WIN_W: i32 = 340;
const MIN_WIN_H: i32 = 260;

const GRID_START_X: i32 = 24;
const GRID_START_Y: i32 = 24;
const GRID_CELL_W: i32 = 96;
const GRID_CELL_H: i32 = 102;
const ICON_W: i32 = 84;
const ICON_H: i32 = 88;
const ICON_COUNT: usize = 4;

const DOUBLE_CLICK_TICKS: u64 = 45;
const DRAG_THRESHOLD_PX: i32 = 5;

#[derive(Copy, Clone, PartialEq, Eq)]
enum AppId {
    Terminal,
    Resources,
    Files,
    Editor,
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum WindowVisibility {
    Closed,
    Minimized,
    Open,
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum AnimMode {
    None,
    Opening,
    Minimizing,
    Closing,
}

#[derive(Copy, Clone)]
struct Ripple {
    x: i32,
    y: i32,
    age: i32,
    active: bool,
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum ResizeEdge {
    None,
    Left,
    Right,
    Top,
    Bottom,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum CursorShape {
    Arrow,
    SizeWE,
    SizeNS,
    SizeNWSE,
    SizeNESW,
}

impl From<ResizeEdge> for CursorShape {
    fn from(edge: ResizeEdge) -> Self {
        match edge {
            ResizeEdge::None => CursorShape::Arrow,
            ResizeEdge::Left | ResizeEdge::Right => CursorShape::SizeWE,
            ResizeEdge::Top | ResizeEdge::Bottom => CursorShape::SizeNS,
            ResizeEdge::TopLeft | ResizeEdge::BottomRight => CursorShape::SizeNWSE,
            ResizeEdge::TopRight | ResizeEdge::BottomLeft => CursorShape::SizeNESW,
        }
    }
}

fn grid_cell_rect(col: i32, row: i32) -> Rect {
    Rect::new(
        GRID_START_X + col * GRID_CELL_W,
        GRID_START_Y + row * GRID_CELL_H,
        ICON_W,
        ICON_H,
    )
}

fn snap_to_grid(x: i32, y: i32, screen_w: i32, taskbar_y: i32) -> (i32, i32) {
    let max_cols = ((screen_w - GRID_START_X) / GRID_CELL_W - 1).max(0);
    let max_rows = ((taskbar_y - GRID_START_Y) / GRID_CELL_H - 1).max(0);

    let col = ((x - GRID_START_X + GRID_CELL_W / 2) / GRID_CELL_W).clamp(0, max_cols);
    let row = ((y - GRID_START_Y + GRID_CELL_H / 2) / GRID_CELL_H).clamp(0, max_rows);
    (col, row)
}

struct DesktopIcon {
    app: AppId,
    grid_col: i32,
    grid_row: i32,
    bounds: Rect,
    hover_alpha: u8,
    selected: bool,
    pressing: bool,
    dragging: bool,
    press_start_x: i32,
    press_start_y: i32,
    drag_offset_x: i32,
    drag_offset_y: i32,
    last_click_tick: u64,
    snap_from: Rect,
    snap_to: Rect,
    snap_anim: i32,
}

impl DesktopIcon {
    fn new(app: AppId, col: i32, row: i32) -> Self {
        Self {
            app,
            grid_col: col,
            grid_row: row,
            bounds: grid_cell_rect(col, row),
            hover_alpha: 0,
            selected: false,
            pressing: false,
            dragging: false,
            press_start_x: 0,
            press_start_y: 0,
            drag_offset_x: 0,
            drag_offset_y: 0,
            last_click_tick: 0,
            snap_from: Rect::new(0, 0, 0, 0),
            snap_to: Rect::new(0, 0, 0, 0),
            snap_anim: 0,
        }
    }
}

struct AppWindow {
    visibility: WindowVisibility,
    bounds: Rect,
    dragging: bool,
    drag_offset_x: i32,
    drag_offset_y: i32,
    resize_edge: ResizeEdge,
    resize_start_mx: i32,
    resize_start_my: i32,
    resize_start_bounds: Rect,
    anim_permille: i32,
    anim_mode: AnimMode,
    focus_alpha: u8,
    min_hover_alpha: u8,
    max_hover_alpha: u8,
    close_hover_alpha: u8,
    maximized: bool,
    restore_bounds: Rect,
}

impl AppWindow {
    fn start_open(&mut self) {
        self.visibility = WindowVisibility::Open;
        self.anim_mode = AnimMode::Opening;
    }

    fn start_minimize(&mut self) {
        self.dragging = false;
        self.resize_edge = ResizeEdge::None;
        self.anim_mode = AnimMode::Minimizing;
    }

    fn start_close(&mut self) {
        self.dragging = false;
        self.resize_edge = ResizeEdge::None;
        self.anim_mode = AnimMode::Closing;
    }

    fn is_animating(&self) -> bool {
        self.anim_mode != AnimMode::None
    }

    fn tick_animation(&mut self, dt: i32) -> bool {
        let speed = (dt * 62).max(32);
        match self.anim_mode {
            AnimMode::None => false,
            AnimMode::Opening => {
                self.anim_permille = (self.anim_permille + speed).min(1000);
                if self.anim_permille >= 1000 {
                    self.anim_mode = AnimMode::None;
                }
                true
            }
            AnimMode::Minimizing => {
                self.anim_permille = (self.anim_permille - speed).max(0);
                if self.anim_permille == 0 {
                    self.visibility = WindowVisibility::Minimized;
                    self.anim_mode = AnimMode::None;
                }
                true
            }
            AnimMode::Closing => {
                self.anim_permille = (self.anim_permille - speed).max(0);
                if self.anim_permille == 0 {
                    self.visibility = WindowVisibility::Closed;
                    self.anim_mode = AnimMode::None;
                }
                true
            }
        }
    }

    fn hit_test_resize(&self, mx: i32, my: i32) -> ResizeEdge {
        if self.visibility != WindowVisibility::Open || self.is_animating() {
            return ResizeEdge::None;
        }
        let b = self.bounds;
        let outer = Rect::new(
            b.x - RESIZE_MARGIN,
            b.y - RESIZE_MARGIN,
            b.w + RESIZE_MARGIN * 2,
            b.h + RESIZE_MARGIN * 2,
        );
        if !outer.contains(mx, my) {
            return ResizeEdge::None;
        }
        if self.close_btn().contains(mx, my) || self.min_btn().contains(mx, my) || self.max_btn().contains(mx, my) {
            return ResizeEdge::None;
        }
        if self.maximized {
            return ResizeEdge::None;
        }

        let on_left = mx < b.x + RESIZE_MARGIN;
        let on_right = mx >= b.x + b.w - RESIZE_MARGIN;
        let on_top = my < b.y + RESIZE_MARGIN;
        let on_bottom = my >= b.y + b.h - RESIZE_MARGIN;

        match (on_left, on_right, on_top, on_bottom) {
            (true, _, true, _) => ResizeEdge::TopLeft,
            (_, true, true, _) => ResizeEdge::TopRight,
            (true, _, _, true) => ResizeEdge::BottomLeft,
            (_, true, _, true) => ResizeEdge::BottomRight,
            (true, _, _, _) => ResizeEdge::Left,
            (_, true, _, _) => ResizeEdge::Right,
            (_, _, true, _) => ResizeEdge::Top,
            (_, _, _, true) => ResizeEdge::Bottom,
            _ => ResizeEdge::None,
        }
    }

    fn close_btn(&self) -> Rect {
        Rect::new(
            self.bounds.x + self.bounds.w - WIN_CTRL_W,
            self.bounds.y,
            WIN_CTRL_W,
            TITLEBAR_HEIGHT,
        )
    }

    fn min_btn(&self) -> Rect {
        Rect::new(
            self.bounds.x + self.bounds.w - WIN_CTRL_W * 2,
            self.bounds.y,
            WIN_CTRL_W,
            TITLEBAR_HEIGHT,
        )
    }

    fn max_btn(&self) -> Rect {
        Rect::new(
            self.bounds.x + self.bounds.w - WIN_CTRL_W * 3,
            self.bounds.y,
            WIN_CTRL_W,
            TITLEBAR_HEIGHT,
        )
    }

    fn titlebar_drag_area(&self) -> Rect {
        Rect::new(
            self.bounds.x + RESIZE_MARGIN,
            self.bounds.y + RESIZE_MARGIN,
            self.bounds.w - WIN_CTRL_W * 3 - RESIZE_MARGIN,
            TITLEBAR_HEIGHT - RESIZE_MARGIN,
        )
    }

    fn client_area(&self) -> Rect {
        Rect::new(
            self.bounds.x,
            self.bounds.y + TITLEBAR_HEIGHT,
            self.bounds.w,
            self.bounds.h - TITLEBAR_HEIGHT,
        )
    }
}

struct DesktopState {
    width: i32,
    height: i32,
    prev_left_btn: bool,
    last_tick: u64,
    last_rendered_sec: u64,
    last_blink_phase: bool,
    last_layout: Layout,
    z_order: [AppId; 4], // от нижнего [0] к верхнему [3]
    active_app: Option<AppId>,
    task_hover: [u8; 4],
    lang_hover: u8,
    layout_save_pending: bool,
    ripples: [Ripple; 8],
    task_indicator_x: i32,
    task_indicator_target: i32,
    task_indicator_ready: bool,
    cursor_prev_x: i32,
    cursor_prev_y: i32,
    cursor_prev_shape: i32,
    cursor_valid: bool,
    icons: [DesktopIcon; 4],
    term: AppWindow,
    res: AppWindow,
    files: AppWindow,
    edit: AppWindow,
}

static DESKTOP: SpinMutex<DesktopState> = SpinMutex::new(DesktopState {
    width: 1920,
    height: 1080,
    prev_left_btn: false,
    last_tick: 0,
    last_rendered_sec: u64::MAX,
    last_blink_phase: false,
    last_layout: Layout::En,
    z_order: [AppId::Editor, AppId::Resources, AppId::Files, AppId::Terminal],
    active_app: None,
    task_hover: [0; 4],
    lang_hover: 0,
    layout_save_pending: false,
    ripples: [Ripple { x: 0, y: 0, age: 0, active: false }; 8],
    task_indicator_x: 0,
    task_indicator_target: 0,
    task_indicator_ready: false,
    cursor_prev_x: 0,
    cursor_prev_y: 0,
    cursor_prev_shape: 0,
    cursor_valid: false,
    icons: [
        DesktopIcon {
            app: AppId::Terminal,
            grid_col: 0,
            grid_row: 0,
            bounds: Rect::new(GRID_START_X, GRID_START_Y, ICON_W, ICON_H),
            hover_alpha: 0,
            selected: false,
            pressing: false,
            dragging: false,
            press_start_x: 0,
            press_start_y: 0,
            drag_offset_x: 0,
            drag_offset_y: 0,
            last_click_tick: 0,
            snap_from: Rect::new(0, 0, 0, 0),
            snap_to: Rect::new(0, 0, 0, 0),
            snap_anim: 0,
        },
        DesktopIcon {
            app: AppId::Files,
            grid_col: 0,
            grid_row: 1,
            bounds: Rect::new(GRID_START_X, GRID_START_Y + GRID_CELL_H, ICON_W, ICON_H),
            hover_alpha: 0,
            selected: false,
            pressing: false,
            dragging: false,
            press_start_x: 0,
            press_start_y: 0,
            drag_offset_x: 0,
            drag_offset_y: 0,
            last_click_tick: 0,
            snap_from: Rect::new(0, 0, 0, 0),
            snap_to: Rect::new(0, 0, 0, 0),
            snap_anim: 0,
        },
        DesktopIcon {
            app: AppId::Resources,
            grid_col: 0,
            grid_row: 2,
            bounds: Rect::new(GRID_START_X, GRID_START_Y + GRID_CELL_H * 2, ICON_W, ICON_H),
            hover_alpha: 0,
            selected: false,
            pressing: false,
            dragging: false,
            press_start_x: 0,
            press_start_y: 0,
            drag_offset_x: 0,
            drag_offset_y: 0,
            last_click_tick: 0,
            snap_from: Rect::new(0, 0, 0, 0),
            snap_to: Rect::new(0, 0, 0, 0),
            snap_anim: 0,
        },
        DesktopIcon {
            app: AppId::Editor,
            grid_col: 0,
            grid_row: 3,
            bounds: Rect::new(
                GRID_START_X,
                GRID_START_Y + GRID_CELL_H * 3,
                ICON_W,
                ICON_H,
            ),
            hover_alpha: 0,
            selected: false,
            pressing: false,
            dragging: false,
            press_start_x: 0,
            press_start_y: 0,
            drag_offset_x: 0,
            drag_offset_y: 0,
            last_click_tick: 0,
            snap_from: Rect::new(0, 0, 0, 0),
            snap_to: Rect::new(0, 0, 0, 0),
            snap_anim: 0,
        },
    ],
    term: AppWindow {
        visibility: WindowVisibility::Closed,
        bounds: Rect::new(140, 62, 680, 490),
        dragging: false,
        drag_offset_x: 0,
        drag_offset_y: 0,
        resize_edge: ResizeEdge::None,
        resize_start_mx: 0,
        resize_start_my: 0,
        resize_start_bounds: Rect::new(140, 62, 680, 490),
        anim_permille: 0,
        anim_mode: AnimMode::None,
        focus_alpha: 0,
        min_hover_alpha: 0,
        max_hover_alpha: 0,
        close_hover_alpha: 0,
        maximized: false,
        restore_bounds: Rect::new(140, 62, 680, 490),
    },
    res: AppWindow {
        visibility: WindowVisibility::Closed,
        bounds: Rect::new(210, 102, 650, 476),
        dragging: false,
        drag_offset_x: 0,
        drag_offset_y: 0,
        resize_edge: ResizeEdge::None,
        resize_start_mx: 0,
        resize_start_my: 0,
        resize_start_bounds: Rect::new(210, 102, 650, 476),
        anim_permille: 0,
        anim_mode: AnimMode::None,
        focus_alpha: 0,
        min_hover_alpha: 0,
        max_hover_alpha: 0,
        close_hover_alpha: 0,
        maximized: false,
        restore_bounds: Rect::new(210, 102, 650, 476),
    },
    files: AppWindow {
        visibility: WindowVisibility::Closed,
        bounds: Rect::new(175, 82, 670, 470),
        dragging: false,
        drag_offset_x: 0,
        drag_offset_y: 0,
        resize_edge: ResizeEdge::None,
        resize_start_mx: 0,
        resize_start_my: 0,
        resize_start_bounds: Rect::new(175, 82, 670, 470),
        anim_permille: 0,
        anim_mode: AnimMode::None,
        focus_alpha: 0,
        min_hover_alpha: 0,
        max_hover_alpha: 0,
        close_hover_alpha: 0,
        maximized: false,
        restore_bounds: Rect::new(175, 82, 670, 470),
    },
    edit: AppWindow {
        visibility: WindowVisibility::Closed,
        bounds: Rect::new(190, 96, 660, 470),
        dragging: false,
        drag_offset_x: 0,
        drag_offset_y: 0,
        resize_edge: ResizeEdge::None,
        resize_start_mx: 0,
        resize_start_my: 0,
        resize_start_bounds: Rect::new(190, 96, 660, 470),
        anim_permille: 0,
        anim_mode: AnimMode::None,
        focus_alpha: 0,
        min_hover_alpha: 0,
        max_hover_alpha: 0,
        close_hover_alpha: 0,
        maximized: false,
        restore_bounds: Rect::new(190, 96, 660, 470),
    },
});

impl DesktopState {
    fn window_mut(&mut self, app: AppId) -> &mut AppWindow {
        match app {
            AppId::Terminal => &mut self.term,
            AppId::Resources => &mut self.res,
            AppId::Files => &mut self.files,
            AppId::Editor => &mut self.edit,
        }
    }

    fn window(&self, app: AppId) -> &AppWindow {
        match app {
            AppId::Terminal => &self.term,
            AppId::Resources => &self.res,
            AppId::Files => &self.files,
            AppId::Editor => &self.edit,
        }
    }

    fn bring_to_front(&mut self, app: AppId) {
        // Перенести app на верхний уровень (индекс 3), сдвинув остальные вниз
        if let Some(idx) = self.z_order.iter().position(|&a| a == app) {
            if idx < 3 {
                for j in idx..3 {
                    self.z_order.swap(j, j + 1);
                }
            }
        }
        self.active_app = Some(app);
    }

    fn update_top_active(&mut self) {
        for &app in self.z_order.iter().rev() {
            let w = self.window(app);
            if w.visibility == WindowVisibility::Open
                && w.anim_mode != AnimMode::Closing
                && w.anim_mode != AnimMode::Minimizing
            {
                self.active_app = Some(app);
                return;
            }
        }
        self.active_app = None;
    }
}

struct StaticLayout {
    taskbar: Rect,
    brand_box: Rect,
    term_task_btn: Rect,
    files_task_btn: Rect,
    res_task_btn: Rect,
    editor_task_btn: Rect,
    lang_btn: Rect,
    clock_box: Rect,
    status_card: Rect,
}

impl StaticLayout {
    fn compute(screen_w: i32, screen_h: i32) -> Self {
        let taskbar_y = screen_h - TASKBAR_HEIGHT;
        let taskbar = Rect::new(0, taskbar_y, screen_w, TASKBAR_HEIGHT);
        // Кнопки: высота 36, иконка 20 слева, подпись с отступом 8.
        let btn_y = taskbar_y + 6;
        let btn_h = 36;
        let brand_box = Rect::new(10, taskbar_y + 8, 32, 32);
        let term_task_btn = Rect::new(60, btn_y, 116, btn_h);
        let files_task_btn = Rect::new(184, btn_y, 96, btn_h);
        let res_task_btn = Rect::new(288, btn_y, 112, btn_h);
        let editor_task_btn = Rect::new(408, btn_y, 112, btn_h);

        let clock_box = Rect::new(screen_w - 12 - 100, btn_y, 100, btn_h);
        let lang_btn = Rect::new(clock_box.x - 8 - 44, btn_y, 44, btn_h);
        let status_card = Rect::new(screen_w - 236, 20, 216, 94);

        Self {
            taskbar,
            brand_box,
            term_task_btn,
            files_task_btn,
            res_task_btn,
            editor_task_btn,
            lang_btn,
            clock_box,
            status_card,
        }
    }
}

fn ease_out_cubic(t: i32) -> i32 {
    let t = t.clamp(0, 1000) as i64;
    let inv = 1000 - t;
    let eased = 1000 - (inv * inv * inv) / 1_000_000;
    eased as i32
}

fn ease_out_back(t: i32) -> i32 {
    let t = (t.clamp(0, 1000) as f32) / 1000.0;
    let c1 = 1.70158_f32;
    let c3 = c1 + 1.0;
    let u = t - 1.0;
    let v = 1.0 + c3 * u * u * u + c1 * u * u;
    (v * 1000.0) as i32
}

fn push_i32(s: &mut alloc::string::String, n: i32) {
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

fn save_layout(state: &DesktopState) {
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
        buf.push(if vis == 0 { '0' } else if vis == 1 { '1' } else { '2' });
        buf.push('\n');
    }
    let _ = lutumfs::write_file_in(lutumfs::ROOT_INODE, "desktop.cfg", buf.as_bytes());
}

fn load_layout(state: &mut DesktopState) {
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

fn lerp_i32(a: i32, b: i32, t_permille: i32) -> i32 {
    a + (((b - a) as i64 * (t_permille as i64)) / 1000) as i32
}

fn interpolate_rect(from: Rect, to: Rect, t_permille: i32) -> Rect {
    Rect::new(
        lerp_i32(from.x, to.x, t_permille),
        lerp_i32(from.y, to.y, t_permille),
        lerp_i32(from.w, to.w, t_permille).max(20),
        lerp_i32(from.h, to.h, t_permille).max(20),
    )
}

fn step_alpha(cur: u8, target: u8, dt: i32) -> u8 {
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

fn tick_fade(cur: &mut u8, target: u8, dt: i32) -> bool {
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
    state.z_order = [AppId::Editor, AppId::Resources, AppId::Files, AppId::Terminal];

    load_layout(&mut state);

    drop(state);
    render(width as i32 / 2, height as i32 / 2, false, 0, true, true);
}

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

fn process_window_mouse(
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
        } else if !win.maximized && win.titlebar_drag_area().contains(mx, my) {
            win.dragging = true;
            win.drag_offset_x = mx - win.bounds.x;
            win.drag_offset_y = my - win.bounds.y;
            changed = true;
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
                if dx > 0 { 1 } else { -1 }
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
    let top_to_bottom = [state.z_order[3], state.z_order[2], state.z_order[1], state.z_order[0]];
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
        let t = if term_open && state.active_app == Some(AppId::Terminal) { 255 } else { 0 };
        let mut ch = tick_fade(&mut state.term.focus_alpha, t, dt);
        let t = if term_open && state.term.min_btn().contains(mx, my) { 255 } else { 0 };
        ch |= tick_fade(&mut state.term.min_hover_alpha, t, dt);
        let t = if term_open && state.term.max_btn().contains(mx, my) { 255 } else { 0 };
        ch |= tick_fade(&mut state.term.max_hover_alpha, t, dt);
        let t = if term_open && state.term.close_btn().contains(mx, my) { 255 } else { 0 };
        ch |= tick_fade(&mut state.term.close_hover_alpha, t, dt);

        let t = if res_open && state.active_app == Some(AppId::Resources) { 255 } else { 0 };
        let mut cr = tick_fade(&mut state.res.focus_alpha, t, dt);
        let t = if res_open && state.res.min_btn().contains(mx, my) { 255 } else { 0 };
        cr |= tick_fade(&mut state.res.min_hover_alpha, t, dt);
        let t = if res_open && state.res.max_btn().contains(mx, my) { 255 } else { 0 };
        cr |= tick_fade(&mut state.res.max_hover_alpha, t, dt);
        let t = if res_open && state.res.close_btn().contains(mx, my) { 255 } else { 0 };
        cr |= tick_fade(&mut state.res.close_hover_alpha, t, dt);

        let t = if files_open && state.active_app == Some(AppId::Files) { 255 } else { 0 };
        let mut cf = tick_fade(&mut state.files.focus_alpha, t, dt);
        let t = if files_open && state.files.min_btn().contains(mx, my) { 255 } else { 0 };
        cf |= tick_fade(&mut state.files.min_hover_alpha, t, dt);
        let t = if files_open && state.files.max_btn().contains(mx, my) { 255 } else { 0 };
        cf |= tick_fade(&mut state.files.max_hover_alpha, t, dt);
        let t = if files_open && state.files.close_btn().contains(mx, my) { 255 } else { 0 };
        cf |= tick_fade(&mut state.files.close_hover_alpha, t, dt);

        let t = if edit_open && state.active_app == Some(AppId::Editor) { 255 } else { 0 };
        let mut ce = tick_fade(&mut state.edit.focus_alpha, t, dt);
        let t = if edit_open && state.edit.min_btn().contains(mx, my) { 255 } else { 0 };
        ce |= tick_fade(&mut state.edit.min_hover_alpha, t, dt);
        let t = if edit_open && state.edit.max_btn().contains(mx, my) { 255 } else { 0 };
        ce |= tick_fade(&mut state.edit.max_hover_alpha, t, dt);
        let t = if edit_open && state.edit.close_btn().contains(mx, my) { 255 } else { 0 };
        ce |= tick_fade(&mut state.edit.close_hover_alpha, t, dt);

        if ch || cr || cf || ce {
            ui_dirty = true;
        }
    }

    // Плавное подсвечивание кнопок панели задач
    {
        let hov = [hover_term_task, hover_res_task, hover_files_task, hover_edit_task];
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
            chrome::draw_cursor_canvas(canvas, mx, my, cursor_shape);
        });
        return;
    }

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
        canvas.fill_glow(screen_w / 3, screen_h / 3, 220, Color::rgb(40, 120, 200), 40);
        canvas.fill_glow((screen_w * 2) / 3, (screen_h * 2) / 3, 260, Color::rgb(20, 180, 160), 34);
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
            canvas.draw_circle_outline(r.x, r.y, (radius * 2) / 3, Color::rgb(255, 255, 255), (alpha / 2).max(20));
            canvas.fill_glow(r.x, r.y, radius / 3 + 2, Color::rgb(200, 255, 240), (alpha / 4).max(8));
        }

    });

    // Курсор рисуется после кэширования сцены: кэш остаётся без курсора,
    // поэтому его можно быстро перерисовать на новом месте.
    let cursor_rect = Rect::new(mx - 8, my - 8, 24, 32);
    graphics::update_cursor(cursor_rect, cursor_rect, |canvas| {
        chrome::draw_cursor_canvas(canvas, mx, my, cursor_shape);
    });
}

