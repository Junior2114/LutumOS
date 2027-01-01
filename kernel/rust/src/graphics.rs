//! Графический вывод: Canvas, кадровый буфер, курсор и экран паники.

use crate::font;
use crate::sync::IrqMutex;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};

const VBE_INFO_ADDR: usize = 0x5000;

// Копия параметров экрана для экрана паники: читается без блокировок и кучи.
static FB_ADDR: AtomicU64 = AtomicU64::new(0);
static FB_WIDTH: AtomicU64 = AtomicU64::new(0);
static FB_HEIGHT: AtomicU64 = AtomicU64::new(0);
static FB_PITCH: AtomicU64 = AtomicU64::new(0);
static FB_BPP: AtomicU64 = AtomicU64::new(0);

/// Представление цвета в формате 0x00RRGGBB
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Color(pub u32);

impl Color {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self(((r as u32) << 16) | ((g as u32) << 8) | (b as u32))
    }

    #[inline]
    pub const fn r(self) -> u8 {
        ((self.0 >> 16) & 0xFF) as u8
    }

    #[inline]
    pub const fn g(self) -> u8 {
        ((self.0 >> 8) & 0xFF) as u8
    }

    #[inline]
    pub const fn b(self) -> u8 {
        (self.0 & 0xFF) as u8
    }

    /// Линейная интерполяция между двумя цветами (t от 0 до 255)
    #[inline]
    pub fn lerp(self, other: Color, t: u8) -> Color {
        let t = t as u32;
        let inv = 255 - t;
        let r = ((self.r() as u32 * inv + other.r() as u32 * t) / 255) as u8;
        let g = ((self.g() as u32 * inv + other.g() as u32 * t) / 255) as u8;
        let b = ((self.b() as u32 * inv + other.b() as u32 * t) / 255) as u8;
        Color::rgb(r, g, b)
    }

    /// Альфа-смешивание поверх фонового цвета (alpha от 0 до 255)
    #[inline]
    pub fn blend_over(self, bg: Color, alpha: u8) -> Color {
        bg.lerp(self, alpha)
    }
}

/// Прямоугольная область на экране
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    #[inline]
    pub fn contains(&self, px: i32, py: i32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }

    #[inline]
    pub fn inset(&self, pad_x: i32, pad_y: i32) -> Self {
        Self {
            x: self.x + pad_x,
            y: self.y + pad_y,
            w: (self.w - pad_x * 2).max(0),
            h: (self.h - pad_y * 2).max(0),
        }
    }
}

#[derive(Copy, Clone)]
pub struct FramebufferInfo {
    pub addr: usize,
    pub width: usize,
    pub height: usize,
    pub pitch: usize,
    pub bpp: u8,
}

pub struct Canvas {
    fb: FramebufferInfo,
    backbuffer: Vec<u32>,
    clip: Rect,
}

impl Canvas {
    pub fn set_clip(&mut self, rect: Rect) {
        self.clip = rect;
    }

    pub fn reset_clip(&mut self) {
        self.clip = Rect::new(0, 0, self.width(), self.height());
    }

    #[inline]
    pub fn width(&self) -> i32 {
        self.fb.width as i32
    }

    #[inline]
    pub fn height(&self) -> i32 {
        self.fb.height as i32
    }

    #[inline]
    pub fn set_pixel(&mut self, x: i32, y: i32, color: Color) {
        if x < 0 || y < 0 || x >= self.width() || y >= self.height() {
            return;
        }
        if !self.clip.contains(x, y) {
            return;
        }
        let idx = (y as usize) * self.fb.width + (x as usize);
        self.backbuffer[idx] = color.0;
    }

    #[inline]
    pub fn blend_pixel(&mut self, x: i32, y: i32, color: Color, alpha: u8) {
        if x < 0 || y < 0 || x >= self.width() || y >= self.height() {
            return;
        }
        if !self.clip.contains(x, y) {
            return;
        }
        let idx = (y as usize) * self.fb.width + (x as usize);
        let bg = Color(self.backbuffer[idx]);
        self.backbuffer[idx] = color.blend_over(bg, alpha).0;
    }

    pub fn fill_rect(&mut self, rect: Rect, color: Color) {
        let x0 = rect
            .x
            .max(self.clip.x)
            .max(0)
            .min(self.clip.x + self.clip.w)
            .min(self.width()) as usize;
        let y0 = rect
            .y
            .max(self.clip.y)
            .max(0)
            .min(self.clip.y + self.clip.h)
            .min(self.height()) as usize;
        let x1 = (rect.x + rect.w)
            .max(0)
            .min(self.clip.x + self.clip.w)
            .min(self.width()) as usize;
        let y1 = (rect.y + rect.h)
            .max(0)
            .min(self.clip.y + self.clip.h)
            .min(self.height()) as usize;

        if x0 >= x1 || y0 >= y1 {
            return;
        }

        let stride = self.fb.width;
        for py in y0..y1 {
            self.backbuffer[py * stride + x0..py * stride + x1].fill(color.0);
        }
    }

    /// Полупрозрачный прямоугольник (для теней и подложек)
    pub fn fill_rect_alpha(&mut self, rect: Rect, color: Color, alpha: u8) {
        let x0 = rect
            .x
            .max(self.clip.x)
            .max(0)
            .min(self.clip.x + self.clip.w)
            .min(self.width()) as usize;
        let y0 = rect
            .y
            .max(self.clip.y)
            .max(0)
            .min(self.clip.y + self.clip.h)
            .min(self.height()) as usize;
        let x1 = (rect.x + rect.w)
            .max(0)
            .min(self.clip.x + self.clip.w)
            .min(self.width()) as usize;
        let y1 = (rect.y + rect.h)
            .max(0)
            .min(self.clip.y + self.clip.h)
            .min(self.height()) as usize;

        let stride = self.fb.width;
        for py in y0..y1 {
            let row = &mut self.backbuffer[py * stride + x0..py * stride + x1];
            for px in row.iter_mut() {
                let bg = Color(*px);
                *px = color.blend_over(bg, alpha).0;
            }
        }
    }

    /// Прямоугольник со скруглёнными углами и сглаженными углами
    pub fn fill_rounded_rect(&mut self, rect: Rect, radius: i32, color: Color) {
        if rect.w <= 0 || rect.h <= 0 {
            return;
        }
        let r = radius.min(rect.w / 2).min(rect.h / 2);
        if r <= 0 {
            self.fill_rect(rect, color);
            return;
        }

        // Центральная и боковые части
        self.fill_rect(Rect::new(rect.x + r, rect.y, rect.w - 2 * r, rect.h), color);
        self.fill_rect(Rect::new(rect.x, rect.y + r, r, rect.h - 2 * r), color);
        self.fill_rect(
            Rect::new(rect.x + rect.w - r, rect.y + r, r, rect.h - 2 * r),
            color,
        );

        // Углы: сглаживание суперсэмплингом 4x4 (16 подточек на пиксель)
        let scale = 8i64;
        let r8 = (r as i64) * scale;
        let r2 = r8 * r8;
        for dy in 0..r {
            for dx in 0..r {
                let mut covered = 0u32;
                for sy in 0..4 {
                    let vy = r8 - ((dy as i64) * scale + (sy * 2 + 1) as i64);
                    for sx in 0..4 {
                        let vx = r8 - ((dx as i64) * scale + (sx * 2 + 1) as i64);
                        if vx * vx + vy * vy <= r2 {
                            covered += 1;
                        }
                    }
                }
                if covered == 0 {
                    continue;
                }
                let alpha = ((covered * 255 + 8) / 16) as u8;
                let pts = [
                    (rect.x + dx, rect.y + dy),
                    (rect.x + rect.w - 1 - dx, rect.y + dy),
                    (rect.x + dx, rect.y + rect.h - 1 - dy),
                    (rect.x + rect.w - 1 - dx, rect.y + rect.h - 1 - dy),
                ];
                for (px, py) in pts {
                    if covered == 16 {
                        self.set_pixel(px, py, color);
                    } else {
                        self.blend_pixel(px, py, color, alpha);
                    }
                }
            }
        }
    }

    /// Полупрозрачный прямоугольник со скруглёнными углами
    pub fn fill_rounded_rect_alpha(&mut self, rect: Rect, radius: i32, color: Color, alpha: u8) {
        if rect.w <= 0 || rect.h <= 0 || alpha == 0 {
            return;
        }
        let r = radius.min(rect.w / 2).min(rect.h / 2).max(0);
        for dy in 0..rect.h {
            let inset = rounded_row_inset(rect.h, r, dy);
            let w = rect.w - inset * 2;
            if w > 0 {
                self.fill_rect_alpha(Rect::new(rect.x + inset, rect.y + dy, w, 1), color, alpha);
            }
        }
    }

    /// Контур скруглённого прямоугольника
    pub fn draw_rounded_rect_outline(
        &mut self,
        rect: Rect,
        radius: i32,
        thickness: i32,
        color: Color,
    ) {
        self.draw_rounded_rect_outline_inner(rect, radius, thickness, color, 255);
    }

    /// Полупрозрачный контур скруглённого прямоугольника
    pub fn draw_rounded_rect_outline_alpha(
        &mut self,
        rect: Rect,
        radius: i32,
        thickness: i32,
        color: Color,
        alpha: u8,
    ) {
        self.draw_rounded_rect_outline_inner(rect, radius, thickness, color, alpha);
    }

    fn draw_rounded_rect_outline_inner(
        &mut self,
        rect: Rect,
        radius: i32,
        thickness: i32,
        color: Color,
        alpha: u8,
    ) {
        if rect.w <= 0 || rect.h <= 0 || thickness <= 0 || alpha == 0 {
            return;
        }
        let r = radius.min(rect.w / 2).min(rect.h / 2).max(0);
        for dy in 0..rect.h {
            let inset = rounded_row_inset(rect.h, r, dy);
            let w = rect.w - inset * 2;
            if w <= 0 {
                continue;
            }
            if dy < thickness || dy >= rect.h - thickness {
                let seg = Rect::new(rect.x + inset, rect.y + dy, w, 1);
                if alpha == 255 {
                    self.fill_rect(seg, color);
                } else {
                    self.fill_rect_alpha(seg, color, alpha);
                }
            } else {
                let t = thickness.min(w);
                let left = Rect::new(rect.x + inset, rect.y + dy, t, 1);
                let right = Rect::new(rect.x + rect.w - inset - t, rect.y + dy, t, 1);
                if alpha == 255 {
                    self.fill_rect(left, color);
                    self.fill_rect(right, color);
                } else {
                    self.fill_rect_alpha(left, color, alpha);
                    self.fill_rect_alpha(right, color, alpha);
                }
            }
        }
    }

    /// Вертикальный градиент из трёх цветов: верхний, средний, нижний
    pub fn fill_gradient_v3(&mut self, rect: Rect, top: Color, mid: Color, bottom: Color) {
        if rect.w <= 0 || rect.h <= 0 {
            return;
        }
        let h1 = ((rect.h * 55) / 100).max(1).min(rect.h);
        if h1 < rect.h {
            self.fill_gradient_v(Rect::new(rect.x, rect.y, rect.w, h1), top, mid);
            self.fill_gradient_v(
                Rect::new(rect.x, rect.y + h1, rect.w, rect.h - h1),
                mid,
                bottom,
            );
        } else {
            self.fill_gradient_v(rect, top, bottom);
        }
    }

    /// Мягкое круглое свечение с плавным спадом яркости к краю
    pub fn fill_glow(&mut self, cx: i32, cy: i32, radius: i32, color: Color, max_alpha: u8) {
        if radius <= 0 || max_alpha == 0 {
            return;
        }
        let r = radius;
        let r2 = (r as i64) * (r as i64);
        let x0 = (cx - r).max(self.clip.x).max(0);
        let y0 = (cy - r).max(self.clip.y).max(0);
        let x1 = (cx + r + 1)
            .min(self.clip.x + self.clip.w)
            .min(self.width());
        let y1 = (cy + r + 1)
            .min(self.clip.y + self.clip.h)
            .min(self.height());
        for y in y0..y1 {
            for x in x0..x1 {
                let dx = (x - cx) as i64;
                let dy = (y - cy) as i64;
                let d2 = dx * dx + dy * dy;
                if d2 <= r2 {
                    let f = r2 - d2;
                    let a = (f * f * (max_alpha as i64)) / (r2 * r2);
                    if a > 0 {
                        self.blend_pixel(x, y, color, a.min(255) as u8);
                    }
                }
            }
        }
    }

    pub fn draw_rect_outline_alpha(&mut self, rect: Rect, thickness: i32, color: Color, alpha: u8) {
        self.fill_rect_alpha(Rect::new(rect.x, rect.y, rect.w, thickness), color, alpha);
        self.fill_rect_alpha(
            Rect::new(rect.x, rect.y + rect.h - thickness, rect.w, thickness),
            color,
            alpha,
        );
        self.fill_rect_alpha(Rect::new(rect.x, rect.y, thickness, rect.h), color, alpha);
        self.fill_rect_alpha(
            Rect::new(rect.x + rect.w - thickness, rect.y, thickness, rect.h),
            color,
            alpha,
        );
    }

    pub fn draw_rect_outline(&mut self, rect: Rect, thickness: i32, color: Color) {
        self.fill_rect(Rect::new(rect.x, rect.y, rect.w, thickness), color);
        self.fill_rect(
            Rect::new(rect.x, rect.y + rect.h - thickness, rect.w, thickness),
            color,
        );
        self.fill_rect(Rect::new(rect.x, rect.y, thickness, rect.h), color);
        self.fill_rect(
            Rect::new(rect.x + rect.w - thickness, rect.y, thickness, rect.h),
            color,
        );
    }

    /// Вертикальный линейный градиент
    pub fn draw_circle_outline(&mut self, cx: i32, cy: i32, radius: i32, color: Color, alpha: u8) {
        if radius <= 0 {
            return;
        }
        // Bresenham circle
        let mut x = radius;
        let mut y = 0i32;
        let mut err = 0i32;
        while x >= y {
            let pts = [
                (cx + x, cy + y),
                (cx + y, cy + x),
                (cx - y, cy + x),
                (cx - x, cy + y),
                (cx - x, cy - y),
                (cx - y, cy - x),
                (cx + y, cy - x),
                (cx + x, cy - y),
            ];
            for (px, py) in pts {
                self.blend_pixel(px, py, color, alpha);
            }
            y += 1;
            err += 1 + 2 * y;
            if 2 * (err - x) + 1 > 0 {
                x -= 1;
                err += 1 - 2 * x;
            }
        }
    }

    pub fn fill_gradient_v(&mut self, rect: Rect, top: Color, bottom: Color) {
        if rect.h <= 0 {
            return;
        }
        let denom = (rect.h - 1).max(1);
        for dy in 0..rect.h {
            let t = ((dy * 255) / denom) as u8;
            let row_color = top.lerp(bottom, t);
            self.fill_rect(Rect::new(rect.x, rect.y + dy, rect.w, 1), row_color);
        }
    }

    pub fn draw_char(&mut self, x: i32, y: i32, ch: char, color: Color, scale: i32) {
        let bitmap = font::glyph(ch);
        #[inline]
        fn bit_set(bm: &[u8; 16], r: i32, c: i32) -> bool {
            if !(0..16).contains(&r) || !(0..8).contains(&c) {
                return false;
            }
            // В глифах 8x16 старший бит (0x80) соответствует левому пикселю (col 0)
            (bm[r as usize] & (0x80 >> c)) != 0
        }

        for r in 0..16i32 {
            let py = y + r * scale;
            for c in 0..8i32 {
                let px = x + c * scale;
                if bit_set(bitmap, r, c) {
                    if scale == 1 {
                        self.set_pixel(px, py, color);
                    } else {
                        self.fill_rect(Rect::new(px, py, scale, scale), color);
                    }
                } else if scale == 1 {
                    // Мягкое полутоновое сглаживание диагональных ступенек контура
                    let up = bit_set(bitmap, r - 1, c);
                    let down = bit_set(bitmap, r + 1, c);
                    let left = bit_set(bitmap, r, c - 1);
                    let right = bit_set(bitmap, r, c + 1);
                    let diag_corners = (up && left && !bit_set(bitmap, r - 1, c - 1)) as u8
                        + (up && right && !bit_set(bitmap, r - 1, c + 1)) as u8
                        + (down && left && !bit_set(bitmap, r + 1, c - 1)) as u8
                        + (down && right && !bit_set(bitmap, r + 1, c + 1)) as u8;
                    if diag_corners > 0 {
                        self.blend_pixel(px, py, color, 58 * diag_corners);
                    }
                }
            }
        }
    }

    pub fn draw_text(&mut self, mut x: i32, y: i32, text: &str, color: Color, scale: i32) {
        let step = 8 * scale;
        for b in text.chars() {
            self.draw_char(x, y, b, color, scale);
            x += step;
        }
    }

    /// Выводит прямоугольную область backbuffer в видеопамять.
    fn present_rect(&self, rect: Rect) {
        let w = self.fb.width;
        let h = self.fb.height;
        let pitch = self.fb.pitch;
        let addr = self.fb.addr;

        let x0 = rect.x.max(0).min(w as i32) as usize;
        let x1 = (rect.x + rect.w).max(0).min(w as i32) as usize;
        let y0 = rect.y.max(0).min(h as i32) as usize;
        let y1 = (rect.y + rect.h).max(0).min(h as i32) as usize;
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let len = x1 - x0;

        if self.fb.bpp == 32 {
            for y in y0..y1 {
                let src = &self.backbuffer[y * w + x0..y * w + x1];
                let dst = (addr + y * pitch) as *mut u32;
                unsafe {
                    core::ptr::copy_nonoverlapping(src.as_ptr(), dst.add(x0), len);
                }
            }
        } else if self.fb.bpp == 24 {
            for y in y0..y1 {
                let src = &self.backbuffer[y * w + x0..y * w + x1];
                let dst_row = (addr + y * pitch) as *mut u8;
                for (i, &pixel) in src.iter().enumerate() {
                    let c = Color(pixel);
                    unsafe {
                        let p = dst_row.add((x0 + i) * 3);
                        core::ptr::write_volatile(p, c.b());
                        core::ptr::write_volatile(p.add(1), c.g());
                        core::ptr::write_volatile(p.add(2), c.r());
                    }
                }
            }
        }
    }

    fn present(&self) {
        self.present_rect(Rect::new(0, 0, self.fb.width as i32, self.fb.height as i32));
    }

    fn present_row(&self, y: usize) {
        if y >= self.fb.height {
            return;
        }
        let w = self.fb.width;
        let src = &self.backbuffer[y * w..(y + 1) * w];
        let dst_addr = self.fb.addr + y * self.fb.pitch;
        if self.fb.bpp == 32 {
            let dst = dst_addr as *mut u32;
            unsafe {
                core::ptr::copy_nonoverlapping(src.as_ptr(), dst, w);
            }
        } else if self.fb.bpp == 24 {
            let dst_row = dst_addr as *mut u8;
            for (x, &pixel) in src.iter().enumerate() {
                let c = Color(pixel);
                unsafe {
                    let p = dst_row.add(x * 3);
                    core::ptr::write_volatile(p, c.b());
                    core::ptr::write_volatile(p.add(1), c.g());
                    core::ptr::write_volatile(p.add(2), c.r());
                }
            }
        }
    }
}

/// Горизонтальный отступ строки для скруглённого прямоугольника
#[inline]
fn rounded_row_inset(total_h: i32, r: i32, dy: i32) -> i32 {
    if r <= 0 || dy < 0 || dy >= total_h {
        return 0;
    }
    let d = if dy < r {
        r - 1 - dy
    } else if dy >= total_h - r {
        dy - (total_h - r)
    } else {
        return 0;
    };
    let r_sq = r * r;
    for dx in 0..r {
        let ox = r - 1 - dx;
        if ox * ox + d * d <= r_sq {
            return dx;
        }
    }
    r
}

static CANVAS: IrqMutex<Option<Canvas>> = IrqMutex::new(None);
static FRAME_CACHE: IrqMutex<Option<Vec<u32>>> = IrqMutex::new(None);

/// Читает регистр DISPI (Bochs/QEMU/VirtualBox). Возвращает 0, если интерфейс недоступен.
unsafe fn dispi_read(index: u16) -> u16 {
    crate::io::outw(0x01CE, index);
    crate::io::inw(0x01CF)
}

pub fn init() -> Option<(usize, usize)> {
    unsafe {
        let base = VBE_INFO_ADDR as *const u8;
        // Разрешение берём из DISPI; если он недоступен — из VBE ModeInfoBlock
        // (0x0114), который заполнил загрузчик. Размеры не зашиты в код.
        let (width, height, bpp) = {
            let w = dispi_read(1) as usize;
            let h = dispi_read(2) as usize;
            let b = dispi_read(3) as u8;
            if (320..=4096).contains(&w) && (200..=2160).contains(&h) && (b == 24 || b == 32) {
                (w, h, b)
            } else {
                let vb_w = core::ptr::read_unaligned(base.add(18) as *const u16) as usize;
                let vb_h = core::ptr::read_unaligned(base.add(20) as *const u16) as usize;
                let vb_b = core::ptr::read_volatile(base.add(25));
                (vb_w, vb_h, vb_b)
            }
        };
        if width == 0 || height == 0 || (bpp != 24 && bpp != 32) {
            return None;
        }
        let mut pitch = core::ptr::read_unaligned(base.add(16) as *const u16) as usize;
        if pitch < width * (bpp as usize / 8) {
            pitch = width * (bpp as usize / 8);
        }
        // LFB-адрес берём из PCI BAR видеокарты (QEMU 0xFD000000,
        // VirtualBox 0xE0000000); запасной вариант — VBE ModeInfoBlock.
        let mut addr = 0usize;
        for dev in crate::pci::scan_bus() {
            if dev.class_code == 0x03 {
                crate::pci::enable_bus_master_and_mem(dev.bus, dev.slot, dev.func);
                let bar = crate::pci::read_bar64(dev.bus, dev.slot, dev.func);
                if bar != 0 && addr == 0 {
                    addr = bar as usize;
                }
            }
        }
        if addr == 0 {
            addr = core::ptr::read_unaligned(base.add(40) as *const u32) as usize;
        }

        if addr != 0 && width > 0 && height > 0 {
            let fb = FramebufferInfo {
                addr,
                width,
                height,
                pitch,
                bpp,
            };
            FB_ADDR.store(addr as u64, Ordering::Relaxed);
            FB_WIDTH.store(width as u64, Ordering::Relaxed);
            FB_HEIGHT.store(height as u64, Ordering::Relaxed);
            FB_PITCH.store(pitch as u64, Ordering::Relaxed);
            FB_BPP.store(bpp as u64, Ordering::Relaxed);
            let backbuffer = vec![0x000F766E; width * height];
            let clip = Rect::new(0, 0, width as i32, height as i32);
            *CANVAS.lock() = Some(Canvas {
                fb,
                backbuffer,
                clip,
            });
            return Some((width, height));
        }
        None
    }
}

/// Рисует курсор: восстанавливает старую и новую области из кэша кадра,
/// вызывает draw_fn и выводит на экран только объединённый прямоугольник.
pub fn update_cursor<F: FnOnce(&mut Canvas)>(old_rect: Rect, new_rect: Rect, draw_fn: F) {
    let mut guard = CANVAS.lock();
    if let Some(ref mut canvas) = *guard {
        {
            let cache = FRAME_CACHE.lock();
            if let Some(ref cached) = *cache {
                let w = canvas.fb.width;
                let h = canvas.fb.height;
                if cached.len() == canvas.backbuffer.len() {
                    // Восстанавливаем из кэша области старого и нового курсора.
                    for r in [old_rect, new_rect] {
                        let x0 = r.x.max(0) as usize;
                        let y0 = r.y.max(0) as usize;
                        let x1 = (r.x + r.w).max(0).min(w as i32) as usize;
                        let y1 = (r.y + r.h).max(0).min(h as i32) as usize;
                        if x0 >= x1 || y0 >= y1 {
                            continue;
                        }
                        let len = x1 - x0;
                        for py in y0..y1 {
                            let src = py * w + x0;
                            let dst = py * w + x0;
                            canvas.backbuffer[dst..dst + len]
                                .copy_from_slice(&cached[src..src + len]);
                        }
                    }
                }
            }
        }
        draw_fn(canvas);
        let x0 = old_rect.x.min(new_rect.x);
        let y0 = old_rect.y.min(new_rect.y);
        let x1 = (old_rect.x + old_rect.w).max(new_rect.x + new_rect.w);
        let y1 = (old_rect.y + old_rect.h).max(new_rect.y + new_rect.h);
        canvas.present_rect(Rect::new(x0, y0, x1 - x0, y1 - y0));
    }
}

/// Выполняет отрисовку кадра. В видеопамять и кэш кадра попадают только
/// изменившиеся строки, а не весь буфер целиком.
pub fn render_frame<F: FnOnce(&mut Canvas)>(draw_fn: F) {
    let mut guard = CANVAS.lock();
    if let Some(ref mut canvas) = *guard {
        draw_fn(canvas);
        let w = canvas.fb.width;
        let h = canvas.fb.height;
        let mut cache_guard = FRAME_CACHE.lock();
        let cache_ready = matches!(
            cache_guard.as_ref(),
            Some(v) if v.len() == canvas.backbuffer.len()
        );
        if !cache_ready {
            *cache_guard = Some(canvas.backbuffer.clone());
            drop(cache_guard);
            canvas.present();
            return;
        }
        let cache = cache_guard.as_mut().unwrap();
        for y in 0..h {
            let start = y * w;
            let end = start + w;
            if cache[start..end] != canvas.backbuffer[start..end] {
                cache[start..end].copy_from_slice(&canvas.backbuffer[start..end]);
                canvas.present_row(y);
            }
        }
    }
}

pub fn emergency_clear(color: Color) {
    render_frame(|c| {
        let full = Rect::new(0, 0, c.width(), c.height());
        c.fill_rect(full, color);
    });
}

/// Аварийный экран: пишет текст прямо в видеопамять, без Canvas,
/// блокировок и кучи. Безопасно вызывать из паники и обработчика исключений.
pub fn panic_screen(text: &str) {
    let addr = FB_ADDR.load(Ordering::Relaxed) as usize;
    let w = FB_WIDTH.load(Ordering::Relaxed) as usize;
    let h = FB_HEIGHT.load(Ordering::Relaxed) as usize;
    let pitch = FB_PITCH.load(Ordering::Relaxed) as usize;
    let bpp = FB_BPP.load(Ordering::Relaxed);
    if addr == 0 || w == 0 || h == 0 || (bpp != 24 && bpp != 32) {
        return;
    }

    let bg = Color::rgb(80, 0, 0);
    let fg = Color::rgb(255, 255, 255);

    unsafe {
        for y in 0..h {
            let row = (addr + y * pitch) as *mut u8;
            for x in 0..w {
                write_px(row, bpp, x, bg);
            }
        }
    }

    let scale = 2i32;
    let glyph_w = 8 * scale;
    let glyph_h = 16 * scale;
    let margin = 16i32;
    let step_x = glyph_w + 1;
    let mut x = margin;
    let mut y = margin;
    let max_x = w as i32 - margin;

    for ch in text.chars() {
        if ch == '\r' {
            continue;
        }
        if ch == '\n' || x + glyph_w > max_x {
            x = margin;
            y += glyph_h + 4;
            if y + glyph_h > h as i32 - margin {
                break;
            }
            if ch == '\n' {
                continue;
            }
        }
        let bitmap = font::glyph(ch);
        unsafe {
            for (r, &bits) in bitmap.iter().enumerate() {
                for c in 0..8usize {
                    if (bits & (0x80 >> c)) != 0 {
                        for sy in 0..scale {
                            let py = y + r as i32 * scale + sy;
                            if py < 0 || py >= h as i32 {
                                continue;
                            }
                            let row = (addr + py as usize * pitch) as *mut u8;
                            for sx in 0..scale {
                                let px = x + c as i32 * scale + sx;
                                if px >= 0 && px < w as i32 {
                                    write_px(row, bpp, px as usize, fg);
                                }
                            }
                        }
                    }
                }
            }
        }
        x += step_x;
    }
}

#[inline]
unsafe fn write_px(row: *mut u8, bpp: u64, x: usize, color: Color) {
    if bpp == 32 {
        let p = row as *mut u32;
        core::ptr::write_volatile(p.add(x), color.0);
    } else {
        let p = row.add(x * 3);
        core::ptr::write_volatile(p, color.b());
        core::ptr::write_volatile(p.add(1), color.g());
        core::ptr::write_volatile(p.add(2), color.r());
    }
}
