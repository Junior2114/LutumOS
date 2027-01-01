//! Состояние рабочего стола: константы, окна, иконки и расположение.

use crate::graphics::{Color, Rect};
use crate::keyboard::Layout;
use crate::sync::SpinMutex;

pub(super) const COL_BG_TOP: Color = Color::rgb(6, 18, 40);
pub(super) const COL_BG_MID: Color = Color::rgb(12, 52, 96);
pub(super) const COL_BG_BOTTOM: Color = Color::rgb(18, 110, 150);

pub(super) const COL_BTN_IDLE: Color = Color::rgb(31, 43, 56);
pub(super) const COL_BTN_HOVER: Color = Color::rgb(45, 62, 80);
pub(super) const COL_ACCENT_TEAL: Color = Color::rgb(46, 213, 115);
pub(super) const COL_ACCENT_BLUE: Color = Color::rgb(52, 152, 219);
pub(super) const COL_ACCENT_GOLD: Color = Color::rgb(241, 196, 15);
pub(super) const COL_ACCENT_VIOLET: Color = Color::rgb(155, 89, 182);

pub(super) const COL_WIN_BODY: Color = Color::rgb(14, 19, 25);
pub(super) const COL_WIN_TITLE_ACTIVE: Color = Color::rgb(28, 39, 54);
pub(super) const COL_WIN_TITLE_INACTIVE: Color = Color::rgb(21, 28, 37);
pub(super) const COL_WIN_BORDER_ACTIVE: Color = Color::rgb(46, 160, 140);
pub(super) const COL_WIN_BORDER_INACTIVE: Color = Color::rgb(48, 64, 82);
pub(super) const COL_SHADOW: Color = Color::rgb(4, 10, 14);

pub(super) const COL_CLOSE_HOVER: Color = Color::rgb(231, 76, 60);
pub(super) const COL_MIN_HOVER: Color = Color::rgb(52, 73, 94);
pub(super) const COL_TEXT_PRIMARY: Color = Color::rgb(236, 240, 241);
pub(super) const COL_TEXT_SUBTLE: Color = Color::rgb(165, 177, 194);

pub(super) const TASKBAR_HEIGHT: i32 = 48;
pub(super) const TITLEBAR_HEIGHT: i32 = 32;
pub(super) const WIN_CTRL_W: i32 = 32;
pub(super) const RESIZE_MARGIN: i32 = 6;
pub(super) const MIN_WIN_W: i32 = 340;
pub(super) const MIN_WIN_H: i32 = 260;

pub(super) const GRID_START_X: i32 = 24;
pub(super) const GRID_START_Y: i32 = 24;
pub(super) const GRID_CELL_W: i32 = 96;
pub(super) const GRID_CELL_H: i32 = 102;
pub(super) const ICON_W: i32 = 84;
pub(super) const ICON_H: i32 = 88;
pub(super) const ICON_COUNT: usize = 4;

pub(super) const DOUBLE_CLICK_TICKS: u64 = 45;
pub(super) const DRAG_THRESHOLD_PX: i32 = 5;

#[derive(Copy, Clone, PartialEq, Eq)]
pub(super) enum AppId {
    Terminal,
    Resources,
    Files,
    Editor,
}

#[derive(Copy, Clone, PartialEq, Eq)]
pub(super) enum WindowVisibility {
    Closed,
    Minimized,
    Open,
}

#[derive(Copy, Clone, PartialEq, Eq)]
pub(super) enum AnimMode {
    None,
    Opening,
    Minimizing,
    Closing,
}

#[derive(Copy, Clone)]
pub(super) struct Ripple {
    pub(super) x: i32,
    pub(super) y: i32,
    pub(super) age: i32,
    pub(super) active: bool,
}

#[derive(Copy, Clone, PartialEq, Eq)]
pub(super) enum ResizeEdge {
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
pub(super) enum CursorShape {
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

pub(super) fn grid_cell_rect(col: i32, row: i32) -> Rect {
    Rect::new(
        GRID_START_X + col * GRID_CELL_W,
        GRID_START_Y + row * GRID_CELL_H,
        ICON_W,
        ICON_H,
    )
}

pub(super) fn snap_to_grid(x: i32, y: i32, screen_w: i32, taskbar_y: i32) -> (i32, i32) {
    let max_cols = ((screen_w - GRID_START_X) / GRID_CELL_W - 1).max(0);
    let max_rows = ((taskbar_y - GRID_START_Y) / GRID_CELL_H - 1).max(0);

    let col = ((x - GRID_START_X + GRID_CELL_W / 2) / GRID_CELL_W).clamp(0, max_cols);
    let row = ((y - GRID_START_Y + GRID_CELL_H / 2) / GRID_CELL_H).clamp(0, max_rows);
    (col, row)
}

pub(super) struct DesktopIcon {
    pub(super) app: AppId,
    pub(super) grid_col: i32,
    pub(super) grid_row: i32,
    pub(super) bounds: Rect,
    pub(super) hover_alpha: u8,
    pub(super) selected: bool,
    pub(super) pressing: bool,
    pub(super) dragging: bool,
    pub(super) press_start_x: i32,
    pub(super) press_start_y: i32,
    pub(super) drag_offset_x: i32,
    pub(super) drag_offset_y: i32,
    pub(super) last_click_tick: u64,
    pub(super) snap_from: Rect,
    pub(super) snap_to: Rect,
    pub(super) snap_anim: i32,
}

impl DesktopIcon {
    pub(super) fn new(app: AppId, col: i32, row: i32) -> Self {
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

pub(super) struct AppWindow {
    pub(super) visibility: WindowVisibility,
    pub(super) bounds: Rect,
    pub(super) dragging: bool,
    pub(super) drag_offset_x: i32,
    pub(super) drag_offset_y: i32,
    pub(super) resize_edge: ResizeEdge,
    pub(super) resize_start_mx: i32,
    pub(super) resize_start_my: i32,
    pub(super) resize_start_bounds: Rect,
    pub(super) anim_permille: i32,
    pub(super) anim_mode: AnimMode,
    pub(super) focus_alpha: u8,
    pub(super) min_hover_alpha: u8,
    pub(super) max_hover_alpha: u8,
    pub(super) close_hover_alpha: u8,
    pub(super) maximized: bool,
    pub(super) restore_bounds: Rect,
    pub(super) last_title_click: u64,
}

impl AppWindow {
    pub(super) fn start_open(&mut self) {
        self.visibility = WindowVisibility::Open;
        self.anim_mode = AnimMode::Opening;
    }

    pub(super) fn start_minimize(&mut self) {
        self.dragging = false;
        self.resize_edge = ResizeEdge::None;
        self.anim_mode = AnimMode::Minimizing;
    }

    pub(super) fn start_close(&mut self) {
        self.dragging = false;
        self.resize_edge = ResizeEdge::None;
        self.anim_mode = AnimMode::Closing;
    }

    pub(super) fn is_animating(&self) -> bool {
        self.anim_mode != AnimMode::None
    }

    pub(super) fn tick_animation(&mut self, dt: i32) -> bool {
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

    pub(super) fn hit_test_resize(&self, mx: i32, my: i32) -> ResizeEdge {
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
        if self.close_btn().contains(mx, my)
            || self.min_btn().contains(mx, my)
            || self.max_btn().contains(mx, my)
        {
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

    pub(super) fn close_btn(&self) -> Rect {
        Rect::new(
            self.bounds.x + self.bounds.w - WIN_CTRL_W,
            self.bounds.y,
            WIN_CTRL_W,
            TITLEBAR_HEIGHT,
        )
    }

    pub(super) fn min_btn(&self) -> Rect {
        Rect::new(
            self.bounds.x + self.bounds.w - WIN_CTRL_W * 2,
            self.bounds.y,
            WIN_CTRL_W,
            TITLEBAR_HEIGHT,
        )
    }

    pub(super) fn max_btn(&self) -> Rect {
        Rect::new(
            self.bounds.x + self.bounds.w - WIN_CTRL_W * 3,
            self.bounds.y,
            WIN_CTRL_W,
            TITLEBAR_HEIGHT,
        )
    }

    pub(super) fn titlebar_drag_area(&self) -> Rect {
        Rect::new(
            self.bounds.x + RESIZE_MARGIN,
            self.bounds.y + RESIZE_MARGIN,
            self.bounds.w - WIN_CTRL_W * 3 - RESIZE_MARGIN,
            TITLEBAR_HEIGHT - RESIZE_MARGIN,
        )
    }

    pub(super) fn client_area(&self) -> Rect {
        Rect::new(
            self.bounds.x,
            self.bounds.y + TITLEBAR_HEIGHT,
            self.bounds.w,
            self.bounds.h - TITLEBAR_HEIGHT,
        )
    }
}

pub(super) struct DesktopState {
    pub(super) width: i32,
    pub(super) height: i32,
    pub(super) prev_left_btn: bool,
    pub(super) last_tick: u64,
    pub(super) last_rendered_sec: u64,
    pub(super) last_blink_phase: bool,
    pub(super) last_layout: Layout,
    pub(super) z_order: [AppId; 4], // от нижнего [0] к верхнему [3]
    pub(super) active_app: Option<AppId>,
    pub(super) task_hover: [u8; 4],
    pub(super) lang_hover: u8,
    pub(super) layout_save_pending: bool,
    pub(super) ripples: [Ripple; 8],
    pub(super) task_indicator_x: i32,
    pub(super) task_indicator_target: i32,
    pub(super) task_indicator_ready: bool,
    pub(super) cursor_prev_x: i32,
    pub(super) cursor_prev_y: i32,
    pub(super) cursor_prev_shape: i32,
    pub(super) cursor_valid: bool,
    pub(super) icons: [DesktopIcon; 4],
    pub(super) term: AppWindow,
    pub(super) res: AppWindow,
    pub(super) files: AppWindow,
    pub(super) edit: AppWindow,
}

pub(super) static DESKTOP: SpinMutex<DesktopState> = SpinMutex::new(DesktopState {
    width: 1920,
    height: 1080,
    prev_left_btn: false,
    last_tick: 0,
    last_rendered_sec: u64::MAX,
    last_blink_phase: false,
    last_layout: Layout::En,
    z_order: [
        AppId::Editor,
        AppId::Resources,
        AppId::Files,
        AppId::Terminal,
    ],
    active_app: None,
    task_hover: [0; 4],
    lang_hover: 0,
    layout_save_pending: false,
    ripples: [Ripple {
        x: 0,
        y: 0,
        age: 0,
        active: false,
    }; 8],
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
            bounds: Rect::new(GRID_START_X, GRID_START_Y + GRID_CELL_H * 3, ICON_W, ICON_H),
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
        last_title_click: 0,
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
        last_title_click: 0,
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
        last_title_click: 0,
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
        last_title_click: 0,
    },
});

impl DesktopState {
    pub(super) fn window_mut(&mut self, app: AppId) -> &mut AppWindow {
        match app {
            AppId::Terminal => &mut self.term,
            AppId::Resources => &mut self.res,
            AppId::Files => &mut self.files,
            AppId::Editor => &mut self.edit,
        }
    }

    pub(super) fn window(&self, app: AppId) -> &AppWindow {
        match app {
            AppId::Terminal => &self.term,
            AppId::Resources => &self.res,
            AppId::Files => &self.files,
            AppId::Editor => &self.edit,
        }
    }

    pub(super) fn bring_to_front(&mut self, app: AppId) {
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

    pub(super) fn update_top_active(&mut self) {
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

pub(super) struct StaticLayout {
    pub(super) taskbar: Rect,
    pub(super) brand_box: Rect,
    pub(super) term_task_btn: Rect,
    pub(super) files_task_btn: Rect,
    pub(super) res_task_btn: Rect,
    pub(super) editor_task_btn: Rect,
    pub(super) lang_btn: Rect,
    pub(super) clock_box: Rect,
    pub(super) status_card: Rect,
}

impl StaticLayout {
    pub(super) fn compute(screen_w: i32, screen_h: i32) -> Self {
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

        let clock_box = Rect::new(screen_w - 12 - 116, btn_y, 116, btn_h);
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
