//! Аварийная диагностика ядра: паники и исключения CPU.
//! Код не использует кучу и блокировки, поэтому работает даже при
//! повреждённом аллокаторе или занятой блокировке.

use crate::serial;
use core::arch::asm;
use core::fmt::{self, Write};
use core::panic::PanicInfo;

const BUF_SIZE: usize = 1024;

struct FixedBuf {
    buf: [u8; BUF_SIZE],
    len: usize,
}

impl FixedBuf {
    const fn new() -> Self {
        Self {
            buf: [0; BUF_SIZE],
            len: 0,
        }
    }

    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.buf[..self.len]).unwrap_or("<invalid utf8>")
    }
}

impl fmt::Write for FixedBuf {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for ch in s.chars() {
            let mut tmp = [0u8; 4];
            let enc = ch.encode_utf8(&mut tmp);
            let need = enc.len();
            if self.len + need > BUF_SIZE {
                break;
            }
            self.buf[self.len..self.len + need].copy_from_slice(enc.as_bytes());
            self.len += need;
        }
        Ok(())
    }
}

pub fn exception_name(int_no: u64) -> &'static str {
    match int_no {
        0 => "Division by zero (#DE)",
        1 => "Debug (#DB)",
        2 => "Non-maskable interrupt (#NMI)",
        3 => "Breakpoint (#BP)",
        4 => "Overflow (#OF)",
        5 => "Bound range exceeded (#BR)",
        6 => "Invalid opcode (#UD)",
        7 => "Device not available (#NM)",
        8 => "Double fault (#DF)",
        10 => "Invalid TSS (#TS)",
        11 => "Segment not present (#NP)",
        12 => "Stack-segment fault (#SS)",
        13 => "General protection fault (#GP)",
        14 => "Page fault (#PF)",
        16 => "x87 floating-point (#MF)",
        17 => "Alignment check (#AC)",
        18 => "Machine check (#MC)",
        19 => "SIMD floating-point (#XM)",
        20 => "Virtualization (#VE)",
        30 => "Security (#SX)",
        _ => "Unknown exception",
    }
}

fn finish(text: &str) -> ! {
    unsafe {
        asm!("cli", options(nomem, nostack));
    }
    serial::write_str(text);
    crate::graphics::panic_screen(text);
    loop {
        unsafe {
            asm!("cli; hlt", options(nomem, nostack));
        }
    }
}

pub fn report_panic(info: &PanicInfo) -> ! {
    let mut out = FixedBuf::new();
    let _ = writeln!(&mut out, "LutumOS KERNEL PANIC");
    let mut msg = FixedBuf::new();
    let _ = write!(&mut msg, "{}", info.message());
    let _ = writeln!(&mut out, "message: {}", msg.as_str());
    if let Some(loc) = info.location() {
        let _ = writeln!(
            &mut out,
            "location: {}:{}:{}",
            loc.file(),
            loc.line(),
            loc.column()
        );
    }
    let _ = writeln!(&mut out, "System halted. Details are on COM1.");
    finish(out.as_str())
}

pub fn report_exception(int_no: u64, err_code: u64, rip: u64, rsp: u64, rflags: u64) -> ! {
    let cr2: u64;
    unsafe {
        asm!("mov {}, cr2", out(reg) cr2, options(nomem, nostack));
    }

    let mut out = FixedBuf::new();
    let _ = writeln!(&mut out, "LutumOS CPU EXCEPTION");
    let _ = writeln!(
        &mut out,
        "vector {}: {}",
        int_no,
        exception_name(int_no)
    );
    let _ = writeln!(&mut out, "error code: 0x{:016x}", err_code);
    let _ = writeln!(&mut out, "RIP:        0x{:016x}", rip);
    let _ = writeln!(&mut out, "RSP:        0x{:016x}", rsp);
    let _ = writeln!(&mut out, "RFLAGS:     0x{:016x}", rflags);
    if int_no == 14 {
        let _ = writeln!(&mut out, "CR2:        0x{:016x}", cr2);
    }
    let _ = writeln!(&mut out, "System halted. Details are on COM1.");
    finish(out.as_str())
}
