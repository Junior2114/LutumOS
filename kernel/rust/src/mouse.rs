//! Драйвер PS/2 мыши с колесом прокрутки.

use crate::io::{inb, outb};
use crate::sync::IrqMutex;

#[derive(Copy, Clone)]
pub struct MouseState {
    pub x: i32,
    pub y: i32,
    pub wheel_delta: i32,
    pub left_btn: bool,
    pub right_btn: bool,
    pub dirty: bool,
    has_wheel: bool,
    packet: [u8; 4],
    cycle: u8,
    max_x: i32,
    max_y: i32,
}

static MOUSE: IrqMutex<MouseState> = IrqMutex::new(MouseState {
    x: 512,
    y: 384,
    wheel_delta: 0,
    left_btn: false,
    right_btn: false,
    dirty: true,
    has_wheel: false,
    packet: [0; 4],
    cycle: 0,
    max_x: 1023,
    max_y: 767,
});

unsafe fn wait_write() {
    for _ in 0..100_000 {
        if (inb(0x64) & 0x02) == 0 {
            return;
        }
    }
}

unsafe fn wait_read() {
    for _ in 0..100_000 {
        if (inb(0x64) & 0x01) != 0 {
            return;
        }
    }
}

unsafe fn mouse_write(val: u8) {
    wait_write();
    outb(0x64, 0xD4);
    wait_write();
    outb(0x60, val);
}

unsafe fn mouse_read() -> u8 {
    wait_read();
    inb(0x60)
}

unsafe fn set_sample_rate(rate: u8) {
    mouse_write(0xF3);
    let _ = mouse_read();
    mouse_write(rate);
    let _ = mouse_read();
}

pub fn init(width: usize, height: usize) {
    unsafe {
        // Включаем порт мыши PS/2
        wait_write();
        outb(0x64, 0xA8);

        // Разрешаем IRQ12 в контроллере i8042
        wait_write();
        outb(0x64, 0x20);
        let mut status = mouse_read();
        status |= 0x02;
        status &= !0x20;
        wait_write();
        outb(0x64, 0x60);
        wait_write();
        outb(0x60, status);

        // Сброс настроек по умолчанию
        mouse_write(0xF6);
        let _ = mouse_read();

        // Магическая последовательность IntelliMouse для активации колёсика (ось Z)
        set_sample_rate(200);
        set_sample_rate(100);
        set_sample_rate(80);

        // Проверяем ID устройства (0x03 = IntelliMouse с 4-байтными пакетами)
        mouse_write(0xF2);
        let _ = mouse_read(); // ACK (0xFA)
        let mouse_id = mouse_read();

        // Повышаем частоту опроса и разрешение для более плавного курсора.
        set_sample_rate(200);
        mouse_write(0xE8);
        let _ = mouse_read();
        mouse_write(0x03);
        let _ = mouse_read();

        let mut m = MOUSE.lock();
        m.max_x = (width as i32 - 1).max(1);
        m.max_y = (height as i32 - 1).max(1);
        m.x = m.max_x / 2;
        m.y = m.max_y / 2;
        m.has_wheel = mouse_id == 0x03 || mouse_id == 0x04;
        m.dirty = true;

        // Включаем передачу пакетов от мыши
        mouse_write(0xF4);
        let _ = mouse_read();
    }
}

pub fn handle_irq() {
    let status = unsafe { inb(0x64) };
    if (status & 0x20) == 0 {
        return;
    }
    let data = unsafe { inb(0x60) };

    let mut m = MOUSE.lock();
    let packet_len = if m.has_wheel { 4 } else { 3 };

    match m.cycle {
        0 => {
            if (data & 0x08) != 0 {
                m.packet[0] = data;
                m.cycle = 1;
            }
        }
        1 => {
            m.packet[1] = data;
            m.cycle = 2;
        }
        2 => {
            m.packet[2] = data;
            if packet_len == 3 {
                m.cycle = 0;
                apply_packet(&mut m, false);
            } else {
                m.cycle = 3;
            }
        }
        3 => {
            m.packet[3] = data;
            m.cycle = 0;
            apply_packet(&mut m, true);
        }
        _ => m.cycle = 0,
    }
}

fn apply_packet(m: &mut MouseState, with_wheel: bool) {
    let flags = m.packet[0];
    // Кнопки обновляем всегда, даже при переполнении счётчиков.
    m.left_btn = (flags & 0x01) != 0;
    m.right_btn = (flags & 0x02) != 0;
    if (flags & 0xC0) != 0 {
        // Биты переполнения X/Y: координаты в пакете недостоверны,
        // но состояние кнопок уже обновлено.
        m.dirty = true;
        return;
    }

    let dx = m.packet[1] as i8 as i32;
    let dy = m.packet[2] as i8 as i32;

    m.x = (m.x + dx).clamp(0, m.max_x);
    m.y = (m.y - dy).clamp(0, m.max_y);

    if with_wheel {
        // Младшие 4 бита со знаком (от -8 до +7): > 0 прокрутка вниз, < 0 прокрутка вверх
        let raw_z = m.packet[3] & 0x0F;
        let dz = if (raw_z & 0x08) != 0 {
            (raw_z | 0xF0) as i8 as i32
        } else {
            raw_z as i32
        };
        m.wheel_delta += dz;
    }

    m.dirty = true;
}

pub fn take_state() -> (i32, i32, bool, i32, bool) {
    let mut m = MOUSE.lock();
    let changed = m.dirty;
    let wheel = m.wheel_delta;
    m.wheel_delta = 0;
    m.dirty = false;
    (m.x, m.y, m.left_btn, wheel, changed)
}
