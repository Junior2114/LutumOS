//! Терминал: состояние, буфер строк и темы оформления.

use crate::graphics::{Color, Rect};
use crate::sync::IrqMutex;
use alloc::string::String;
use alloc::vec::Vec;

const DEFAULT_TERM_COLS: usize = 78;
const MAX_HISTORY_LINES: usize = 300;
pub(super) const MAX_CMD_HISTORY: usize = 50;

pub const COL_FG_DEFAULT: Color = Color::rgb(236, 240, 241);
pub const COL_FG_GREEN: Color = Color::rgb(46, 213, 115);
pub const COL_FG_CYAN: Color = Color::rgb(26, 188, 156);
pub const COL_FG_YELLOW: Color = Color::rgb(241, 196, 15);
pub const COL_FG_RED: Color = Color::rgb(255, 107, 107);
pub const COL_FG_MUTED: Color = Color::rgb(149, 165, 166);
pub(super) const COL_SCROLL_TRACK: Color = Color::rgb(24, 32, 42);
pub(super) const COL_STATUS_BAR: Color = Color::rgb(20, 27, 36);

#[derive(Copy, Clone)]
pub(super) struct TermTheme {
    pub(super) name: &'static str,
    pub(super) bg: Color,
    pub(super) fg: Color,
    pub(super) prompt: Color,
    pub(super) accent: Color,
    pub(super) muted: Color,
}

pub(super) const THEMES: [TermTheme; 5] = [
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
pub(super) struct TermSpan {
    pub(super) text: String,
    pub(super) color: Color,
}

#[derive(Clone)]
pub(super) struct TermLine {
    pub(super) spans: Vec<TermSpan>,
    pub(super) char_len: usize,
}

impl TermLine {
    pub(super) fn new() -> Self {
        Self {
            spans: Vec::new(),
            char_len: 0,
        }
    }
}

pub(super) struct TerminalState {
    pub(super) lines: Vec<TermLine>,
    pub(super) input: String,
    pub(super) cmd_history: Vec<String>,
    pub(super) history_pos: Option<usize>,
    pub(super) scroll_offset: usize,
    pub(super) scroll_target: usize,
    pub(super) last_visible_rows: usize,
    pub(super) cwd_inode: u16,
    pub(super) current_color: Color,
    pub(super) dirty: bool,
    pub(super) theme: usize,
    pub(super) settings_open: bool,
    pub(super) last_area: Rect,
}

pub(super) static TERM: IrqMutex<Option<TerminalState>> = IrqMutex::new(None);

/// Убирает старые строки пачкой, когда история превышает лимит с запасом.
/// Так не нужно сдвигать весь буфер при каждой новой строке.
pub(super) fn trim_history(state: &mut TerminalState) {
    const SLACK: usize = 32;
    if state.lines.len() > MAX_HISTORY_LINES + SLACK {
        let extra = state.lines.len() - MAX_HISTORY_LINES;
        state.lines.drain(0..extra);
    }
}

pub(super) fn push_text_unlocked(state: &mut TerminalState, text: &str, color: Color) {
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
