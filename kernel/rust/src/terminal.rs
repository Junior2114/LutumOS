use crate::graphics::{Canvas, Color, Rect};
use crate::heap::ALLOCATOR;
use crate::io::{inb, outb};
use crate::keyboard::{self, KeyEvent, Layout};
use crate::lutumfs::{self, EntryKind, ROOT_INODE};
use crate::sync::IrqMutex;
use crate::{ata, explorer, gdt, heap, nvme, pci, pmm, timer, vmm};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use core::arch::asm;
use core::ptr;

const DEFAULT_TERM_COLS: usize = 78;
const MAX_HISTORY_LINES: usize = 300;
const MAX_CMD_HISTORY: usize = 50;

pub const COL_FG_DEFAULT: Color = Color::rgb(236, 240, 241);
pub const COL_FG_GREEN: Color = Color::rgb(46, 213, 115);
pub const COL_FG_CYAN: Color = Color::rgb(26, 188, 156);
pub const COL_FG_YELLOW: Color = Color::rgb(241, 196, 15);
pub const COL_FG_RED: Color = Color::rgb(255, 107, 107);
pub const COL_FG_MUTED: Color = Color::rgb(149, 165, 166);
const COL_SCROLL_TRACK: Color = Color::rgb(24, 32, 42);
const COL_STATUS_BAR: Color = Color::rgb(20, 27, 36);

#[derive(Copy, Clone)]
struct TermTheme {
    name: &'static str,
    bg: Color,
    fg: Color,
    prompt: Color,
    accent: Color,
    muted: Color,
}

const THEMES: [TermTheme; 5] = [
    TermTheme {
        name: "Тёмная (по умолч.)",
        bg: Color::rgb(14, 19, 25),
        fg: Color::rgb(236, 240, 241),
        prompt: Color::rgb(46, 213, 115),
        accent: Color::rgb(26, 188, 156),
        muted: Color::rgb(149, 165, 166),
    },
    TermTheme {
        name: "Светлая",
        bg: Color::rgb(236, 240, 241),
        fg: Color::rgb(30, 39, 46),
        prompt: Color::rgb(39, 174, 96),
        accent: Color::rgb(41, 128, 185),
        muted: Color::rgb(127, 140, 141),
    },
    TermTheme {
        name: "Матрица",
        bg: Color::rgb(0, 10, 0),
        fg: Color::rgb(0, 255, 65),
        prompt: Color::rgb(0, 200, 0),
        accent: Color::rgb(0, 255, 65),
        muted: Color::rgb(0, 120, 0),
    },
    TermTheme {
        name: "Янтарь",
        bg: Color::rgb(20, 14, 0),
        fg: Color::rgb(255, 191, 0),
        prompt: Color::rgb(255, 165, 0),
        accent: Color::rgb(255, 215, 0),
        muted: Color::rgb(180, 120, 0),
    },
    TermTheme {
        name: "Океан",
        bg: Color::rgb(6, 18, 30),
        fg: Color::rgb(174, 214, 241),
        prompt: Color::rgb(52, 152, 219),
        accent: Color::rgb(26, 188, 156),
        muted: Color::rgb(93, 173, 226),
    },
];

#[derive(Clone)]
struct TermSpan {
    text: String,
    color: Color,
}

#[derive(Clone)]
struct TermLine {
    spans: Vec<TermSpan>,
    char_len: usize,
}

impl TermLine {
    fn new() -> Self {
        Self {
            spans: Vec::new(),
            char_len: 0,
        }
    }
}

struct TerminalState {
    lines: Vec<TermLine>,
    input: String,
    cmd_history: Vec<String>,
    history_pos: Option<usize>,
    scroll_offset: usize,
    scroll_target: usize,
    last_visible_rows: usize,
    cwd_inode: u16,
    current_color: Color,
    dirty: bool,
    theme: usize,
    settings_open: bool,
    last_area: Rect,
}

static TERM: IrqMutex<Option<TerminalState>> = IrqMutex::new(None);

/// Убирает старые строки пачкой, когда история превышает лимит с запасом.
/// Так не нужно сдвигать весь буфер при каждой новой строке.
fn trim_history(state: &mut TerminalState) {
    const SLACK: usize = 32;
    if state.lines.len() > MAX_HISTORY_LINES + SLACK {
        let extra = state.lines.len() - MAX_HISTORY_LINES;
        state.lines.drain(0..extra);
    }
}

fn push_text_unlocked(state: &mut TerminalState, text: &str, color: Color) {
    if state.lines.is_empty() {
        state.lines.push(TermLine::new());
    }

    for ch in text.chars() {
        if ch == '\n' {
            state.lines.push(TermLine::new());
            trim_history(state);
            continue;
        }

        if state
            .lines
            .last()
            .map(|l| l.char_len >= DEFAULT_TERM_COLS)
            .unwrap_or(false)
        {
            state.lines.push(TermLine::new());
            trim_history(state);
        }

        if let Some(last_line) = state.lines.last_mut() {
            if let Some(last_span) = last_line.spans.last_mut() {
                if last_span.color == color {
                    last_span.text.push(ch);
                } else {
                    let mut s = String::new();
                    s.push(ch);
                    last_line.spans.push(TermSpan { text: s, color });
                }
            } else {
                let mut s = String::new();
                s.push(ch);
                last_line.spans.push(TermSpan { text: s, color });
            }
            last_line.char_len += 1;
        }
    }
    state.scroll_offset = 0;
            state.scroll_target = 0;
    state.dirty = true;
}

pub fn print_colored(text: &str, color: Color) {
    let mut guard = TERM.lock();
    if let Some(ref mut state) = *guard {
        push_text_unlocked(state, text, color);
    }
}

pub fn println_colored(text: &str, color: Color) {
    let mut guard = TERM.lock();
    if let Some(ref mut state) = *guard {
        push_text_unlocked(state, text, color);
        push_text_unlocked(state, "\n", color);
    }
}

pub fn print(text: &str) {
    let color = {
        let guard = TERM.lock();
        guard
            .as_ref()
            .map(|s| s.current_color)
            .unwrap_or(COL_FG_DEFAULT)
    };
    print_colored(text, color);
}

pub fn println(text: &str) {
    let color = {
        let guard = TERM.lock();
        guard
            .as_ref()
            .map(|s| s.current_color)
            .unwrap_or(COL_FG_DEFAULT)
    };
    println_colored(text, color);
}

fn push_u64(s: &mut String, mut n: u64) {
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

pub fn print_u64(mut num: u64) {
    if num == 0 {
        print("0");
        return;
    }
    let mut buf = [0u8; 20];
    let mut i = 0;
    while num > 0 {
        buf[i] = b'0' + (num % 10) as u8;
        i += 1;
        num /= 10;
    }
    let mut s = String::with_capacity(i);
    while i > 0 {
        i -= 1;
        s.push(buf[i] as char);
    }
    print(&s);
}

fn print_hex(num: u64) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut s = String::from("0x");
    let mut started = false;
    let mut shift = 60i32;
    while shift >= 0 {
        let nibble = ((num >> shift) & 0xF) as usize;
        if nibble != 0 || started || shift == 0 {
            s.push(HEX[nibble] as char);
            started = true;
        }
        shift -= 4;
    }
    print(&s);
}

fn print_hex_u8(val: u8) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut s = String::with_capacity(2);
    s.push(HEX[(val >> 4) as usize] as char);
    s.push(HEX[(val & 0xF) as usize] as char);
    print(&s);
}

fn print_hex_u16(val: u16) {
    print_hex_u8((val >> 8) as u8);
    print_hex_u8((val & 0xFF) as u8);
}

fn parse_u32(s: &str) -> Option<u32> {
    let mut val = 0u32;
    if s.is_empty() {
        return None;
    }
    for b in s.bytes() {
        if !b.is_ascii_digit() {
            return None;
        }
        val = val.checked_mul(10)?.checked_add((b - b'0') as u32)?;
    }
    Some(val)
}

pub fn clear() {
    let mut guard = TERM.lock();
    if let Some(ref mut state) = *guard {
        state.lines.clear();
        state.lines.push(TermLine::new());
        state.scroll_offset = 0;
            state.scroll_target = 0;
        state.dirty = true;
    }
}

pub fn scroll_by(lines_delta: i32) {
    let mut guard = TERM.lock();
    if let Some(ref mut state) = *guard {
        let history_slots = state.last_visible_rows.saturating_sub(1);
        let max_scroll = state.lines.len().saturating_sub(history_slots);

        let new_target = if lines_delta < 0 {
            state.scroll_target.saturating_add((-lines_delta) as usize)
        } else {
            state.scroll_target.saturating_sub(lines_delta as usize)
        };

        let clamped = new_target.min(max_scroll);
        if clamped != state.scroll_target {
            state.scroll_target = clamped;
            state.dirty = true;
        }
    }
}

pub fn init() {
    let mut state = TerminalState {
        lines: Vec::new(),
        input: String::with_capacity(128),
        cmd_history: Vec::new(),
        history_pos: None,
        scroll_offset: 0,
        scroll_target: 0,
        last_visible_rows: 22,
        cwd_inode: ROOT_INODE,
        current_color: COL_FG_DEFAULT,
        dirty: true,
        theme: 0,
        settings_open: false,
        last_area: Rect::new(0, 0, 0, 0),
    };
    state.lines.push(TermLine::new());
    push_text_unlocked(&mut state, "LutumOS 64-bit Graphical Terminal\n", COL_FG_CYAN);
    push_text_unlocked(
        &mut state,
        "Alt+Shift: EN/RU | Up/Down: история команд | Колесо мыши: скролл\n\n",
        COL_FG_MUTED,
    );
    *TERM.lock() = Some(state);
}

pub fn handle_click(mx: i32, my: i32) -> bool {
    let area = {
        let guard = TERM.lock();
        match *guard {
            Some(ref s) => s.last_area,
            None => return false,
        }
    };
    if !area.contains(mx, my) {
        return false;
    }

    let status_bar = Rect::new(area.x + 1, area.y + area.h - 26, area.w - 2, 25);
    let settings_btn = Rect::new(status_bar.x + status_bar.w - 118, status_bar.y + 4, 106, 18);
    if settings_btn.contains(mx, my) {
        let mut guard = TERM.lock();
        if let Some(ref mut s) = *guard {
            s.settings_open = !s.settings_open;
            s.dirty = true;
        }
        return true;
    }

    // Если панель открыта — обрабатываем выбор темы и клик вне панели.
    let settings_open = {
        let guard = TERM.lock();
        guard.as_ref().map(|s| s.settings_open).unwrap_or(false)
    };
    if settings_open {
        let panel_w = 280i32;
        let panel_h = 36 + (THEMES.len() as i32) * 22 + 28;
        let panel = Rect::new(
            area.x + (area.w - panel_w) / 2,
            area.y + 16,
            panel_w,
            panel_h,
        );
        if !panel.contains(mx, my) {
            let mut guard = TERM.lock();
            if let Some(ref mut s) = *guard {
                s.settings_open = false;
                s.dirty = true;
            }
            return true;
        }
        for i in 0..THEMES.len() {
            let row = Rect::new(panel.x + 12, panel.y + 30 + (i as i32) * 22, panel.w - 24, 18);
            if row.contains(mx, my) {
                let mut guard = TERM.lock();
                if let Some(ref mut s) = *guard {
                    s.theme = i;
                    s.settings_open = false;
                    s.dirty = true;
                }
                return true;
            }
        }
        let close_btn = Rect::new(panel.x + panel.w - 74, panel.y + panel.h - 22, 62, 16);
        if close_btn.contains(mx, my) {
            let mut guard = TERM.lock();
            if let Some(ref mut s) = *guard {
                s.settings_open = false;
                s.dirty = true;
            }
            return true;
        }
        return true;
    }

    false
}

pub fn take_dirty() -> bool {
    let mut guard = TERM.lock();
    if let Some(ref mut state) = *guard {
        let d = state.dirty;
        state.dirty = false;
        return d;
    }
    false
}

pub fn handle_key_event(ev: KeyEvent) -> bool {
    match ev {
        KeyEvent::LayoutChanged(_) => {
            let mut guard = TERM.lock();
            if let Some(ref mut state) = *guard {
                state.dirty = true;
            }
            true
        }
        KeyEvent::ArrowUp => {
            let mut guard = TERM.lock();
            if let Some(ref mut state) = *guard {
                if state.cmd_history.is_empty() {
                    return false;
                }
                let next_idx = match state.history_pos {
                    None => state.cmd_history.len() - 1,
                    Some(idx) => idx.saturating_sub(1),
                };
                state.history_pos = Some(next_idx);
                state.input = state.cmd_history[next_idx].clone();
                state.scroll_offset = 0;
            state.scroll_target = 0;
                state.dirty = true;
                return true;
            }
            false
        }
        KeyEvent::ArrowDown => {
            let mut guard = TERM.lock();
            if let Some(ref mut state) = *guard {
                if let Some(idx) = state.history_pos {
                    if idx + 1 < state.cmd_history.len() {
                        let next_idx = idx + 1;
                        state.history_pos = Some(next_idx);
                        state.input = state.cmd_history[next_idx].clone();
                    } else {
                        state.history_pos = None;
                        state.input.clear();
                    }
                    state.scroll_offset = 0;
            state.scroll_target = 0;
                    state.dirty = true;
                    return true;
                }
            }
            false
        }
        KeyEvent::PageUp => {
            scroll_by(-6);
            true
        }
        KeyEvent::PageDown => {
            scroll_by(6);
            true
        }
        KeyEvent::Char('\n') => {
            let cmd = {
                let mut guard = TERM.lock();
                if let Some(ref mut state) = *guard {
                    let line = state.input.clone();
                    let cwd_path = lutumfs::get_dir_path(state.cwd_inode);
                    push_text_unlocked(state, "LutumOS:", COL_FG_GREEN);
                    push_text_unlocked(state, &cwd_path, COL_FG_CYAN);
                    push_text_unlocked(state, "> ", COL_FG_GREEN);
                    push_text_unlocked(state, &line, COL_FG_DEFAULT);
                    push_text_unlocked(state, "\n", COL_FG_DEFAULT);

                    if !line.trim().is_empty() {
                        let should_save = state
                            .cmd_history
                            .last()
                            .map(|last| last != &line)
                            .unwrap_or(true);
                        if should_save {
                            state.cmd_history.push(line.clone());
                            const SLACK: usize = 10;
                            if state.cmd_history.len() > MAX_CMD_HISTORY + SLACK {
                                let extra = state.cmd_history.len() - MAX_CMD_HISTORY;
                                state.cmd_history.drain(0..extra);
                            }
                        }
                    }

                    state.input.clear();
                    state.history_pos = None;
                    state.scroll_offset = 0;
            state.scroll_target = 0;
                    line
                } else {
                    return false;
                }
            };
            execute_command(&cmd);
            true
        }
        KeyEvent::Char('\x08') => {
            let mut guard = TERM.lock();
            if let Some(ref mut state) = *guard {
                if state.input.pop().is_some() {
                    state.dirty = true;
                    return true;
                }
            }
            false
        }
        KeyEvent::Char(ch) if !ch.is_control() => {
            let mut guard = TERM.lock();
            if let Some(ref mut state) = *guard {
                if state.input.chars().count() < 120 {
                    state.input.push(ch);
                    state.scroll_offset = 0;
            state.scroll_target = 0;
                    state.dirty = true;
                    return true;
                }
            }
            false
        }
        _ => false,
    }
}

pub fn draw_into(canvas: &mut Canvas, area: Rect, mx: i32, my: i32, blink_on: bool) {
    let mut guard = TERM.lock();
    let state = match *guard {
        Some(ref mut s) => s,
        None => return,
    };

    state.last_area = area;

    let status_h = 26;
    let text_area = Rect::new(area.x, area.y, area.w, area.h - status_h);
    let inner = text_area.inset(14, 12);

    let theme = THEMES[state.theme.min(THEMES.len() - 1)];

    // Плавный скролл: подтягиваем текущее смещение к целевому.
    let visible_rows_tmp = (inner.h / 18).max(1) as usize;
    let max_scroll_tmp = state.lines.len().saturating_sub(visible_rows_tmp.saturating_sub(1));
    if state.scroll_target > max_scroll_tmp {
        state.scroll_target = max_scroll_tmp;
    }
    if state.scroll_offset > max_scroll_tmp {
        state.scroll_offset = max_scroll_tmp;
    }
    if state.scroll_offset != state.scroll_target {
        let diff = state.scroll_target as isize - state.scroll_offset as isize;
        let step = if diff > 0 { diff.min(2) } else { diff.max(-2) };
        state.scroll_offset = (state.scroll_offset as isize + step) as usize;
        state.dirty = true;
    }
    let glyph_w = 8;
    let row_h = 18;

    // Фон терминала: мягкий градиент и лёгкая виньетка по краям.
    canvas.fill_gradient_v(text_area, theme.bg.lerp(Color::rgb(0, 0, 0), 40), theme.bg);
    canvas.fill_rect_alpha(
        Rect::new(text_area.x, text_area.y, text_area.w, 3),
        Color::rgb(255, 255, 255),
        12,
    );
    // Тонкая внутренняя рамка.
    canvas.draw_rounded_rect_outline(text_area, 6, 1, theme.muted.blend_over(theme.bg, 120));

    let visible_rows = (inner.h / row_h).max(1) as usize;
    state.last_visible_rows = visible_rows;
    let max_cols = ((inner.w - 10) / glyph_w).max(10) as usize;

    let total_history = state.lines.len();
    let show_prompt_row = state.scroll_offset == 0;
    let history_slots = if show_prompt_row {
        visible_rows.saturating_sub(1)
    } else {
        visible_rows
    };

    let end_idx = total_history.saturating_sub(state.scroll_offset);
    let start_idx = end_idx.saturating_sub(history_slots);

    let mut cur_y = inner.y;
    for line in &state.lines[start_idx..end_idx] {
        let mut cur_x = inner.x;
        let mut drawn_chars = 0usize;
        for span in &line.spans {
            for ch in span.text.chars() {
                if drawn_chars >= max_cols {
                    break;
                }
                canvas.draw_char(cur_x, cur_y, ch, span.color, 1);
                cur_x += glyph_w;
                drawn_chars += 1;
            }
        }
        cur_y += row_h;
    }

    if show_prompt_row {
        let cwd_path = lutumfs::get_dir_path(state.cwd_inode);
        let mut input_x = inner.x;
        let mut drawn = 0usize;

        for ch in "LutumOS:".chars() {
            if drawn >= max_cols { break; }
            canvas.draw_char(input_x, cur_y, ch, theme.prompt, 1);
            input_x += glyph_w;
            drawn += 1;
        }
        for ch in cwd_path.chars() {
            if drawn >= max_cols { break; }
            canvas.draw_char(input_x, cur_y, ch, theme.accent, 1);
            input_x += glyph_w;
            drawn += 1;
        }
        for ch in "> ".chars() {
            if drawn >= max_cols { break; }
            canvas.draw_char(input_x, cur_y, ch, theme.prompt, 1);
            input_x += glyph_w;
            drawn += 1;
        }

        let avail_input_chars = max_cols.saturating_sub(drawn);
        let input_chars = state.input.chars().count();
        let skip = input_chars.saturating_sub(avail_input_chars);
        for ch in state.input.chars().skip(skip) {
            canvas.draw_char(input_x, cur_y, ch, COL_FG_DEFAULT, 1);
            input_x += glyph_w;
        }

        if blink_on && input_x + glyph_w <= inner.x + inner.w - 4 {
            canvas.fill_rect(Rect::new(input_x, cur_y, 7, 14), COL_FG_GREEN);
        }
    }

    let max_scroll = total_history.saturating_sub(visible_rows.saturating_sub(1));
    if max_scroll > 0 {
        let track = Rect::new(text_area.x + text_area.w - 10, text_area.y + 8, 6, text_area.h - 16);
        canvas.fill_rounded_rect(track, 3, COL_SCROLL_TRACK);
        canvas.fill_rounded_rect_alpha(track, 3, Color::rgb(255, 255, 255), 8);

        let thumb_h = ((visible_rows * track.h as usize) / total_history.max(1)).max(20) as i32;
        let travel = (track.h - thumb_h).max(0);
        let thumb_y = track.y + travel - ((state.scroll_offset as i32 * travel) / max_scroll as i32);
        let thumb = Rect::new(track.x, thumb_y, 6, thumb_h);
        canvas.fill_rounded_rect(thumb, 3, theme.accent);
        canvas.fill_glow(thumb.x + 3, thumb.y + thumb_h / 2, 8, theme.accent, 60);
    }

    let status_bar = Rect::new(area.x + 1, area.y + area.h - status_h, area.w - 2, status_h - 1);
    canvas.fill_gradient_v(status_bar, Color::rgb(24, 34, 46), COL_STATUS_BAR);
    canvas.fill_rect(Rect::new(status_bar.x, status_bar.y, status_bar.w, 1), theme.accent.blend_over(COL_STATUS_BAR, 80));
    canvas.fill_rect(
        Rect::new(status_bar.x, status_bar.y, status_bar.w, 1),
        Color::rgb(38, 50, 65),
    );

    let lang_label = match keyboard::get_layout() {
        Layout::En => "Раскладка: EN (Alt+Shift)",
        Layout::Ru => "Раскладка: RU (Alt+Shift)",
    };
    canvas.draw_text(status_bar.x + 12, status_bar.y + 5, lang_label, theme.muted, 1);
    let theme_label = THEMES[state.theme.min(THEMES.len() - 1)].name;
    canvas.draw_text(
        status_bar.x + 12 + (lang_label.chars().count() as i32) * 8 + 12,
        status_bar.y + 5,
        theme_label,
        theme.accent,
        1,
    );

    // Кнопка «Параметры» справа в строке состояния.
    let settings_btn = Rect::new(status_bar.x + status_bar.w - 118, status_bar.y + 4, 106, 18);
    let settings_hover = settings_btn.contains(mx, my);
    let settings_bg = if state.settings_open {
        theme.accent
    } else if settings_hover {
        Color::rgb(46, 60, 78)
    } else {
        Color::rgb(34, 45, 58)
    };
    canvas.fill_rounded_rect(settings_btn, 4, settings_bg);
    canvas.draw_rounded_rect_outline(settings_btn, 4, 1, theme.accent);
    canvas.draw_text(
        settings_btn.x + 8,
        settings_btn.y + 2,
        "Параметры",
        if state.settings_open { theme.bg } else { theme.fg },
        1,
    );

    // Панель выбора темы.
    if state.settings_open {
        let panel_w = 280i32;
        let panel_h = 36 + (THEMES.len() as i32) * 22 + 28;
        let panel = Rect::new(
            area.x + (area.w - panel_w) / 2,
            area.y + 16,
            panel_w,
            panel_h,
        );
        canvas.fill_rounded_rect_alpha(panel, 8, Color::rgb(8, 12, 18), 235);
        canvas.draw_rounded_rect_outline(panel, 8, 1, theme.accent);
        canvas.draw_text(panel.x + 12, panel.y + 10, "Тема терминала", theme.fg, 1);
        for (i, th) in THEMES.iter().enumerate() {
            let row = Rect::new(panel.x + 12, panel.y + 30 + (i as i32) * 22, panel.w - 24, 18);
            let row_hover = row.contains(mx, my);
            let row_bg = if i == state.theme {
                theme.accent
            } else if row_hover {
                Color::rgb(34, 46, 60)
            } else {
                Color::rgb(24, 32, 42)
            };
            canvas.fill_rounded_rect(row, 4, row_bg);
            canvas.draw_text(
                row.x + 8,
                row.y + 2,
                th.name,
                if i == state.theme { theme.bg } else { theme.fg },
                1,
            );
        }
        let close_btn = Rect::new(panel.x + panel.w - 74, panel.y + panel.h - 22, 62, 16);
        canvas.fill_rounded_rect(close_btn, 4, Color::rgb(70, 34, 34));
        canvas.draw_text(close_btn.x + 8, close_btn.y + 1, "Закрыть", Color::rgb(255, 200, 200), 1);
    }

    if state.scroll_offset > 0 && status_bar.w > 340 {
        canvas.draw_text(
            status_bar.x + status_bar.w - 120,
            status_bar.y + 5,
            "[История вверх]",
            COL_FG_YELLOW,
            1,
        );
    }
}

fn execute_command(line: &str) {
    let args: Vec<&str> = line.split_whitespace().collect();
    if args.is_empty() {
        return;
    }

    match args[0] {
        "help" | "помощь" => {
            println_colored("Доступные команды LutumOS:", COL_FG_CYAN);
            println("  test        - Запустить все 21 тестов подсистем ядра");
            println("  ring3       - Запустить пользовательскую программу (ring 3 + syscalls)");
            println("  ls / cd / pwd / mkdir - Навигация по папкам LutumFS");
            println("  cat / touch / write / rm - Работа с файлами на диске");
            println("  df / mkfs / fsck - Статистика, форматирование и проверка LutumFS");
            println("  mmap        - Физическая карта памяти BIOS E820");
            println("  disks / nvme / lspci - Обзор дисков и устройств PCI");
            println("  mem / uptime / clear / about / reboot");
        }
        "ls" | "dir" => cmd_fs_ls(),
        "pwd" => cmd_fs_pwd(),
        "cd" => cmd_fs_cd(&args),
        "mkdir" => cmd_fs_mkdir(&args),
        "cat" => cmd_fs_cat(&args),
        "touch" => cmd_fs_touch(&args),
        "write" => cmd_fs_write(line),
        "rm" | "del" => cmd_fs_rm(&args),
        "df" => cmd_fs_df(),
        "mkfs" => cmd_fs_mkfs(),
        "fsck" => cmd_fs_fsck(),
        "date" => {
            if let Some(t) = crate::rtc::read_time() {
                let mut s = alloc::string::String::new();
                push_u64(&mut s, t.day as u64);
                s.push('.');
                push_u64(&mut s, t.month as u64);
                s.push('.');
                push_u64(&mut s, t.year as u64);
                s.push(' ');
                push_u64(&mut s, t.hour as u64);
                s.push(':');
                if t.minute < 10 { s.push('0'); }
                push_u64(&mut s, t.minute as u64);
                s.push(':');
                if t.second < 10 { s.push('0'); }
                push_u64(&mut s, t.second as u64);
                println_colored(&s, COL_FG_CYAN);
            } else {
                println_colored("RTC недоступны", COL_FG_RED);
            }
        }
        "theme" => {
            let args: Vec<&str> = line.split_whitespace().collect();
            if args.len() == 1 {
                println_colored("Доступные темы:", COL_FG_CYAN);
                for (i, th) in THEMES.iter().enumerate() {
                    let mut s = alloc::string::String::new();
                    push_u64(&mut s, i as u64);
                    s.push_str("  ");
                    s.push_str(th.name);
                    println(&s);
                }
                println_colored("Использование: theme <номер>", COL_FG_MUTED);
            } else if let Ok(n) = args[1].parse::<usize>() {
                if n < THEMES.len() {
                    let mut guard = TERM.lock();
                    if let Some(ref mut s) = *guard {
                        s.theme = n;
                        s.dirty = true;
                    }
                    let name = THEMES[n].name;
                    drop(guard);
                    let mut msg = alloc::string::String::from("Тема изменена: ");
                    msg.push_str(name);
                    println_colored(&msg, COL_FG_GREEN);
                } else {
                    println_colored("Неверный номер темы", COL_FG_RED);
                }
            } else {
                println_colored("Использование: theme <номер>", COL_FG_RED);
            }
        }
        "whoami" => {
            println_colored("LutumOS user", COL_FG_CYAN);
        }
        "mmap" => print_e820_map(),
        "disks" | "lsblk" => print_ata_drives(),
        "diskread" => cmd_disk_read(&args),
        "nvme" => print_nvme_drives(),
        "nvmeread" => cmd_nvme_read(&args),
        "history" => {
            let history_copy: Vec<String> = {
                let guard = TERM.lock();
                guard
                    .as_ref()
                    .map(|s| s.cmd_history.clone())
                    .unwrap_or_default()
            };
            for (idx, item) in history_copy.iter().enumerate() {
                print("  ");
                print_u64((idx + 1) as u64);
                print(": ");
                println(item);
            }
        }
        "test" => run_self_tests(),
        "ring3" | "user" => {
            println_colored("[ring3] Запуск пользовательской программы (ring 3)...", COL_FG_CYAN);
            let code = crate::user::run_demo();
            if code == 0 {
                println_colored("[ring3] Программа завершилась с кодом 0.", COL_FG_GREEN);
            } else {
                print("[ring3] Код возврата: ");
                print_u64(code as u64);
                println("");
            }
        }
        "lspci" => {
            let devices = pci::scan_bus();
            print_colored("Найдено устройств PCI: ", COL_FG_CYAN);
            print_u64(devices.len() as u64);
            println("");

            for dev in devices {
                print_hex_u8(dev.bus);
                print(":");
                print_hex_u8(dev.slot);
                print(".");
                print_u64(dev.func as u64);
                print(" [");
                print_hex_u16(dev.vendor_id);
                print(":");
                print_hex_u16(dev.device_id);
                print("] ");
                print_colored(dev.vendor_name(), COL_FG_YELLOW);
                print(" - ");
                println(dev.class_name());
            }
        }
        "echo" => {
            for (i, word) in args.iter().skip(1).enumerate() {
                if i > 0 {
                    print(" ");
                }
                print(word);
            }
            println("");
        }
        "clear" => clear(),
        "uptime" => {
            print("Время работы (Uptime): ");
            print_u64(timer::get_seconds());
            print("с (");
            print_u64(timer::get_ticks());
            println(" тиков @ 100Hz)");
        }
        "mem" => {
            let (total_kb, used_kb, free_kb) = pmm::stats_kb();
            println_colored("Физическая память (Bitmap PMM):", COL_FG_CYAN);
            print("  Всего:     "); print_u64(total_kb); println(" KB");
            print("  Занято:    "); print_u64(used_kb);  println(" KB");
            print("  Свободно:  "); print_u64(free_kb);  println(" KB");

            let (heap_total, heap_used, heap_free) = ALLOCATOR.stats_bytes();
            println_colored("Куча ядра (#[global_allocator]):", COL_FG_CYAN);
            print("  Всего:     "); print_u64(heap_total as u64); println(" B");
            print("  Занято:    "); print_u64(heap_used as u64);  println(" B");
            print("  Свободно:  "); print_u64(heap_free as u64);  println(" B");
        }
        "about" => {
            println_colored("LutumOS v2.0 (x86-64 Long Mode | LutumFS v2 + Explorer)", COL_FG_CYAN);
            println("E820 PMM | 4-Level VMM | ATA LBA48 | PCIe NVMe | LutumFS v2");
        }
        "reboot" => {
            println_colored("Перезагрузка системы...", COL_FG_YELLOW);
            unsafe {
                while (inb(0x64) & 0x02) != 0 {}
                outb(0x64, 0xFE);
            }
        }
        other => {
            print_colored("Неизвестная команда: ", COL_FG_RED);
            println(other);
            println("Введите 'help' для списка доступных команд.");
        }
    }
}

fn get_cwd() -> u16 {
    TERM.lock().as_ref().map(|s| s.cwd_inode).unwrap_or(ROOT_INODE)
}

fn cmd_fs_pwd() {
    let path = lutumfs::get_dir_path(get_cwd());
    println_colored(&path, COL_FG_CYAN);
}

fn cmd_fs_cd(args: &[&str]) {
    let target = args.get(1).copied().unwrap_or("/");
    let cwd = get_cwd();
    match lutumfs::resolve_dir_path(cwd, target) {
        Ok(new_id) => {
            if let Some(ref mut s) = *TERM.lock() {
                s.cwd_inode = new_id;
            }
            let path = lutumfs::get_dir_path(new_id);
            print_colored("Текущая папка: ", COL_FG_MUTED);
            println_colored(&path, COL_FG_CYAN);
        }
        Err(e) => {
            print_colored("Ошибка cd: ", COL_FG_RED);
            println(e);
        }
    }
}

fn cmd_fs_mkdir(args: &[&str]) {
    let name = match args.get(1) {
        Some(n) => *n,
        None => {
            println_colored("Использование: mkdir <имя_папки>", COL_FG_YELLOW);
            return;
        }
    };
    match lutumfs::create_dir_in(get_cwd(), name) {
        Ok(_) => {
            explorer::refresh();
            print_colored("Создана папка: ", COL_FG_GREEN);
            println(name);
        }
        Err(e) => {
            print_colored("Ошибка mkdir: ", COL_FG_RED);
            println(e);
        }
    }
}

fn cmd_fs_ls() {
    let cwd = get_cwd();
    let path = lutumfs::get_dir_path(cwd);
    match lutumfs::list_dir(cwd) {
        Ok(entries) => {
            print_colored("Содержимое ", COL_FG_CYAN);
            print_colored(&path, COL_FG_CYAN);
            println_colored(":", COL_FG_CYAN);
            if entries.is_empty() {
                println_colored("  <папка пуста>", COL_FG_MUTED);
                return;
            }
            for e in entries {
                if e.kind == EntryKind::Dir {
                    print_colored("  [DIR]  ", COL_FG_YELLOW);
                    println_colored(&e.name, COL_FG_YELLOW);
                } else {
                    print("  [FILE] ");
                    print_colored(&e.name, COL_FG_GREEN);
                    print("  (");
                    print_u64(e.size as u64);
                    println(" Б)");
                }
            }
        }
        Err(e) => {
            print_colored("Ошибка LutumFS: ", COL_FG_RED);
            println(e);
        }
    }
}

fn cmd_fs_cat(args: &[&str]) {
    let name = match args.get(1) {
        Some(n) => *n,
        None => {
            println_colored("Использование: cat <имя_файла>", COL_FG_YELLOW);
            return;
        }
    };
    match lutumfs::read_file_in(get_cwd(), name) {
        Ok(data) => {
            if data.is_empty() {
                println_colored("<пустой файл>", COL_FG_MUTED);
                return;
            }
            match core::str::from_utf8(&data) {
                Ok(text) => println(text),
                Err(_) => {
                    print_colored("<бинарный файл, байт: ", COL_FG_MUTED);
                    print_u64(data.len() as u64);
                    println_colored(">", COL_FG_MUTED);
                }
            }
        }
        Err(e) => {
            print_colored("Ошибка чтения: ", COL_FG_RED);
            println(e);
        }
    }
}

fn cmd_fs_touch(args: &[&str]) {
    let name = match args.get(1) {
        Some(n) => *n,
        None => {
            println_colored("Использование: touch <имя_файла>", COL_FG_YELLOW);
            return;
        }
    };
    match lutumfs::write_file_in(get_cwd(), name, b"") {
        Ok(()) => {
            explorer::refresh();
            print_colored("Создан файл: ", COL_FG_GREEN);
            println(name);
        }
        Err(e) => {
            print_colored("Ошибка создания: ", COL_FG_RED);
            println(e);
        }
    }
}

fn cmd_fs_write(raw_line: &str) {
    let trimmed = raw_line.trim();
    let rest = match trimmed.strip_prefix("write") {
        Some(r) => r.trim_start(),
        None => return,
    };
    let mut split_idx = None;
    for (i, ch) in rest.char_indices() {
        if ch.is_whitespace() {
            split_idx = Some(i);
            break;
        }
    }
    let (name, content) = match split_idx {
        Some(idx) => (&rest[..idx], rest[idx..].trim_start()),
        None => (rest, ""),
    };
    if name.is_empty() {
        println_colored("Использование: write <имя_файла> <текст>", COL_FG_YELLOW);
        return;
    }
    match lutumfs::write_file_in(get_cwd(), name, content.as_bytes()) {
        Ok(()) => {
            explorer::refresh();
            print_colored("Записано на диск в '", COL_FG_GREEN);
            print(name);
            print_colored("' (", COL_FG_GREEN);
            print_u64(content.len() as u64);
            println_colored(" Б)", COL_FG_GREEN);
        }
        Err(e) => {
            print_colored("Ошибка записи: ", COL_FG_RED);
            println(e);
        }
    }
}

fn cmd_fs_rm(args: &[&str]) {
    let name = match args.get(1) {
        Some(n) => *n,
        None => {
            println_colored("Использование: rm <имя_файла_или_папки>", COL_FG_YELLOW);
            return;
        }
    };
    match lutumfs::remove_entry_in(get_cwd(), name) {
        Ok(()) => {
            explorer::refresh();
            print_colored("Удалено: ", COL_FG_GREEN);
            println(name);
        }
        Err(e) => {
            print_colored("Ошибка удаления: ", COL_FG_RED);
            println(e);
        }
    }
}

fn cmd_fs_df() {
    match lutumfs::stats() {
        Ok(st) => {
            println_colored("Файловая система LutumFS v3.0:", COL_FG_CYAN);
            print("  Диск:      Disk #"); print_u64(st.drive_idx as u64); println("");
            print("  Всего:     "); print_u64(st.total_kb); println(" KB");
            print("  Занято:    "); print_u64(st.used_kb); println(" KB");
            print("  Свободно:  "); print_u64(st.free_kb); println(" KB");
            print("  Папок:     "); print_u64(st.dir_count as u64); println("");
            print("  Файлов:    "); print_u64(st.file_count as u64);
            print(" / "); print_u64(st.max_files as u64); println("");
        }
        Err(e) => {
            print_colored("Ошибка LutumFS: ", COL_FG_RED);
            println(e);
        }
    }
}

fn cmd_fs_mkfs() {
    match lutumfs::format() {
        Ok(()) => {
            if let Some(ref mut s) = *TERM.lock() {
                s.cwd_inode = ROOT_INODE;
            }
            explorer::refresh();
            println_colored("Диск отформатирован в LutumFS v3.0 (/System, /Users, /Docs)!", COL_FG_GREEN);
        }
        Err(e) => {
            print_colored("Ошибка форматирования: ", COL_FG_RED);
            println(e);
        }
    }
}

fn cmd_fs_fsck() {
    match lutumfs::fsck() {
        Ok(()) => {
            explorer::refresh();
            println_colored("Проверка LutumFS завершена: битовая карта восстановлена.", COL_FG_GREEN);
        }
        Err(e) => {
            print_colored("Ошибка проверки: ", COL_FG_RED);
            println(e);
        }
    }
}

fn print_e820_map() {
    let regions = pmm::get_e820_regions();
    print_colored("Физическая карта памяти BIOS E820 (регионов: ", COL_FG_CYAN);
    print_u64(regions.len() as u64);
    println_colored("):", COL_FG_CYAN);

    for (idx, reg) in regions.iter().enumerate() {
        print("  #");
        print_u64(idx as u64);
        print(": ");
        print_hex(reg.base);
        print(" - ");
        print_hex(reg.base.saturating_add(reg.length));
        print(" (");
        print_u64(reg.length / 1024);
        print(" KB) -> ");
        let col = if reg.region_type == 1 { COL_FG_GREEN } else { COL_FG_YELLOW };
        println_colored(reg.type_name(), col);
    }
}

fn print_ata_drives() {
    let drives = ata::list_drives();
    if drives.is_empty() {
        println_colored("Накопители ATA PIO не обнаружены.", COL_FG_RED);
        return;
    }

    print_colored("Обнаруженные диски ATA PIO (", COL_FG_CYAN);
    print_u64(drives.len() as u64);
    println_colored("):", COL_FG_CYAN);

    for d in drives {
        print("  [Disk #");
        print_u64(d.index as u64);
        print("] ");
        print_colored(d.channel_name, COL_FG_YELLOW);
        print(": ");
        print(&d.model);
        print(" — ");
        print_u64(d.size_mb);
        print(" MB (");
        print_u64(d.sectors);
        println(" секторов)");
    }
}

fn cmd_disk_read(args: &[&str]) {
    let drive_idx = args.get(1).and_then(|s| parse_u32(s)).unwrap_or(0) as usize;
    let lba = args.get(2).and_then(|s| parse_u32(s)).unwrap_or(0) as u64;

    let mut buf = [0u8; 512];
    match ata::read_sectors(drive_idx, lba, 1, &mut buf) {
        Ok(()) => {
            print_colored("Сектор LBA ", COL_FG_CYAN);
            print_u64(lba);
            print_colored(" с диска #", COL_FG_CYAN);
            print_u64(drive_idx as u64);
            println_colored(" (первые 64 байта):", COL_FG_CYAN);

            for row in 0..4 {
                print("  ");
                for col in 0..16 {
                    print_hex_u8(buf[row * 16 + col]);
                    print(" ");
                }
                println("");
            }
        }
        Err(e) => {
            print_colored("Ошибка чтения диска: ", COL_FG_RED);
            println(e);
        }
    }
}

fn print_nvme_drives() {
    let drives = nvme::list_drives();
    if drives.is_empty() {
        println_colored("Контроллеры PCIe NVMe SSD не обнаружены.", COL_FG_RED);
        return;
    }
    print_colored("Обнаруженные PCIe NVMe SSD (", COL_FG_CYAN);
    print_u64(drives.len() as u64);
    println_colored("):", COL_FG_CYAN);
    for d in drives {
        print("  [NVMe #");
        print_u64(d.index as u64);
        print("] PCI ");
        print_hex_u8(d.pci_bus);
        print(":");
        print_hex_u8(d.pci_slot);
        print(".");
        print_u64(d.pci_func as u64);
        print(" | ");
        print_colored(&d.model, COL_FG_YELLOW);
        if !d.serial.is_empty() {
            print(" (SN: ");
            print(&d.serial);
            print(")");
        }
        print(" — ");
        print_u64(d.size_gb);
        print(" GB (");
        print_u64(d.sectors);
        print(" блоков по ");
        print_u64(d.block_size as u64);
        println(" B)");
    }
}

fn cmd_nvme_read(args: &[&str]) {
    let lba = args.get(1).and_then(|s| parse_u32(s)).unwrap_or(0) as u64;
    let mut buf = [0u8; 512];
    match nvme::read_sector(lba, &mut buf) {
        Ok(()) => {
            print_colored("NVMe DMA LBA ", COL_FG_CYAN);
            print_u64(lba);
            println_colored(" (первые 64 байта):", COL_FG_CYAN);
            for row in 0..4 {
                print("  ");
                for col in 0..16 {
                    print_hex_u8(buf[row * 16 + col]);
                    print(" ");
                }
                println("");
            }
        }
        Err(e) => {
            print_colored("Ошибка NVMe DMA: ", COL_FG_RED);
            println(e);
        }
    }
}

#[repr(C, packed)]
struct DescriptorTableReg {
    limit: u16,
    base: u64,
}

fn print_test_status(passed: bool) {
    if passed {
        println_colored("[PASS]", COL_FG_GREEN);
    } else {
        println_colored("[FAIL]", COL_FG_RED);
    }
}

pub fn run_self_tests() {
    println_colored("Запуск самодиагностики ядра LutumOS...", COL_FG_CYAN);
    let mut passed = 0u64;
    let total = 21u64;

    print("  1. CPU Long Mode, Paging & IF   ... ");
    let r1 = {
        let (cr0, cr4, rflags): (u64, u64, u64);
        unsafe {
            asm!("mov {}, cr0", out(reg) cr0, options(nomem, nostack));
            asm!("mov {}, cr4", out(reg) cr4, options(nomem, nostack));
            asm!("pushfq; pop {}", out(reg) rflags, options(nomem));
        }
        (cr0 & (1 << 31)) != 0
            && (cr4 & (1 << 5)) != 0
            && (rflags & (1 << 9)) != 0
            && core::mem::size_of::<usize>() == 8
    };
    if r1 { passed += 1; }
    print_test_status(r1);

    print("  2. 64-bit GDT & TSS (SGDT/STR)  ... ");
    let r2 = {
        let mut gdtr = DescriptorTableReg { limit: 0, base: 0 };
        let tr: u16;
        unsafe {
            asm!("sgdt [{}]", in(reg) &mut gdtr, options(nostack));
            asm!("str {:x}", out(reg) tr, options(nomem, nostack));
        }
        let limit = gdtr.limit;
        let base = gdtr.base;
        limit == 55 && base >= 0x10000 && tr == gdt::TSS_SEL
    };
    if r2 { passed += 1; }
    print_test_status(r2);

    print("  3. 64-bit IDT Register (SIDT)   ... ");
    let r3 = {
        let mut idtr = DescriptorTableReg { limit: 0, base: 0 };
        unsafe {
            asm!("sidt [{}]", in(reg) &mut idtr, options(nostack));
        }
        let limit = idtr.limit;
        let base = idtr.base;
        limit == (256 * 16 - 1) && base >= 0x10000
    };
    if r3 { passed += 1; }
    print_test_status(r3);

    print("  4. PIT Timer Hardware IRQ 0     ... ");
    let r4 = {
        let start = timer::get_ticks();
        let mut spins = 0u64;
        while timer::get_ticks() < start + 3 && spins < 50_000_000 {
            unsafe { asm!("hlt", options(nomem, nostack)); }
            spins += 1;
        }
        timer::get_ticks() >= start + 3
    };
    if r4 { passed += 1; }
    print_test_status(r4);

    print("  5. Bitmap PMM Alloc/Free & R/W  ... ");
    let r5 = {
        let (_, _, before) = pmm::stats_kb();
        if let (Some(f1), Some(f2)) = (pmm::alloc_frame(), pmm::alloc_frame()) {
            let ok = f1 >= 0x200000 && f1 != f2 && unsafe {
                core::ptr::write_volatile(f1 as *mut u64, 0xDEADBEEFCAFEBABE);
                core::ptr::read_volatile(f1 as *const u64) == 0xDEADBEEFCAFEBABE
            };
            pmm::free_frame(f1);
            pmm::free_frame(f2);
            let (_, _, after) = pmm::stats_kb();
            ok && before == after
        } else {
            false
        }
    };
    if r5 { passed += 1; }
    print_test_status(r5);

    print("  6. Kernel Heap (Box/Vec/String) ... ");
    let r6 = {
        let b = Box::new(0xCAFEBABEu64);
        let mut v = Vec::new();
        for i in 0..128u64 { v.push(i * 2); }
        let mut s = String::from("Lutum");
        s.push_str("OS");
        *b == 0xCAFEBABE && v.len() == 128 && v[127] == 254 && s == "LutumOS"
    };
    if r6 { passed += 1; }
    print_test_status(r6);

    print("  7. PCI Bus Enumeration (0xCF8)  ... ");
    let r7 = {
        let devs = pci::scan_bus();
        !devs.is_empty() && devs.iter().any(|d| d.bus == 0 && d.slot == 0)
    };
    if r7 { passed += 1; }
    print_test_status(r7);

    print("  8. Slice & Memory Ops           ... ");
    let r8 = {
        let mut buf = [0u8; 64];
        for (i, b) in buf.iter_mut().enumerate() { *b = i as u8; }
        let mut copy = [0u8; 64];
        copy.copy_from_slice(&buf);
        copy == buf
    };
    if r8 { passed += 1; }
    print_test_status(r8);

    print("  9. BIOS E820 Physical Memory Map ... ");
    let r9 = {
        let regions = pmm::get_e820_regions();
        !regions.is_empty() && regions.iter().any(|r| r.region_type == 1 && r.length > 0)
    };
    if r9 { passed += 1; }
    print_test_status(r9);

    print(" 10. 4-Level VMM 4KB Mapping (CR3)  ... ");
    let r10 = {
        if let Some(phys_frame) = pmm::alloc_frame() {
            let test_virt = 0x1_0001_0000u64;
            let mapped = vmm::map_page(test_virt, phys_frame, vmm::PAGE_WRITABLE);
            let translated = vmm::virt_to_phys(test_virt) == Some(phys_frame);
            let rw_ok = if mapped && translated {
                unsafe {
                    let vptr = test_virt as *mut u64;
                    core::ptr::write_volatile(vptr, 0xABCD_1234_5678_9EF0);
                    core::ptr::read_volatile(phys_frame as *const u64) == 0xABCD_1234_5678_9EF0
                }
            } else {
                false
            };
            let unmapped = vmm::unmap_page(test_virt) == Some(phys_frame);
            let gone = vmm::virt_to_phys(test_virt).is_none();
            pmm::free_frame(phys_frame);
            mapped && translated && rw_ok && unmapped && gone
        } else {
            false
        }
    };
    if r10 { passed += 1; }
    print_test_status(r10);

    print(" 11. ATA PIO Disk Detect & Read   ... ");
    let r11 = {
        let drives = ata::list_drives();
        if !drives.is_empty() {
            let mut sector = [0u8; 512];
            ata::read_sectors(0, 0, 1, &mut sector).is_ok()
        } else {
            false
        }
    };
    if r11 { passed += 1; }
    print_test_status(r11);

    print(" 12. ATA LBA48 Addressing Support ... ");
    let r12 = {
        let drives = ata::list_drives();
        !drives.is_empty() && drives.iter().all(|d| d.sectors > 0)
    };
    if r12 { passed += 1; }
    print_test_status(r12);

    print(" 13. PCIe NVMe SSD Detect & DMA   ... ");
    let r13 = {
        let nvmes = nvme::list_drives();
        if !nvmes.is_empty() {
            // Повторяем чтение несколько раз: контроллер может быть не готов сразу.
            let mut ok = false;
            for _ in 0..10 {
                let mut sec = [0u8; 512];
                if nvme::read_sector(0, &mut sec).is_ok() {
                    ok = true;
                    break;
                }
                crate::sched::yield_now();
            }
            ok
        } else {
            false
        }
    };
    if r13 { passed += 1; }
    print_test_status(r13);

    print(" 14. LutumFS Disk File R/W/Del    ... ");
    let r14 = {
        let probe_name = "__selftest__.tmp";
        let payload = b"LutumFS_Persistent_Block_Test_OK";
        let w_ok = lutumfs::write_file_in(ROOT_INODE, probe_name, payload).is_ok();
        let r_ok = match lutumfs::read_file_in(ROOT_INODE, probe_name) {
            Ok(data) => data.as_slice() == payload,
            Err(_) => false,
        };
        let d_ok = lutumfs::remove_entry_in(ROOT_INODE, probe_name).is_ok();
        w_ok && r_ok && d_ok
    };
    if r14 { passed += 1; }
    print_test_status(r14);

    print(" 15. LutumFS Nested Directories   ... ");
    let r15 = {
        let dir_ok = lutumfs::create_dir_in(ROOT_INODE, "__testdir__").is_ok();
        let file_ok = lutumfs::write_file_in(ROOT_INODE, "__testdir__/sub.txt", b"nested_ok").is_ok();
        let read_ok = match lutumfs::read_file_in(ROOT_INODE, "__testdir__/sub.txt") {
            Ok(d) => d.as_slice() == b"nested_ok",
            Err(_) => false,
        };
        let del_f = lutumfs::remove_entry_in(ROOT_INODE, "__testdir__/sub.txt").is_ok();
        let del_d = lutumfs::remove_entry_in(ROOT_INODE, "__testdir__").is_ok();
        dir_ok && file_ok && read_ok && del_f && del_d
    };
    if r15 { passed += 1; }
    print_test_status(r15);

    print(" 16. LutumFS Большой файл (косв. блок) ... ");
    let r16 = {
        let probe_name = "__selftest_big__.tmp";
        let big_len = 300 * 1024usize; // 300 КБ: нужно больше 12 прямых блоков
        let before_free = lutumfs::stats().map(|s| s.free_kb).unwrap_or(0);
        let mut payload = alloc::vec![0u8; big_len];
        for (i, b) in payload.iter_mut().enumerate() {
            *b = ((i * 31 + (i >> 8)) & 0xFF) as u8;
        }
        let w_ok = lutumfs::write_file_in(ROOT_INODE, probe_name, &payload).is_ok();
        let r_ok = match lutumfs::read_file_in(ROOT_INODE, probe_name) {
            Ok(data) => data.len() == big_len && data == payload,
            Err(_) => false,
        };
        let d_ok = lutumfs::remove_entry_in(ROOT_INODE, probe_name).is_ok();
        let after_free = lutumfs::stats().map(|s| s.free_kb).unwrap_or(0);
        w_ok && r_ok && d_ok && after_free == before_free
    };
    if r16 { passed += 1; }
    print_test_status(r16);

    print(" 17. Куча: нет утечки размера     ... ");
    let r17 = {
        let (_, used_before, _) = heap::ALLOCATOR.stats_bytes();
        for _ in 0..64u64 {
            let mut v: Vec<u64> = Vec::new();
            for i in 0..37u64 { v.push(i); }
            let b = Box::new(0x1234u64);
            let s = String::from("heap accounting check");
            core::hint::black_box((&v, &b, &s));
        }
        let (_, used_after, _) = heap::ALLOCATOR.stats_bytes();
        used_before == used_after
    };
    if r17 { passed += 1; }
    print_test_status(r17);

    print(" 18. memcpy/memmove/memset/memcmp  ... ");
    let r18 = {
        let mut src = [0u8; 48];
        for (i, b) in src.iter_mut().enumerate() { *b = i as u8; }
        let mut dst = [0u8; 48];
        unsafe {
            ptr::copy_nonoverlapping(src.as_ptr(), dst.as_mut_ptr(), 48);
        }
        let copy_ok = dst == src;
        // Перекрытие: сдвиг вправо на 8 байт
        unsafe {
            ptr::copy(src.as_ptr(), src.as_mut_ptr().add(8), 32);
        }
        let mut move_ok = true;
        for (offset, i) in (8..40).enumerate() { if src[i] != offset as u8 { move_ok = false; } }
        unsafe {
            ptr::write_bytes(dst.as_mut_ptr(), 0xAB, 16);
        }
        let set_ok = dst[..16].iter().all(|&b| b == 0xAB) && dst[16] == 16;
        let cmp_ok = unsafe {
            crate::memcmp(src.as_ptr(), src.as_ptr(), 48) == 0
                && crate::memcmp([1u8, 2, 3].as_ptr(), [1u8, 2, 4].as_ptr(), 3) < 0
        };
        copy_ok && move_ok && set_ok && cmp_ok
    };
    if r18 { passed += 1; }
    print_test_status(r18);

    print(" 19. Ring 3, syscalls               ... ");
    let r19 = {
        let code = crate::user::run_demo();
        let file_ok = lutumfs::read_file_in(ROOT_INODE, "/Users/from_ring3.txt")
            .map(|d| d.starts_with(b"Hello from ring 3!"))
            .unwrap_or(false);
        let kernel_supervisor_only = vmm::virt_flags(0x10000)
            .map(|f| (f & vmm::PAGE_USER) == 0)
            .unwrap_or(false);
        let user_page_ok = vmm::virt_flags(crate::user::USER_BASE)
            .map(|f| (f & vmm::PAGE_USER) != 0)
            .unwrap_or(false);
        code == 0 && file_ok && kernel_supervisor_only && user_page_ok
    };
    if r19 { passed += 1; }
    print_test_status(r19);

    print(" 20. Планировщик: spawn/yield/count ... ");
    let r20 = {
        let before = crate::sched::task_count();
        // Запускаем задачу, которая сразу завершается yield-циклом.
        crate::sched::spawn(|| loop { crate::sched::yield_now(); });
        let after = crate::sched::task_count();
        after == before + 1
    };
    if r20 { passed += 1; }
    print_test_status(r20);

    print(" 21. Планировщик: sleep будит задачу ... ");
    let r21 = {
        let start = crate::sched::get_ticks();
        crate::sched::sleep(3);
        let elapsed = crate::sched::get_ticks().saturating_sub(start);
        elapsed >= 3
    };
    if r21 { passed += 1; }
    print_test_status(r21);

    print("Итог: ");
    let res_col = if passed == total { COL_FG_GREEN } else { COL_FG_RED };
    print_u64(passed);
    print("/");
    print_u64(total);
    println_colored(" тестов пройдено.", res_col);
}
