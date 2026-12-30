use super::*;

pub(super) fn draw_animated_window_ghost(
    canvas: &mut Canvas,
    anchor: Rect,
    target: Rect,
    anim_permille: i32,
    accent: Color,
) {
    let t = ease_out_cubic(anim_permille);
    let cur = interpolate_rect(anchor, target, t);
    let alpha = ((t * 220) / 1000).clamp(20, 220) as u8;
    canvas.fill_rect_alpha(
        Rect::new(cur.x + 4, cur.y + 5, cur.w, cur.h),
        COL_SHADOW,
        alpha / 2,
    );
    canvas.fill_rect_alpha(cur, COL_WIN_BODY, alpha);
    let title_h = TITLEBAR_HEIGHT.min(cur.h);
    canvas.fill_rect_alpha(
        Rect::new(cur.x, cur.y, cur.w, title_h),
        COL_WIN_TITLE_ACTIVE,
        alpha,
    );
    canvas.draw_rect_outline_alpha(cur, 2, accent, alpha);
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
    canvas.fill_rect_alpha(card, Color::rgb(12, 22, 30), 115);
    canvas.draw_rect_outline(card, 1, Color::rgb(64, 145, 140));

    let phase = (ticks % 120) as i32;
    let tri = if phase < 60 { phase } else { 120 - phase };
    let pulse_alpha = (90 + (tri * 165) / 60) as u8;
    let dot_col = COL_ACCENT_TEAL.blend_over(Color::rgb(16, 48, 42), pulse_alpha);
    canvas.fill_rounded_rect(Rect::new(card.x + 12, card.y + 13, 8, 8), 4, dot_col);
    canvas.draw_text(card.x + 26, card.y + 9, "LutumOS x86-64", COL_TEXT_PRIMARY, 1);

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
    canvas.draw_text(card.x + 12, card.y + 66, lang_hint, Color::rgb(180, 220, 215), 1);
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


