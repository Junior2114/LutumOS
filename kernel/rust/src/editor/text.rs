//! Блокнот: работа с текстом и курсором.

use super::state::*;
use alloc::string::String;

pub(super) fn push_u64(s: &mut String, mut n: u64) {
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

pub(super) fn prev_boundary(s: &str, mut i: usize) -> usize {
    if i == 0 {
        return 0;
    }
    i -= 1;
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

pub(super) fn next_boundary(s: &str, i: usize) -> usize {
    let len = s.len();
    if i >= len {
        return len;
    }
    let mut j = i + 1;
    while j < len && !s.is_char_boundary(j) {
        j += 1;
    }
    j
}

pub(super) fn line_col(text: &str, cursor: usize) -> (usize, usize) {
    let cursor = cursor.min(text.len());
    let upto = &text[..cursor];
    let line = upto.matches('\n').count();
    let col = upto
        .rsplit('\n')
        .next()
        .map(|l| l.chars().count())
        .unwrap_or(0);
    (line, col)
}

pub(super) fn offset_for_line_col(text: &str, line: usize, col: usize) -> usize {
    let mut cur_line = 0usize;
    let mut start = 0usize;
    for (idx, b) in text.bytes().enumerate() {
        if cur_line >= line {
            break;
        }
        if b == b'\n' {
            cur_line += 1;
            start = idx + 1;
        }
    }
    let mut end = text.len();
    for (idx, b) in text[start..].bytes().enumerate() {
        if b == b'\n' {
            end = start + idx;
            break;
        }
    }
    let mut off = start;
    for (count, ch) in text[start..end].chars().enumerate() {
        if count >= col {
            break;
        }
        off += ch.len_utf8();
    }
    off
}

pub(super) fn line_start(text: &str, cursor: usize) -> usize {
    let cursor = cursor.min(text.len());
    match text[..cursor].rfind('\n') {
        Some(pos) => pos + 1,
        None => 0,
    }
}

pub(super) fn line_end(text: &str, cursor: usize) -> usize {
    let cursor = cursor.min(text.len());
    match text[cursor..].find('\n') {
        Some(pos) => cursor + pos,
        None => text.len(),
    }
}

pub(super) fn ensure_cursor_visible(st: &mut EditorState) {
    let (line, _) = line_col(&st.text, st.cursor);
    let rows = st.last_visible_rows.max(1);
    if line < st.scroll_line {
        st.scroll_line = line;
    } else if line >= st.scroll_line + rows {
        st.scroll_line = line + 1 - rows;
    }
}

pub(super) fn move_vertical(st: &mut EditorState, delta: i32) {
    let (line, col) = line_col(&st.text, st.cursor);
    let total_lines = st.text.split('\n').count();
    let target = (line as i32 + delta).clamp(0, total_lines.saturating_sub(1) as i32) as usize;
    st.cursor = offset_for_line_col(&st.text, target, col);
}
