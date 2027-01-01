//! Порты ввода-вывода x86 (in/out).

use core::arch::asm;

/// # Safety
/// Caller must ensure `port` refers to a valid I/O port and that writing `val`
/// there is safe in the current execution context.
#[inline]
pub unsafe fn outb(port: u16, val: u8) {
    asm!("out dx, al", in("dx") port, in("al") val, options(nomem, nostack, preserves_flags));
}

/// # Safety
/// Caller must ensure `port` refers to a valid I/O port.
#[inline]
pub unsafe fn inb(port: u16) -> u8 {
    let ret: u8;
    asm!("in al, dx", out("al") ret, in("dx") port, options(nomem, nostack, preserves_flags));
    ret
}

/// # Safety
/// Caller must ensure `port` refers to a valid 32-bit I/O port.
#[inline]
pub unsafe fn outl(port: u16, val: u32) {
    asm!("out dx, eax", in("dx") port, in("eax") val, options(nomem, nostack, preserves_flags));
}

/// # Safety
/// Caller must ensure `port` refers to a valid 32-bit I/O port.
#[inline]
pub unsafe fn inl(port: u16) -> u32 {
    let ret: u32;
    asm!("in eax, dx", out("eax") ret, in("dx") port, options(nomem, nostack, preserves_flags));
    ret
}

/// # Safety
/// Caller must ensure `port` refers to a valid 16-bit I/O port.
#[inline]
pub unsafe fn inw(port: u16) -> u16 {
    let ret: u16;
    core::arch::asm!("in ax, dx", out("ax") ret, in("dx") port, options(nomem, nostack, preserves_flags));
    ret
}

/// # Safety
/// Caller must ensure `port` refers to a valid 16-bit I/O port.
#[inline]
pub unsafe fn outw(port: u16, val: u16) {
    core::arch::asm!("out dx, ax", in("dx") port, in("ax") val, options(nomem, nostack, preserves_flags));
}
