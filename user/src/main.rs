#![no_std]
#![no_main]

//! Пользовательская программа LutumOS. Работает в ring 3 и общается с ядром
//! только через системные вызовы int 0x80.

use core::arch::{asm, global_asm};

#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    loop {
        unsafe {
            asm!("ud2", options(noreturn));
        }
    }
}

const SYS_WRITE: u64 = 1;
const SYS_EXIT: u64 = 2;
const SYS_GET_TICKS: u64 = 3;
const SYS_MEMINFO: u64 = 4;
const SYS_WRITE_FILE: u64 = 5;
const SYS_READ_FILE: u64 = 6;

global_asm!(
    ".section .text.start",
    ".global _start",
    "_start:",
    "xor rbp, rbp",
    "call rust_main",
    "1: jmp 1b",
);

#[inline]
unsafe fn syscall0(num: u64) -> u64 {
    let ret: u64;
    asm!("int 0x80", inlateout("rax") num => ret);
    ret
}

#[inline]
unsafe fn syscall1(num: u64, a1: u64) -> u64 {
    let ret: u64;
    asm!("int 0x80", inlateout("rax") num => ret, in("rdi") a1);
    ret
}

#[inline]
unsafe fn syscall3(num: u64, a1: u64, a2: u64, a3: u64) -> u64 {
    let ret: u64;
    asm!(
        "int 0x80",
        inlateout("rax") num => ret,
        in("rdi") a1,
        in("rsi") a2,
        in("rdx") a3,
    );
    ret
}

#[inline]
unsafe fn syscall4(num: u64, a1: u64, a2: u64, a3: u64, a4: u64) -> u64 {
    let ret: u64;
    asm!(
        "int 0x80",
        inlateout("rax") num => ret,
        in("rdi") a1,
        in("rsi") a2,
        in("rdx") a3,
        in("r10") a4,
    );
    ret
}

fn write_bytes(bytes: &[u8]) {
    unsafe {
        syscall3(SYS_WRITE, 1, bytes.as_ptr() as u64, bytes.len() as u64);
    }
}

fn write_str(s: &str) {
    write_bytes(s.as_bytes());
}

fn write_u64(mut n: u64) {
    if n == 0 {
        write_str("0");
        return;
    }
    let mut digits = [0u8; 20];
    let mut len = 0usize;
    while n > 0 {
        digits[len] = b'0' + (n % 10) as u8;
        len += 1;
        n /= 10;
    }
    let mut out = [0u8; 20];
    for i in 0..len {
        out[i] = digits[len - 1 - i];
    }
    write_bytes(&out[..len]);
}

fn write_hex(mut n: u64) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut digits = [0u8; 16];
    let mut len = 0usize;
    loop {
        digits[len] = HEX[(n & 0xF) as usize];
        len += 1;
        n >>= 4;
        if n == 0 {
            break;
        }
    }
    let mut out = [0u8; 16];
    for i in 0..len {
        out[i] = digits[len - 1 - i];
    }
    write_bytes(&out[..len]);
}

#[no_mangle]
pub extern "C" fn rust_main() -> ! {
    let cs: u64;
    unsafe {
        asm!("mov {}, cs", out(reg) cs, options(nomem, nostack, preserves_flags));
    }
    write_str("[ring3] Hello from LutumOS user mode! CS=0x");
    write_hex(cs);
    write_str(", CPL=");
    write_u64(cs & 3);
    write_str("\n");

    let ticks = unsafe { syscall0(SYS_GET_TICKS) };
    write_str("[ring3] timer ticks = ");
    write_u64(ticks);
    write_str("\n");

    let mut mem = [0u64; 3];
    let r = unsafe { syscall1(SYS_MEMINFO, mem.as_mut_ptr() as u64) };
    if r == 0 {
        write_str("[ring3] RAM total=");
        write_u64(mem[0] / 1024);
        write_str(" MB, used=");
        write_u64(mem[1] / 1024);
        write_str(" MB\n");
    } else {
        write_str("[ring3] SYS_MEMINFO failed, code=");
        write_u64(r);
        write_str("\n");
    }

    let path = b"/Users/from_ring3.txt";
    let content = b"Hello from ring 3! This file was written via SYS_WRITE_FILE.\n";
    let r = unsafe {
        syscall4(
            SYS_WRITE_FILE,
            path.as_ptr() as u64,
            path.len() as u64,
            content.as_ptr() as u64,
            content.len() as u64,
        )
    };
    if r == 0 {
        write_str("[ring3] SYS_WRITE_FILE: /Users/from_ring3.txt created\n");
    } else {
        write_str("[ring3] SYS_WRITE_FILE failed, code=");
        write_u64(r);
        write_str("\n");
    }

    let mut buf = [0u8; 128];
    let n = unsafe {
        syscall4(
            SYS_READ_FILE,
            path.as_ptr() as u64,
            path.len() as u64,
            buf.as_mut_ptr() as u64,
            buf.len() as u64,
        )
    };
    if (n as i64) > 0 && n <= buf.len() as u64 {
        write_str("[ring3] SYS_READ_FILE: ");
        write_bytes(&buf[..n as usize]);
    } else {
        write_str("[ring3] SYS_READ_FILE failed\n");
    }

    let _ = SYS_EXIT;
    unsafe {
        syscall1(SYS_EXIT, 0);
    }
    loop {}
}
