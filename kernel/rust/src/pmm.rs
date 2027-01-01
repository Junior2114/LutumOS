//! Менеджер физической памяти (PMM): карта E820 и битовая карта кадров.

use crate::sync::IrqMutex;
use alloc::vec::Vec;

pub const PAGE_SIZE: u64 = 4096;
const E820_ADDR: usize = 0x6000;
const MAX_FRAMES: usize = 1_048_576; // Поддержка до 4 ГБ физической RAM (1M кадров по 4 КБ)
const BITMAP_SIZE: usize = MAX_FRAMES / 8;
const RESERVED_LOW_MEM: u64 = 2 * 1024 * 1024; // Нижние 2 МБ (BIOS, VGA, ядро, стек, Page Tables)
const FIRST_ALLOC_FRAME: usize = (RESERVED_LOW_MEM / PAGE_SIZE) as usize;

#[repr(C, packed)]
#[derive(Copy, Clone)]
struct RawE820Entry {
    base: u64,
    length: u64,
    region_type: u32,
    acpi_ext: u32,
}

#[derive(Copy, Clone, Debug)]
pub struct MemoryRegion {
    pub base: u64,
    pub length: u64,
    pub region_type: u32,
}

impl MemoryRegion {
    pub fn type_name(&self) -> &'static str {
        match self.region_type {
            1 => "Usable RAM",
            2 => "Reserved",
            3 => "ACPI Reclaimable",
            4 => "ACPI NVS",
            5 => "Bad Memory",
            _ => "Unknown",
        }
    }
}

struct PmmState {
    bitmap: [u8; BITMAP_SIZE],
    total_frames: usize,
    used_frames: usize,
    region_count: usize,
    regions: [MemoryRegion; 64],
    /// Кадр, с которого начинается следующий поиск свободной памяти (next-fit).
    next_hint: usize,
    /// Верхняя граница реально доступной RAM по карте E820.
    limit_frame: usize,
}

static PMM: IrqMutex<PmmState> = IrqMutex::new(PmmState {
    bitmap: [0xFF; BITMAP_SIZE], // Изначально вся память помечена как занятая!
    total_frames: 0,
    used_frames: 0,
    region_count: 0,
    regions: [MemoryRegion {
        base: 0,
        length: 0,
        region_type: 0,
    }; 64],
    next_hint: FIRST_ALLOC_FRAME,
    limit_frame: FIRST_ALLOC_FRAME,
});

#[inline]
fn bitmap_set(state: &mut PmmState, frame: usize) {
    state.bitmap[frame / 8] |= 1 << (frame % 8);
}

#[inline]
fn bitmap_clear(state: &mut PmmState, frame: usize) {
    state.bitmap[frame / 8] &= !(1 << (frame % 8));
}

#[inline]
fn bitmap_test(state: &PmmState, frame: usize) -> bool {
    (state.bitmap[frame / 8] >> (frame % 8)) & 1 != 0
}

/// Инициализирует физический менеджер памяти по реальной карте BIOS E820
pub fn init_from_e820() {
    let mut state = PMM.lock();

    // Помечаем абсолютно все кадры занятыми (защита от «дыр» MMIO/ACPI)
    for byte in state.bitmap.iter_mut() {
        *byte = 0xFF;
    }
    state.total_frames = 0;
    state.used_frames = 0;
    state.region_count = 0;
    state.next_hint = FIRST_ALLOC_FRAME;
    state.limit_frame = FIRST_ALLOC_FRAME;

    let count = unsafe { core::ptr::read_unaligned(E820_ADDR as *const u32) as usize }.min(64);
    let entries_ptr = (E820_ADDR + 4) as *const RawE820Entry;

    for i in 0..count {
        let raw = unsafe { core::ptr::read_unaligned(entries_ptr.add(i)) };
        let region = MemoryRegion {
            base: raw.base,
            length: raw.length,
            region_type: raw.region_type,
        };
        state.regions[i] = region;
        state.region_count += 1;

        // Только регионы типа 1 (Usable RAM) доступны ОС для выделения
        if region.region_type == 1 && region.length > 0 {
            let start_addr = region.base.max(RESERVED_LOW_MEM);
            let end_addr = region.base.saturating_add(region.length);

            if end_addr > start_addr {
                let first_frame = start_addr.div_ceil(PAGE_SIZE) as usize;
                let last_frame = ((end_addr / PAGE_SIZE) as usize).min(MAX_FRAMES);

                for frame in first_frame..last_frame {
                    if bitmap_test(&state, frame) {
                        bitmap_clear(&mut state, frame);
                        state.total_frames += 1;
                    }
                }
                if last_frame > state.limit_frame {
                    state.limit_frame = last_frame;
                }
            }
        }
    }

    // Учитываем зарезервированные нижние 2 МБ в общей статистике RAM
    let low_frames = FIRST_ALLOC_FRAME;
    state.total_frames += low_frames;
    state.used_frames += low_frames;
}

pub fn get_e820_regions() -> Vec<MemoryRegion> {
    let state = PMM.lock();
    let mut list = Vec::with_capacity(state.region_count);
    for i in 0..state.region_count {
        list.push(state.regions[i]);
    }
    list
}

pub fn alloc_frame() -> Option<u64> {
    let mut state = PMM.lock();
    let limit = state.limit_frame;
    let span = limit.saturating_sub(FIRST_ALLOC_FRAME);
    if span == 0 {
        return None;
    }

    let start = state
        .next_hint
        .clamp(FIRST_ALLOC_FRAME, FIRST_ALLOC_FRAME + span - 1);
    for offset in 0..span {
        let i = FIRST_ALLOC_FRAME + ((start - FIRST_ALLOC_FRAME + offset) % span);
        if !bitmap_test(&state, i) {
            bitmap_set(&mut state, i);
            state.used_frames += 1;
            state.next_hint = if i + 1 >= limit {
                FIRST_ALLOC_FRAME
            } else {
                i + 1
            };
            let addr = (i as u64) * PAGE_SIZE;
            unsafe {
                core::ptr::write_bytes(addr as *mut u8, 0, PAGE_SIZE as usize);
            }
            return Some(addr);
        }
    }
    None
}

pub fn alloc_contiguous_frames(count: usize) -> Option<u64> {
    if count == 0 {
        return None;
    }
    let mut state = PMM.lock();
    let limit = state.limit_frame;
    let mut run = 0usize;
    let mut start = 0usize;

    for i in FIRST_ALLOC_FRAME..limit {
        if !bitmap_test(&state, i) {
            if run == 0 {
                start = i;
            }
            run += 1;
            if run == count {
                for j in 0..count {
                    bitmap_set(&mut state, start + j);
                    state.used_frames += 1;
                }
                let addr = (start as u64) * PAGE_SIZE;
                unsafe {
                    core::ptr::write_bytes(addr as *mut u8, 0, count * PAGE_SIZE as usize);
                }
                return Some(addr);
            }
        } else {
            run = 0;
        }
    }
    None
}

pub fn free_frame(addr: u64) {
    let mut state = PMM.lock();
    let frame = (addr / PAGE_SIZE) as usize;
    if frame < FIRST_ALLOC_FRAME || frame >= state.limit_frame {
        return;
    }
    if bitmap_test(&state, frame) {
        bitmap_clear(&mut state, frame);
        state.used_frames = state.used_frames.saturating_sub(1);
    }
}

pub fn stats_kb() -> (u64, u64, u64) {
    let state = PMM.lock();
    let total = (state.total_frames as u64 * PAGE_SIZE) / 1024;
    let used = (state.used_frames as u64 * PAGE_SIZE) / 1024;
    let free = total.saturating_sub(used);
    (total, used, free)
}
