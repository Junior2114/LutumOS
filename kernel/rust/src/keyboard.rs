//! Драйвер PS/2 клавиатуры: раскладки EN/RU, Shift, Caps Lock, стрелки.

use crate::io::inb;
use crate::sync::IrqMutex;
use core::sync::atomic::{AtomicBool, AtomicU8, Ordering};

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Layout {
    En = 0,
    Ru = 1,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum KeyEvent {
    Char(char),
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    Home,
    End,
    PageUp,
    PageDown,
    LayoutChanged(Layout),
}

static SHIFT_PRESSED: AtomicBool = AtomicBool::new(false);
static ALT_PRESSED: AtomicBool = AtomicBool::new(false);
static CAPS_LOCK: AtomicBool = AtomicBool::new(false);
static EXTENDED_PREFIX: AtomicBool = AtomicBool::new(false);
static CURRENT_LAYOUT: AtomicU8 = AtomicU8::new(Layout::En as u8);

const KEY_BUF_SIZE: usize = 128;

struct KeyRingBuffer {
    buf: [Option<KeyEvent>; KEY_BUF_SIZE],
    head: usize,
    tail: usize,
}

static KEY_QUEUE: IrqMutex<KeyRingBuffer> = IrqMutex::new(KeyRingBuffer {
    buf: [None; KEY_BUF_SIZE],
    head: 0,
    tail: 0,
});

const EN_MAP: [char; 58] = [
    '\0', '\x1B', '1', '2', '3', '4', '5', '6', '7', '8', '9', '0', '-', '=', '\x08', '\t', 'q',
    'w', 'e', 'r', 't', 'y', 'u', 'i', 'o', 'p', '[', ']', '\n', '\0', 'a', 's', 'd', 'f', 'g',
    'h', 'j', 'k', 'l', ';', '\'', '`', '\0', '\\', 'z', 'x', 'c', 'v', 'b', 'n', 'm', ',', '.',
    '/', '\0', '*', '\0', ' ',
];

const EN_SHIFT_MAP: [char; 58] = [
    '\0', '\x1B', '!', '@', '#', '$', '%', '^', '&', '*', '(', ')', '_', '+', '\x08', '\t', 'Q',
    'W', 'E', 'R', 'T', 'Y', 'U', 'I', 'O', 'P', '{', '}', '\n', '\0', 'A', 'S', 'D', 'F', 'G',
    'H', 'J', 'K', 'L', ':', '"', '~', '\0', '|', 'Z', 'X', 'C', 'V', 'B', 'N', 'M', '<', '>', '?',
    '\0', '*', '\0', ' ',
];

const RU_MAP: [char; 58] = [
    '\0', '\x1B', '1', '2', '3', '4', '5', '6', '7', '8', '9', '0', '-', '=', '\x08', '\t', 'й',
    'ц', 'у', 'к', 'е', 'н', 'г', 'ш', 'щ', 'з', 'х', 'ъ', '\n', '\0', 'ф', 'ы', 'в', 'а', 'п',
    'р', 'о', 'л', 'д', 'ж', 'э', 'ё', '\0', '\\', 'я', 'ч', 'с', 'м', 'и', 'т', 'ь', 'б', 'ю',
    '.', '\0', '*', '\0', ' ',
];

const RU_SHIFT_MAP: [char; 58] = [
    '\0', '\x1B', '!', '"', '№', ';', '%', ':', '?', '*', '(', ')', '_', '+', '\x08', '\t', 'Й',
    'Ц', 'У', 'К', 'Е', 'Н', 'Г', 'Ш', 'Щ', 'З', 'Х', 'Ъ', '\n', '\0', 'Ф', 'Ы', 'В', 'А', 'П',
    'Р', 'О', 'Л', 'Д', 'Ж', 'Э', 'Ё', '\0', '/', 'Я', 'Ч', 'С', 'М', 'И', 'Т', 'Ь', 'Б', 'Ю', ',',
    '\0', '*', '\0', ' ',
];

fn push_event(ev: KeyEvent) {
    let mut q = KEY_QUEUE.lock();
    let next = (q.head + 1) % KEY_BUF_SIZE;
    if next != q.tail {
        let h = q.head;
        q.buf[h] = Some(ev);
        q.head = next;
    }
}

pub fn pop_event() -> Option<KeyEvent> {
    let mut q = KEY_QUEUE.lock();
    if q.tail == q.head {
        return None;
    }
    let t = q.tail;
    let ev = q.buf[t].take();
    q.tail = (t + 1) % KEY_BUF_SIZE;
    ev
}

pub fn get_layout() -> Layout {
    if CURRENT_LAYOUT.load(Ordering::Relaxed) == Layout::Ru as u8 {
        Layout::Ru
    } else {
        Layout::En
    }
}

pub fn toggle_layout() -> Layout {
    let prev = CURRENT_LAYOUT.load(Ordering::Relaxed);
    let next = if prev == Layout::En as u8 {
        Layout::Ru
    } else {
        Layout::En
    };
    CURRENT_LAYOUT.store(next as u8, Ordering::Relaxed);
    push_event(KeyEvent::LayoutChanged(next));
    next
}

pub fn handle_irq() {
    let scancode = unsafe { inb(0x60) };

    if scancode == 0xE0 {
        EXTENDED_PREFIX.store(true, Ordering::Relaxed);
        return;
    }

    if EXTENDED_PREFIX.swap(false, Ordering::Relaxed) {
        match scancode {
            0x38 => ALT_PRESSED.store(true, Ordering::Relaxed),
            0xB8 => ALT_PRESSED.store(false, Ordering::Relaxed),
            0x48 => push_event(KeyEvent::ArrowUp),
            0x50 => push_event(KeyEvent::ArrowDown),
            0x4B => push_event(KeyEvent::ArrowLeft),
            0x4D => push_event(KeyEvent::ArrowRight),
            0x47 => push_event(KeyEvent::Home),
            0x4F => push_event(KeyEvent::End),
            0x49 => push_event(KeyEvent::PageUp),
            0x51 => push_event(KeyEvent::PageDown),
            _ => {}
        }
        return;
    }

    match scancode {
        0x2A | 0x36 => {
            SHIFT_PRESSED.store(true, Ordering::Relaxed);
            if ALT_PRESSED.load(Ordering::Relaxed) {
                toggle_layout();
            }
        }
        0xAA | 0xB6 => {
            SHIFT_PRESSED.store(false, Ordering::Relaxed);
        }
        0x38 => {
            ALT_PRESSED.store(true, Ordering::Relaxed);
            if SHIFT_PRESSED.load(Ordering::Relaxed) {
                toggle_layout();
            }
        }
        0xB8 => {
            ALT_PRESSED.store(false, Ordering::Relaxed);
        }
        0x3A => {
            // Caps Lock: переключаем регистр букв.
            let cur = CAPS_LOCK.load(Ordering::Relaxed);
            CAPS_LOCK.store(!cur, Ordering::Relaxed);
        }
        0xBA => {}
        code if code & 0x80 != 0 => {}
        code if (code as usize) < EN_MAP.len() => {
            let idx = code as usize;
            let layout = get_layout();
            let base_shift = SHIFT_PRESSED.load(Ordering::Relaxed);
            let caps = CAPS_LOCK.load(Ordering::Relaxed);
            // Caps Lock меняет регистр только букв; Shift в паре с ним отменяет его.
            let unshifted = match layout {
                Layout::En => EN_MAP[idx],
                Layout::Ru => RU_MAP[idx],
            };
            let shift = if caps && unshifted.is_alphabetic() {
                !base_shift
            } else {
                base_shift
            };
            let ch = match (layout, shift) {
                (Layout::En, false) => EN_MAP[idx],
                (Layout::En, true) => EN_SHIFT_MAP[idx],
                (Layout::Ru, false) => RU_MAP[idx],
                (Layout::Ru, true) => RU_SHIFT_MAP[idx],
            };
            if ch != '\0' {
                push_event(KeyEvent::Char(ch));
            }
        }
        _ => {}
    }
}
