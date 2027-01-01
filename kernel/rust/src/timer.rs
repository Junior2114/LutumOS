//! Программируемый таймер PIT (100 Гц).

use crate::io::outb;
use core::sync::atomic::{AtomicU64, Ordering};

const PIT_BASE_FREQ: u32 = 1_193_182;
const PIT_CMD_PORT: u16 = 0x43;
const PIT_CH0_PORT: u16 = 0x40;

static TICKS: AtomicU64 = AtomicU64::new(0);
static TICK_HZ: AtomicU64 = AtomicU64::new(100);

pub fn init(frequency: u32) {
    let hz = if frequency == 0 { 100 } else { frequency };
    TICK_HZ.store(hz as u64, Ordering::Relaxed);
    let divisor = (PIT_BASE_FREQ / hz).clamp(1, 65535) as u16;
    unsafe {
        outb(PIT_CMD_PORT, 0x36);
        outb(PIT_CH0_PORT, (divisor & 0xFF) as u8);
        outb(PIT_CH0_PORT, ((divisor >> 8) & 0xFF) as u8);
    }
}

pub fn tick() {
    TICKS.fetch_add(1, Ordering::Relaxed);
}

pub fn get_ticks() -> u64 {
    TICKS.load(Ordering::Relaxed)
}

pub fn get_seconds() -> u64 {
    let hz = TICK_HZ.load(Ordering::Relaxed);
    get_ticks().checked_div(hz).unwrap_or(0)
}
