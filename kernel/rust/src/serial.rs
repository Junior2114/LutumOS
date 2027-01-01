//! Вывод в последовательный порт COM1 (115200 8N1).

use crate::io::{inb, outb};

/// Простой вывод в последовательный порт COM1 (115200 8N1).
/// Используется для диагностики: экран паники и отладка в QEMU (-serial stdio).
const COM1: u16 = 0x3F8;

pub fn init() {
    unsafe {
        outb(COM1 + 1, 0x00); // отключаем прерывания UART
        outb(COM1 + 3, 0x80); // включаем DLAB для установки скорости
        outb(COM1, 0x01); // делитель 1 -> 115200 бод
        outb(COM1 + 1, 0x00);
        outb(COM1 + 3, 0x03); // 8 бит, без чётности, 1 стоп-бит
        outb(COM1 + 2, 0xC7); // FIFO
        outb(COM1 + 4, 0x0B); // DTR/RTS, OUT2
    }
}

pub fn write_byte(b: u8) {
    unsafe {
        for _ in 0..100_000 {
            if (inb(COM1 + 5) & 0x20) != 0 {
                break;
            }
        }
        outb(COM1, b);
    }
}

pub fn write_str(s: &str) {
    for b in s.bytes() {
        if b == b'\n' {
            write_byte(b'\r');
        }
        write_byte(b);
    }
}
