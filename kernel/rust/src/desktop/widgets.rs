//! Виджеты рабочего стола: фон, системная карточка, анимация окон.

use crate::graphics::{Canvas, Color, Rect};
use crate::keyboard::Layout;
use crate::pmm;

use super::layout::*;
use super::state::*;

pub(super) fn draw_animated_window_ghost(
    canvas: &mut Canvas,
    anchor: Rect,
    target: Rect,
    anim_permille: i32,
    accent: Color,
    opening: bool,
) {
    let eased = if opening {
        ease_out_back(anim_permille)
    } else {
        ease_out_cubic(anim_permille)
    };
    let t = eased.clamp(0, 1100);
    let cur = interpolate_rect(anchor, target, t);
    let alpha = ((t * 220) / 1000).clamp(20, 220) as u8;
    canvas.fill_rounded_rect_alpha(
        Rect::new(cur.x + 6, cur.y + 9, cur.w, cur.h),
        12,
        COL_SHADOW,
        (alpha / 3).max(8),
    );
    canvas.fill_rounded_rect_alpha(
        Rect::new(cur.x + 3, cur.y + 4, cur.w, cur.h),
        10,
        COL_SHADOW,
        (alpha / 2).max(12),
    );
    canvas.fill_rounded_rect_alpha(cur, 8, COL_WIN_BODY, alpha);
    let title_h = TITLEBAR_HEIGHT.min(cur.h);
    canvas.fill_rounded_rect_alpha(
        Rect::new(cur.x, cur.y, cur.w, title_h),
        8,
        COL_WIN_TITLE_ACTIVE,
        alpha,
    );
    canvas.fill_glow(cur.x + 17, cur.y + 16, 10, accent, (alpha / 2).max(16));
    canvas.draw_rounded_rect_outline_alpha(cur, 8, 2, accent, alpha);
}

/// Медленно плывущие светящиеся точки фона
pub(super) fn draw_ambient(canvas: &mut Canvas, area: Rect, ticks: u64) {
    const COUNT: usize = 24;
    let t = ticks as i64;
    let aw = area.w.max(1) as i64;
    let ah = area.h.max(1) as i64;
    for i in 0..COUNT {
        let seed = (i as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let bx = ((seed >> 12) % (aw as u64)) as i64;
        let by = ((seed >> 31) % (ah as u64)) as i64;
        let vx = 14 + (i as i64 % 4) * 8;
        let vy = 5 + (i as i64 % 3) * 4;
        let x = (bx + t * vx / 100).rem_euclid(aw) as i32 + area.x;
        let y = (by - t * vy / 100).rem_euclid(ah) as i32 + area.y;
        let phase = (t / 3 + (i as i64) * 17).rem_euclid(120);
        let tri = if phase < 60 { phase } else { 120 - phase };
        let max_a = (10 + (tri * 12 / 60)) as u8;
        let radius = 14 + (i as i32 % 4) * 5;
        canvas.fill_glow(x, y, radius, Color::rgb(170, 255, 240), max_a);
        canvas.fill_glow(x, y, radius / 4 + 2, Color::rgb(255, 255, 255), max_a + 34);
    }
}

pub(super) fn draw_subtle_grid(canvas: &mut Canvas, area: Rect) {
    let dot_color = Color::rgb(255, 255, 255);
    let step = 48;
    let mut y = 24;
    while y < area.h {
        let mut x = 24;
        while x < area.w {
            canvas.blend_pixel(x, y, dot_color, 18);
            x += step;
        }
        y += step;
    }
}

pub(super) fn draw_system_widget(canvas: &mut Canvas, card: Rect, layout: Layout, ticks: u64) {
    canvas.fill_rounded_rect_alpha(card, 10, Color::rgb(12, 22, 30), 115);
    canvas.draw_rounded_rect_outline(card, 10, 1, Color::rgb(64, 145, 140));

    let phase = (ticks % 120) as i32;
    let tri = if phase < 60 { phase } else { 120 - phase };
    let pulse_alpha = (90 + (tri * 165) / 60) as u8;
    let dot_col = COL_ACCENT_TEAL.blend_over(Color::rgb(16, 48, 42), pulse_alpha);
    canvas.fill_glow(
        card.x + 16,
        card.y + 17,
        11,
        dot_col,
        (pulse_alpha / 2).max(24),
    );
    canvas.fill_rounded_rect(Rect::new(card.x + 12, card.y + 13, 8, 8), 4, dot_col);
    canvas.draw_text(
        card.x + 26,
        card.y + 9,
        "LutumOS x86-64",
        COL_TEXT_PRIMARY,
        1,
    );

    let (total_kb, used_kb, _) = pmm::stats_kb();
    let mut mem_str = alloc::string::String::from("RAM: ");
    push_num(&mut mem_str, used_kb / 1024);
    mem_str.push('/');
    push_num(&mut mem_str, total_kb / 1024);
    mem_str.push_str(" MB");
    canvas.draw_text(card.x + 12, card.y + 31, &mem_str, COL_TEXT_SUBTLE, 1);

    let bar_bg = Rect::new(card.x + 12, card.y + 52, card.w - 24, 6);
    canvas.fill_rounded_rect(bar_bg, 2, Color::rgb(24, 38, 48));
    let fill_w = ((used_kb * (bar_bg.w as u64)) / total_kb.max(1)).max(4) as i32;
    canvas.fill_rounded_rect(
        Rect::new(bar_bg.x, bar_bg.y, fill_w.min(bar_bg.w), bar_bg.h),
        2,
        COL_ACCENT_TEAL,
    );

    let lang_hint = match layout {
        Layout::En => "Язык: EN (Alt+Shift)",
        Layout::Ru => "Язык: RU (Alt+Shift)",
    };
    canvas.draw_text(
        card.x + 12,
        card.y + 66,
        lang_hint,
        Color::rgb(180, 220, 215),
        1,
    );
}

pub(super) fn push_num(s: &mut alloc::string::String, mut n: u64) {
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
