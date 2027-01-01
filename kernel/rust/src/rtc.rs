//! Часы реального времени CMOS RTC.

use crate::io::{inb, outb};

#[derive(Copy, Clone, Default)]
pub struct RtcTime {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

fn read_reg(reg: u8) -> u8 {
    unsafe {
        outb(0x70, reg);
        inb(0x71)
    }
}

fn bcd_to_bin(v: u8) -> u8 {
    (v & 0x0F) + ((v >> 4) * 10)
}

fn read_raw() -> [u8; 8] {
    [
        read_reg(0x00), // секунды
        read_reg(0x02), // минуты
        read_reg(0x04), // часы
        read_reg(0x07), // день
        read_reg(0x08), // месяц
        read_reg(0x09), // год
        read_reg(0x0A), // регистр A
        read_reg(0x0B), // регистр B
    ]
}

/// Читает текущее время из CMOS RTC. Возвращает None, если часы обновляются
/// или значения выглядят недостоверно.
pub fn read_time() -> Option<RtcTime> {
    let mut second = [0u8; 8];
    let mut stable = false;

    for _ in 0..8 {
        let first = read_raw();
        if first[6] & 0x80 != 0 {
            continue; // идёт обновление
        }
        second = read_raw();
        if second[6] & 0x80 == 0 && first[..6] == second[..6] {
            stable = true;
            break;
        }
    }
    if !stable {
        return None;
    }

    let mut s = second[0];
    let mut m = second[1];
    let mut h = second[2];
    let mut d = second[3];
    let mut mo = second[4];
    let mut y = second[5];
    let reg_b = second[7];

    // Бинарный режим (reg_b bit 2) не требует перевода из BCD.
    if reg_b & 0x04 == 0 {
        s = bcd_to_bin(s);
        m = bcd_to_bin(m);
        h = bcd_to_bin(h & 0x7F) | (h & 0x80);
        d = bcd_to_bin(d);
        mo = bcd_to_bin(mo);
        y = bcd_to_bin(y);
    }

    // 12-часовой режим (reg_b bit 1 == 0): учитываем бит PM.
    if reg_b & 0x02 == 0 {
        let pm = (second[2] & 0x80) != 0;
        let mut hour = h & 0x7F;
        if pm {
            hour = (hour % 12) + 12;
        } else if hour == 12 {
            hour = 0;
        }
        h = hour;
    }

    if mo == 0 || mo > 12 || d == 0 || d > 31 || h > 23 || m > 59 || s > 59 {
        return None;
    }

    // Век: регистр CMOS 0x32 (обычно 19..21). Если он недоступен или
    // выглядит недостоверно, считаем век 2000-х.
    let mut century = read_reg(0x32);
    if reg_b & 0x04 == 0 {
        century = bcd_to_bin(century);
    }
    let year = if (19..=29).contains(&century) {
        (century as u16) * 100 + y as u16
    } else {
        2000 + y as u16
    };

    Some(RtcTime {
        year,
        month: mo,
        day: d,
        hour: h,
        minute: m,
        second: s,
    })
}
