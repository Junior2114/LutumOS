use crate::graphics::{self, Canvas, Color, Rect};
use crate::keyboard::{self, Layout};
use crate::sync::IrqMutex;
use crate::{explorer, pmm, sysmon, terminal, timer};

mod chrome;
mod icons;
mod widgets;

use chrome::*;
use icons::*;
use widgets::*;

const COL_BG_TOP: Color = Color::rgb(11, 102, 108);
const COL_BG_BOTTOM: Color = Color::rgb(26, 188, 156);

const COL_TASKBAR_BG: Color = Color::rgb(18, 24, 32);
const COL_TASKBAR_BORDER: Color = Color::rgb(46, 61, 77);

const COL_BTN_IDLE: Color = Color::rgb(31, 43, 56);
const COL_BTN_HOVER: Color = Color::rgb(45, 62, 80);
const COL_BTN_ACTIVE: Color = Color::rgb(20, 152, 128);
const COL_ACCENT_TEAL: Color = Color::rgb(46, 213, 115);
const COL_ACCENT_BLUE: Color = Color::rgb(52, 152, 219);
const COL_ACCENT_GOLD: Color = Color::rgb(241, 196, 15);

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

const TASKBAR_HEIGHT: i32 = 42;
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

const DOUBLE_CLICK_TICKS: u64 = 45;
const DRAG_THRESHOLD_PX: i32 = 5;

#[derive(Copy, Clone, PartialEq, Eq)]
enum AppId {
    Terminal,
    Resources,
    Files,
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
        let speed = (dt * 75).max(35);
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
        if self.close_btn().contains(mx, my) || self.min_btn().contains(mx, my) {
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

    fn titlebar_drag_area(&self) -> Rect {
        Rect::new(
            self.bounds.x + RESIZE_MARGIN,
            self.bounds.y + RESIZE_MARGIN,
            self.bounds.w - WIN_CTRL_W * 2 - RESIZE_MARGIN,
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
    z_order: [AppId; 3], // от нижнего [0] к верхнему [2]
    active_app: Option<AppId>,
    icons: [DesktopIcon; 3],
    term: AppWindow,
    res: AppWindow,
    files: AppWindow,
}

static DESKTOP: IrqMutex<DesktopState> = IrqMutex::new(DesktopState {
    width: 1024,
    height: 768,
    prev_left_btn: false,
    last_tick: 0,
    last_rendered_sec: u64::MAX,
    last_blink_phase: false,
    last_layout: Layout::En,
    z_order: [AppId::Resources, AppId::Files, AppId::Terminal],
    active_app: None,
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
    },
});

impl DesktopState {
    fn window_mut(&mut self, app: AppId) -> &mut AppWindow {
        match app {
            AppId::Terminal => &mut self.term,
            AppId::Resources => &mut self.res,
            AppId::Files => &mut self.files,
        }
    }

    fn window(&self, app: AppId) -> &AppWindow {
        match app {
            AppId::Terminal => &self.term,
            AppId::Resources => &self.res,
            AppId::Files => &self.files,
        }
    }

    fn bring_to_front(&mut self, app: AppId) {
        if self.z_order[2] == app {
            self.active_app = Some(app);
            return;
        }
        if self.z_order[1] == app {
            self.z_order.swap(1, 2);
        } else if self.z_order[0] == app {
            let tmp = self.z_order[0];
            self.z_order[0] = self.z_order[1];
            self.z_order[1] = self.z_order[2];
            self.z_order[2] = tmp;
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
    term_task_btn: Rect,
    files_task_btn: Rect,
    res_task_btn: Rect,
    lang_btn: Rect,
    clock_box: Rect,
    status_card: Rect,
}

impl StaticLayout {
    fn compute(screen_w: i32, screen_h: i32) -> Self {
        let taskbar_y = screen_h - TASKBAR_HEIGHT;
        let taskbar = Rect::new(0, taskbar_y, screen_w, TASKBAR_HEIGHT);
        let term_task_btn = Rect::new(12, taskbar_y + 6, 144, TASKBAR_HEIGHT - 12);
        let files_task_btn = Rect::new(164, taskbar_y + 6, 136, TASKBAR_HEIGHT - 12);
        let res_task_btn = Rect::new(308, taskbar_y + 6, 144, TASKBAR_HEIGHT - 12);

        let clock_box = Rect::new(screen_w - 76, taskbar_y + 7, 64, 28);
        let lang_btn = Rect::new(clock_box.x - 46, taskbar_y + 7, 38, 28);
        let status_card = Rect::new(screen_w - 236, 20, 216, 94);

        Self {
            taskbar,
            term_task_btn,
            files_task_btn,
            res_task_btn,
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
    let step = (dt * 14).max(6).min(60) as u8;
    if cur < target {
        cur.saturating_add(step).min(target)
    } else {
        cur.saturating_sub(step).max(target)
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

pub fn init(width: usize, height: usize) {
    let mut state = DESKTOP.lock();
    state.width = width as i32;
    state.height = height as i32;
    state.last_tick = timer::get_ticks();
    state.icons[0] = DesktopIcon::new(AppId::Terminal, 0, 0);
    state.icons[1] = DesktopIcon::new(AppId::Files, 0, 1);
    state.icons[2] = DesktopIcon::new(AppId::Resources, 0, 2);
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
    mx: i32,
    my: i32,
    left_btn: bool,
    just_pressed: bool,
    just_released: bool,
    screen_w: i32,
    taskbar_y: i32,
) -> (bool, bool, bool) {
    if win.visibility != WindowVisibility::Open || win.is_animating() {
        return (false, false, false);
    }

    let mut changed = false;
    let mut consumed_press = false;
    let mut forward_client_click = false;

    let edge = win.hit_test_resize(mx, my);

    if just_pressed && (edge != ResizeEdge::None || win.bounds.contains(mx, my)) {
        consumed_press = true;
        if win.close_btn().contains(mx, my) {
            win.start_close();
            changed = true;
        } else if win.min_btn().contains(mx, my) {
            win.start_minimize();
            changed = true;
        } else if edge != ResizeEdge::None {
            win.resize_edge = edge;
            win.resize_start_mx = mx;
            win.resize_start_my = my;
            win.resize_start_bounds = win.bounds;
            changed = true;
        } else if win.titlebar_drag_area().contains(mx, my) {
            win.dragging = true;
            win.drag_offset_x = mx - win.bounds.x;
            win.drag_offset_y = my - win.bounds.y;
            changed = true;
        } else if is_files_app && win.client_area().contains(mx, my) {
            forward_client_click = true;
            changed = true;
        }
    }

    if just_released {
        if win.dragging {
            win.dragging = false;
            changed = true;
        }
        if win.resize_edge != ResizeEdge::None {
            win.resize_edge = ResizeEdge::None;
            changed = true;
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

    (changed, consumed_press, forward_client_click)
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
    let blink_on = (ticks / 50) % 2 == 0;

    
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
    let hover_lang = layout.lang_btn.contains(mx, my);

    if just_pressed && hover_lang {
        keyboard::toggle_layout();
        ui_dirty = true;
    }

    // Переключение приложений с панели задач
    let taskbar_clicks = [
        (hover_term_task, AppId::Terminal),
        (hover_files_task, AppId::Files),
        (hover_res_task, AppId::Resources),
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
    let top_to_bottom = [state.z_order[2], state.z_order[1], state.z_order[0]];
    let mut press_consumed = layout.taskbar.contains(mx, my);
    let mut explorer_click_pending = false;

    for app in top_to_bottom {
        let is_files = app == AppId::Files;
        let (changed, consumed, fwd_click) = process_window_mouse(
            state.window_mut(app),
            is_files,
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
            explorer_click_pending = true;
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
    let mut occupied = [(0i32, 0i32); 3];
    for i in 0..3 {
        occupied[i] = (state.icons[i].grid_col, state.icons[i].grid_row);
    }

    let mut opened_app: Option<AppId> = None;
    let mut selected_icon_idx: Option<usize> = None;

    for i in 0..3 {
        let icon = &mut state.icons[i];
        if just_pressed && !press_consumed && icon.bounds.contains(mx, my) {
            press_consumed = true;
            icon.pressing = true;
            icon.dragging = false;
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
                icon.bounds = grid_cell_rect(icon.grid_col, icon.grid_row);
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
        for i in 0..3 {
            state.icons[i].selected = i == sel_i;
        }
    } else if just_pressed && !press_consumed {
        for i in 0..3 {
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

    for i in 0..3 {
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

    // Скроллинг колёсиком мыши в верхнем окне под курсором
    let mut term_scroll = 0i32;
    let mut res_scroll = 0i32;
    let mut files_scroll = 0i32;
    if wheel_delta != 0 {
        for app in top_to_bottom {
            let w = state.window(app);
            if w.visibility == WindowVisibility::Open && w.bounds.contains(mx, my) {
                match app {
                    AppId::Terminal => term_scroll = wheel_delta * 3,
                    AppId::Resources => res_scroll = wheel_delta,
                    AppId::Files => files_scroll = wheel_delta,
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
    let sysmon_anim = res_open && sysmon::has_active_animation();
    let pulse_phase = (ticks / 5) != (ticks.saturating_sub(dt as u64) / 5);

    let need_redraw = mouse_changed
        || ui_dirty
        || sysmon_anim
        || pulse_phase
        || (now_sec != state.last_rendered_sec)
        || (actual_layout != state.last_layout)
        || (term_open && blink_on != state.last_blink_phase)
        || (files_open && blink_on != state.last_blink_phase);
    if !need_redraw {
        return;
    }

    state.last_rendered_sec = now_sec;
    state.last_blink_phase = blink_on;
    state.last_layout = actual_layout;

    let z_order = state.z_order;
    let active_app = state.active_app;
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
    ];

    let term_vis = state.term.visibility;
    let term_anim = state.term.anim_permille;
    let term_bounds = state.term.bounds;
    let term_min_hov = term_open && state.term.min_btn().contains(mx, my);
    let term_close_hov = term_open && state.term.close_btn().contains(mx, my);
    let term_client = state.term.client_area();

    let res_vis = state.res.visibility;
    let res_anim = state.res.anim_permille;
    let res_bounds = state.res.bounds;
    let res_min_hov = res_open && state.res.min_btn().contains(mx, my);
    let res_close_hov = res_open && state.res.close_btn().contains(mx, my);
    let res_client = state.res.client_area();

    let files_vis = state.files.visibility;
    let files_anim = state.files.anim_permille;
    let files_bounds = state.files.bounds;
    let files_min_hov = files_open && state.files.min_btn().contains(mx, my);
    let files_close_hov = files_open && state.files.close_btn().contains(mx, my);
    let files_client = state.files.client_area();

    drop(state);

    if explorer_click_pending {
        explorer::handle_click(mx, my);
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

    graphics::render_frame(|canvas| {
        let desktop_area = Rect::new(0, 0, screen_w, screen_h - TASKBAR_HEIGHT);
        canvas.fill_gradient_v(desktop_area, COL_BG_TOP, COL_BG_BOTTOM);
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
                draw_desktop_icon_by_app(canvas, app, ibounds, alpha, sel);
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
                            is_active,
                            term_min_hov,
                            term_close_hov,
                        );
                        canvas.set_clip(term_client.inset(1, 1));
                        terminal::draw_into(canvas, term_client, blink_on && is_active);
                        canvas.reset_clip();
                        canvas.draw_rect_outline(
                            term_bounds,
                            1,
                            if is_active {
                                COL_WIN_BORDER_ACTIVE
                            } else {
                                COL_WIN_BORDER_INACTIVE
                            },
                        );
                    } else {
                        draw_animated_window_ghost(
                            canvas,
                            layout.term_task_btn,
                            term_bounds,
                            term_anim,
                            COL_ACCENT_TEAL,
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
                            is_active,
                            files_min_hov,
                            files_close_hov,
                        );
                        explorer::draw_into(canvas, files_client, mx, my, blink_on && is_active);
                        canvas.draw_rect_outline(
                            files_bounds,
                            1,
                            if is_active {
                                COL_WIN_BORDER_ACTIVE
                            } else {
                                COL_WIN_BORDER_INACTIVE
                            },
                        );
                    } else {
                        draw_animated_window_ghost(
                            canvas,
                            layout.files_task_btn,
                            files_bounds,
                            files_anim,
                            COL_ACCENT_GOLD,
                        );
                    }
                }
                AppId::Resources if res_vis == WindowVisibility::Open => {
                    let is_active = active_app == Some(AppId::Resources);
                    if res_anim >= 1000 {
                        draw_window_frame(
                            canvas,
                            res_bounds,
                            "Ресурсы системы — LutumOS",
                            COL_ACCENT_BLUE,
                            is_active,
                            res_min_hov,
                            res_close_hov,
                        );
                        sysmon::draw_into(canvas, res_client);
                        canvas.draw_rect_outline(
                            res_bounds,
                            1,
                            if is_active {
                                COL_WIN_BORDER_ACTIVE
                            } else {
                                COL_WIN_BORDER_INACTIVE
                            },
                        );
                    } else {
                        draw_animated_window_ghost(
                            canvas,
                            layout.res_task_btn,
                            res_bounds,
                            res_anim,
                            COL_ACCENT_BLUE,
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
            files_vis,
            res_vis,
            active_app,
            hover_term_task,
            hover_files_task,
            hover_res_task,
            hover_lang,
            actual_layout,
            now_sec,
        );

        draw_cursor(canvas, mx, my, cursor_shape);
    });
}

