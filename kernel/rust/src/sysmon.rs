//! Монитор ресурсов: память, процессор, хранилище и устройства PCI.

use crate::graphics::{Canvas, Color, Rect};
use crate::heap::ALLOCATOR;
use crate::keyboard::{self, Layout};
use crate::pci::PciDevice;
use crate::sync::IrqMutex;
use crate::{ata, lutumfs, nvme, pci, pmm, timer};
use alloc::string::String;
use alloc::vec::Vec;

const COL_CARD_BG: Color = Color::rgb(21, 29, 39);
const COL_CARD_BORDER: Color = Color::rgb(42, 56, 74);
const COL_BAR_TRACK: Color = Color::rgb(13, 18, 24);
const COL_TEXT_MAIN: Color = Color::rgb(236, 240, 241);
const COL_TEXT_MUTED: Color = Color::rgb(149, 165, 166);
const COL_CYAN: Color = Color::rgb(26, 188, 156);
const COL_GREEN: Color = Color::rgb(46, 213, 115);
const COL_YELLOW: Color = Color::rgb(241, 196, 15);
const COL_PURPLE: Color = Color::rgb(155, 89, 182);

struct SysmonState {
    devices: Option<Vec<PciDevice>>,
    smooth_pmm_permille: u64,
    smooth_heap_permille: u64,
    scroll_offset: usize,
    last_tick: u64,
}

static SYSMON: IrqMutex<SysmonState> = IrqMutex::new(SysmonState {
    devices: None,
    smooth_pmm_permille: 0,
    smooth_heap_permille: 0,
    scroll_offset: 0,
    last_tick: 0,
});

pub fn init() {
    let devices = pci::scan_bus();
    SYSMON.lock().devices = Some(devices);
}

pub fn scroll_by(delta: i32) {
    let mut st = SYSMON.lock();
    let total = st.devices.as_ref().map(|d| d.len()).unwrap_or(0);
    if delta < 0 {
        st.scroll_offset = st
            .scroll_offset
            .saturating_add((-delta) as usize)
            .min(total.saturating_sub(1));
    } else {
        st.scroll_offset = st.scroll_offset.saturating_sub(delta as usize);
    }
}

pub fn has_active_animation() -> bool {
    let (total_kb, used_kb, _) = pmm::stats_kb();
    let target_pmm = (used_kb * 1000) / total_kb.max(1);

    let (heap_total, heap_used, _) = ALLOCATOR.stats_bytes();
    let target_heap = ((heap_used as u64) * 1000) / (heap_total as u64).max(1);

    let st = SYSMON.lock();
    st.smooth_pmm_permille != target_pmm || st.smooth_heap_permille != target_heap
}

fn step_towards(current: u64, target: u64, dt: u64) -> u64 {
    if current == target || dt == 0 {
        return current;
    }
    let diff = current.abs_diff(target);
    let step = ((diff * dt) / 6).max(1).min(diff);
    if current < target {
        current + step
    } else {
        current - step
    }
}

fn push_2digits(s: &mut String, n: u8) {
    s.push((b'0' + (n / 10) % 10) as char);
    s.push((b'0' + n % 10) as char);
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

fn push_size_kb(s: &mut String, kb: u64) {
    if kb < 1024 {
        push_u64(s, kb);
        s.push_str(" KB");
    } else {
        push_u64(s, (kb + 512) / 1024);
        s.push_str(" MB");
    }
}

fn push_hex_u8(s: &mut String, val: u8) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    s.push(HEX[(val >> 4) as usize] as char);
    s.push(HEX[(val & 0xF) as usize] as char);
}

fn push_hex_u16(s: &mut String, val: u16) {
    push_hex_u8(s, (val >> 8) as u8);
    push_hex_u8(s, (val & 0xFF) as u8);
}

fn draw_text_clipped(canvas: &mut Canvas, x: i32, y: i32, max_w: i32, text: &str, color: Color) {
    if max_w <= 8 {
        return;
    }
    let max_chars = (max_w / 8) as usize;
    let mut cx = x;
    for (idx, ch) in text.chars().enumerate() {
        if idx >= max_chars {
            break;
        }
        canvas.draw_char(cx, y, ch, color, 1);
        cx += 8;
    }
}

fn draw_progress_bar_permille(canvas: &mut Canvas, rect: Rect, permille: u64, fill_color: Color) {
    if rect.w <= 4 || rect.h <= 2 {
        return;
    }
    canvas.fill_rounded_rect(rect, 3, COL_BAR_TRACK);
    let fill_w = ((permille.min(1000) * (rect.w as u64)) / 1000) as i32;
    let clamped_w = if permille > 0 {
        fill_w.max(4).min(rect.w)
    } else {
        0
    };
    if clamped_w > 0 {
        canvas.fill_rounded_rect(Rect::new(rect.x, rect.y, clamped_w, rect.h), 3, fill_color);
    }
    canvas.draw_rect_outline(rect, 1, COL_CARD_BORDER);
}

#[allow(clippy::too_many_arguments)]
fn draw_mem_card(
    canvas: &mut Canvas,
    card: Rect,
    title: &str,
    pct: u64,
    permille: u64,
    accent: Color,
    row1: &str,
    row2: &str,
    row3: &str,
) {
    canvas.fill_rounded_rect(card, 5, COL_CARD_BG);
    canvas.draw_rect_outline(card, 1, COL_CARD_BORDER);
    canvas.fill_rounded_rect(Rect::new(card.x + 12, card.y + 8, 3, 12), 1, accent);

    let mut pct_str = String::new();
    push_u64(&mut pct_str, pct);
    pct_str.push('%');
    let pct_w = (pct_str.chars().count() as i32) * 8;

    draw_text_clipped(
        canvas,
        card.x + 20,
        card.y + 6,
        card.w - 36 - pct_w,
        title,
        COL_CYAN,
    );
    canvas.draw_text(
        card.x + card.w - 12 - pct_w,
        card.y + 6,
        &pct_str,
        accent,
        1,
    );

    draw_progress_bar_permille(
        canvas,
        Rect::new(card.x + 12, card.y + 28, card.w - 24, 9),
        permille,
        accent,
    );

    let text_w = card.w - 24;
    draw_text_clipped(
        canvas,
        card.x + 12,
        card.y + 44,
        text_w,
        row1,
        COL_TEXT_MAIN,
    );
    if card.h >= 82 {
        draw_text_clipped(
            canvas,
            card.x + 12,
            card.y + 61,
            text_w,
            row2,
            COL_TEXT_MUTED,
        );
    }
    if card.h >= 96 {
        draw_text_clipped(
            canvas,
            card.x + 12,
            card.y + 78,
            text_w,
            row3,
            COL_TEXT_MUTED,
        );
    }
}

pub fn draw_into(canvas: &mut Canvas, area: Rect) {
    // Жёстко ограничиваем рисование клиентской областью окна
    canvas.set_clip(area.inset(1, 1));

    let now_tick = timer::get_ticks();
    let (total_kb, used_kb, free_kb) = pmm::stats_kb();
    let target_pmm = (used_kb * 1000) / total_kb.max(1);

    let (heap_total, heap_used, heap_free) = ALLOCATOR.stats_bytes();
    let target_heap = ((heap_used as u64) * 1000) / (heap_total as u64).max(1);

    let (smooth_pmm, smooth_heap, scroll_off) = {
        let mut st = SYSMON.lock();
        let dt = now_tick.saturating_sub(st.last_tick).clamp(1, 10);
        st.last_tick = now_tick;
        st.smooth_pmm_permille = step_towards(st.smooth_pmm_permille, target_pmm, dt);
        st.smooth_heap_permille = step_towards(st.smooth_heap_permille, target_heap, dt);
        (
            st.smooth_pmm_permille,
            st.smooth_heap_permille,
            st.scroll_offset,
        )
    };

    let inner = area.inset(12, 10);
    let compact_width = inner.w < 510;

    // Формируем строки для PMM и Heap (адаптивно под ширину окна)
    let mut pmm_r1 = String::from("Всего:    ");
    push_u64(&mut pmm_r1, total_kb / 1024);
    pmm_r1.push_str(" MB");
    if !compact_width {
        pmm_r1.push_str(" (");
        push_u64(&mut pmm_r1, total_kb);
        pmm_r1.push_str(" KB)");
    }

    let mut pmm_r2 = String::from("Занято:   ");
    push_u64(&mut pmm_r2, used_kb);
    pmm_r2.push_str(" KB");

    let mut pmm_r3 = String::from("Свободно: ");
    push_u64(&mut pmm_r3, free_kb);
    pmm_r3.push_str(" KB");

    let mut heap_r1 = String::from("Размер:   ");
    push_u64(&mut heap_r1, (heap_total / 1024) as u64);
    heap_r1.push_str(" KB");
    if !compact_width {
        heap_r1.push_str(" (");
        push_u64(&mut heap_r1, heap_total as u64);
        heap_r1.push_str(" B)");
    }

    let mut heap_r2 = String::from("Выделено: ");
    push_u64(&mut heap_r2, heap_used as u64);
    heap_r2.push_str(" B");

    let mut heap_r3 = String::from("Доступно: ");
    push_u64(&mut heap_r3, heap_free as u64);
    heap_r3.push_str(" B");

    let mut cur_y = inner.y;

    if compact_width {
        // Узкое окно: перестраиваем карточки в одну колонку друг под другом
        let card_h = if inner.h < 340 { 84 } else { 102 };
        let pmm_card = Rect::new(inner.x, cur_y, inner.w, card_h);
        draw_mem_card(
            canvas,
            pmm_card,
            "Физическая RAM",
            (smooth_pmm + 5) / 10,
            smooth_pmm,
            COL_GREEN,
            &pmm_r1,
            &pmm_r2,
            &pmm_r3,
        );
        cur_y += card_h + 8;

        let heap_card = Rect::new(inner.x, cur_y, inner.w, card_h);
        draw_mem_card(
            canvas,
            heap_card,
            "Куча ядра (Heap)",
            (smooth_heap + 5) / 10,
            smooth_heap,
            COL_PURPLE,
            &heap_r1,
            &heap_r2,
            &heap_r3,
        );
        cur_y += card_h + 8;
    } else {
        // Широкое окно: две карточки рядом в две колонки
        let half_w = (inner.w - 10) / 2;
        let card_h = 106;
        let pmm_card = Rect::new(inner.x, cur_y, half_w, card_h);
        draw_mem_card(
            canvas,
            pmm_card,
            "Физическая RAM (PMM)",
            (smooth_pmm + 5) / 10,
            smooth_pmm,
            COL_GREEN,
            &pmm_r1,
            &pmm_r2,
            &pmm_r3,
        );

        let heap_card = Rect::new(inner.x + half_w + 10, cur_y, inner.w - half_w - 10, card_h);
        draw_mem_card(
            canvas,
            heap_card,
            "Куча ядра (Heap)",
            (smooth_heap + 5) / 10,
            smooth_heap,
            COL_PURPLE,
            &heap_r1,
            &heap_r2,
            &heap_r3,
        );
        cur_y += card_h + 8;
    }

    // Карточка системы и процессора
    let sys_h = 86;
    if cur_y + 36 <= inner.y + inner.h {
        let sys_card = Rect::new(inner.x, cur_y, inner.w, sys_h);
        canvas.fill_rounded_rect(sys_card, 5, COL_CARD_BG);
        canvas.draw_rect_outline(sys_card, 1, COL_CARD_BORDER);
        canvas.fill_rounded_rect(
            Rect::new(sys_card.x + 12, sys_card.y + 8, 3, 12),
            1,
            COL_CYAN,
        );

        draw_text_clipped(
            canvas,
            sys_card.x + 20,
            sys_card.y + 6,
            sys_card.w - 32,
            "Система и процессор",
            COL_CYAN,
        );

        let cpu_line = if compact_width {
            "x86-64 | 4 KB | PIT 100 Hz"
        } else {
            "Режим: x86-64 Long Mode | Страницы: 4 KB | PIT: 100 Hz"
        };
        draw_text_clipped(
            canvas,
            sys_card.x + 12,
            sys_card.y + 24,
            sys_card.w - 24,
            cpu_line,
            COL_TEXT_MAIN,
        );

        let secs = timer::get_seconds();
        let mut up_str = String::from("Аптайм: ");
        push_2digits(&mut up_str, (secs / 3600) as u8);
        up_str.push(':');
        push_2digits(&mut up_str, ((secs % 3600) / 60) as u8);
        up_str.push(':');
        push_2digits(&mut up_str, (secs % 60) as u8);
        up_str.push_str(" | Тики: ");
        push_u64(&mut up_str, timer::get_ticks());
        up_str.push_str(" | Раскладка: ");
        up_str.push_str(match keyboard::get_layout() {
            Layout::En => "EN",
            Layout::Ru => "RU",
        });
        draw_text_clipped(
            canvas,
            sys_card.x + 12,
            sys_card.y + 42,
            sys_card.w - 24,
            &up_str,
            COL_TEXT_MUTED,
        );

        let mut task_str = String::from("Диски ATA: ");
        push_u64(&mut task_str, ata::list_drives().len() as u64);
        task_str.push_str(" | NVMe: ");
        push_u64(&mut task_str, nvme::list_drives().len() as u64);
        task_str.push_str(" | Задач: ");
        push_u64(&mut task_str, crate::sched::task_count() as u64);
        task_str.push_str(" | Переключений: ");
        push_u64(&mut task_str, crate::sched::switches());
        draw_text_clipped(
            canvas,
            sys_card.x + 12,
            sys_card.y + 60,
            sys_card.w - 24,
            &task_str,
            COL_TEXT_MUTED,
        );
        cur_y += sys_h + 8;
    }

    // Карточка хранилища: LutumFS и диски
    let fs_h = if inner.h < 360 { 70 } else { 84 };
    if cur_y + fs_h + 40 <= inner.y + inner.h {
        let fs_card = Rect::new(inner.x, cur_y, inner.w, fs_h);
        canvas.fill_rounded_rect(fs_card, 5, COL_CARD_BG);
        canvas.draw_rect_outline(fs_card, 1, COL_CARD_BORDER);
        canvas.fill_rounded_rect(
            Rect::new(fs_card.x + 12, fs_card.y + 8, 3, 12),
            1,
            COL_YELLOW,
        );

        let fs_pct = lutumfs::stats()
            .map(|st| (st.used_kb * 1000) / st.total_kb.max(1))
            .unwrap_or(0);
        draw_text_clipped(
            canvas,
            fs_card.x + 20,
            fs_card.y + 6,
            fs_card.w - 60,
            "Хранилище (LutumFS v3)",
            COL_CYAN,
        );
        let mut fs_pct_str = String::new();
        push_u64(&mut fs_pct_str, (fs_pct + 5) / 10);
        fs_pct_str.push('%');
        let fs_pct_w = (fs_pct_str.chars().count() as i32) * 8;
        canvas.draw_text(
            fs_card.x + fs_card.w - 12 - fs_pct_w,
            fs_card.y + 6,
            &fs_pct_str,
            COL_YELLOW,
            1,
        );

        if let Ok(st) = lutumfs::stats() {
            let mut line1 = String::from("Диск #");
            push_u64(&mut line1, st.drive_idx as u64);
            line1.push_str(": ");
            push_size_kb(&mut line1, st.used_kb);
            line1.push_str(" / ");
            push_size_kb(&mut line1, st.total_kb);
            line1.push_str(" занято");
            draw_text_clipped(
                canvas,
                fs_card.x + 12,
                fs_card.y + 24,
                fs_card.w - 24,
                &line1,
                COL_TEXT_MAIN,
            );

            draw_progress_bar_permille(
                canvas,
                Rect::new(fs_card.x + 12, fs_card.y + 42, fs_card.w - 24, 8),
                fs_pct,
                COL_YELLOW,
            );

            let mut line2 = String::from("Файлов: ");
            push_u64(&mut line2, st.file_count as u64);
            line2.push_str(" | Папок: ");
            push_u64(&mut line2, st.dir_count as u64);
            line2.push_str(" | Свободно: ");
            push_size_kb(&mut line2, st.free_kb);
            draw_text_clipped(
                canvas,
                fs_card.x + 12,
                fs_card.y + 58,
                fs_card.w - 24,
                &line2,
                COL_TEXT_MUTED,
            );
        } else {
            draw_text_clipped(
                canvas,
                fs_card.x + 12,
                fs_card.y + 24,
                fs_card.w - 24,
                "LutumFS не смонтирована",
                COL_TEXT_MUTED,
            );
        }
        cur_y += fs_h + 8;
    }

    // Карточка устройств на шине PCI (занимает всю оставшуюся высоту окна)
    let rem_h = inner.y + inner.h - cur_y;
    if rem_h >= 44 {
        let pci_card = Rect::new(inner.x, cur_y, inner.w, rem_h);
        canvas.fill_rounded_rect(pci_card, 5, COL_CARD_BG);
        canvas.draw_rect_outline(pci_card, 1, COL_CARD_BORDER);
        canvas.fill_rounded_rect(
            Rect::new(pci_card.x + 12, pci_card.y + 8, 3, 12),
            1,
            COL_CYAN,
        );

        let guard = SYSMON.lock();
        if let Some(ref devices) = guard.devices {
            let mut count_str = String::from("Найдено: ");
            push_u64(&mut count_str, devices.len() as u64);
            let cnt_w = (count_str.chars().count() as i32) * 8;

            draw_text_clipped(
                canvas,
                pci_card.x + 20,
                pci_card.y + 6,
                pci_card.w - 36 - cnt_w,
                "Устройства шины PCI",
                COL_CYAN,
            );
            canvas.draw_text(
                pci_card.x + pci_card.w - 12 - cnt_w,
                pci_card.y + 6,
                &count_str,
                COL_YELLOW,
                1,
            );

            let row_start_y = pci_card.y + 28;
            let bottom_limit = pci_card.y + pci_card.h - 12;
            let visible_rows = (((bottom_limit - row_start_y) / 18) + 1).max(1) as usize;
            let max_start = devices.len().saturating_sub(visible_rows);
            let start = scroll_off.min(max_start);
            let has_scroll = devices.len() > visible_rows;

            let mut row_y = row_start_y;
            for dev in devices.iter().skip(start) {
                if row_y > bottom_limit {
                    break;
                }
                let mut row = String::new();
                push_hex_u8(&mut row, dev.bus);
                row.push(':');
                push_hex_u8(&mut row, dev.slot);
                row.push('.');
                push_u64(&mut row, dev.func as u64);
                row.push_str(" [");
                push_hex_u16(&mut row, dev.vendor_id);
                row.push(':');
                push_hex_u16(&mut row, dev.device_id);
                row.push_str("] ");
                row.push_str(dev.vendor_name());
                row.push_str(" - ");
                row.push_str(dev.class_name());

                draw_text_clipped(
                    canvas,
                    pci_card.x + 12,
                    row_y,
                    pci_card.w - 24,
                    &row,
                    COL_TEXT_MAIN,
                );
                row_y += 18;
            }

            if has_scroll {
                let track = Rect::new(
                    pci_card.x + pci_card.w - 16,
                    row_start_y,
                    4,
                    pci_card.h - 44,
                );
                canvas.fill_rounded_rect(track, 2, COL_BAR_TRACK);
                let thumb_h =
                    ((visible_rows * track.h as usize) / devices.len().max(1)).max(18) as i32;
                let travel = (track.h - thumb_h).max(0);
                let thumb_y = if max_start > 0 {
                    track.y + ((start as i32 * travel) / max_start as i32)
                } else {
                    track.y
                };
                canvas.fill_rounded_rect(Rect::new(track.x, thumb_y, 4, thumb_h), 2, COL_CYAN);
            }
        }
    }

    canvas.reset_clip();
}
