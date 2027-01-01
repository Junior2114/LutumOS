//! Терминал: вывод текста и чисел.

use crate::graphics::Color;
use alloc::string::String;

use super::state::*;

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

pub(super) fn print_hex(num: u64) {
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

pub(super) fn print_hex_u8(val: u8) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut s = String::with_capacity(2);
    s.push(HEX[(val >> 4) as usize] as char);
    s.push(HEX[(val & 0xF) as usize] as char);
    print(&s);
}

pub(super) fn print_hex_u16(val: u16) {
    print_hex_u8((val >> 8) as u8);
    print_hex_u8((val & 0xFF) as u8);
}

pub(super) fn parse_u32(s: &str) -> Option<u32> {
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
