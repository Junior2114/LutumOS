//! IDT, PIC, обработчики исключений, IRQ и системных вызовов.

use crate::fatal;
use crate::io::outb;
use crate::sync::SyncCell;
use crate::{keyboard, mouse, sched, serial, terminal, timer, user};

const IDT_ENTRIES: usize = 256;
const KERNEL_CODE_SEG: u16 = 0x08;

#[repr(C, packed)]
#[derive(Copy, Clone)]
struct IdtEntry {
    offset_low: u16,
    selector: u16,
    ist: u8,
    type_attr: u8,
    offset_mid: u16,
    offset_high: u32,
    zero: u32,
}

impl IdtEntry {
    const fn empty() -> Self {
        Self {
            offset_low: 0,
            selector: 0,
            ist: 0,
            type_attr: 0,
            offset_mid: 0,
            offset_high: 0,
            zero: 0,
        }
    }
}

#[repr(C, packed)]
struct IdtPtr {
    limit: u16,
    base: u64,
}

#[repr(C)]
pub struct InterruptFrame {
    pub r15: u64,
    pub r14: u64,
    pub r13: u64,
    pub r12: u64,
    pub r11: u64,
    pub r10: u64,
    pub r9: u64,
    pub r8: u64,
    pub rdi: u64,
    pub rsi: u64,
    pub rbp: u64,
    pub rbx: u64,
    pub rdx: u64,
    pub rcx: u64,
    pub rax: u64,
    pub int_no: u64,
    pub err_code: u64,
    pub rip: u64,
    pub cs: u64,
    pub rflags: u64,
    pub rsp: u64,
    pub ss: u64,
}

static IDT: SyncCell<[IdtEntry; IDT_ENTRIES]> = SyncCell::new([IdtEntry::empty(); IDT_ENTRIES]);
static IDTP: SyncCell<IdtPtr> = SyncCell::new(IdtPtr { limit: 0, base: 0 });

extern "C" {
    fn idt_flush(idtp_addr: u64);

    fn isr0();
    fn isr1();
    fn isr2();
    fn isr3();
    fn isr4();
    fn isr5();
    fn isr6();
    fn isr7();
    fn isr8();
    fn isr9();
    fn isr10();
    fn isr11();
    fn isr12();
    fn isr13();
    fn isr14();
    fn isr15();
    fn isr16();
    fn isr17();
    fn isr18();
    fn isr19();
    fn isr20();
    fn isr21();
    fn isr22();
    fn isr23();
    fn isr24();
    fn isr25();
    fn isr26();
    fn isr27();
    fn isr28();
    fn isr29();
    fn isr30();
    fn isr31();

    fn irq0();
    fn irq1();
    fn irq2();
    fn irq3();
    fn irq4();
    fn irq5();
    fn irq6();
    fn irq7();
    fn irq8();
    fn irq9();
    fn irq10();
    fn irq11();
    fn irq12();
    fn irq13();
    fn irq14();
    fn irq15();

    fn syscall_isr();
}

unsafe fn set_gate(num: usize, handler: unsafe extern "C" fn(), flags: u8) {
    let addr = handler as usize as u64;
    let table = &mut *IDT.get();
    table[num] = IdtEntry {
        offset_low: (addr & 0xFFFF) as u16,
        selector: KERNEL_CODE_SEG,
        ist: if num == 8 { 1 } else { 0 },
        type_attr: flags,
        offset_mid: ((addr >> 16) & 0xFFFF) as u16,
        offset_high: ((addr >> 32) & 0xFFFFFFFF) as u32,
        zero: 0,
    };
}

unsafe fn pic_remap() {
    outb(0x20, 0x11);
    outb(0xA0, 0x11);
    outb(0x21, 0x20);
    outb(0xA1, 0x28);
    outb(0x21, 0x04);
    outb(0xA1, 0x02);
    outb(0x21, 0x01);
    outb(0xA1, 0x01);

    // Master PIC: разрешаем IRQ0 (таймер), IRQ1 (клавиатура) и IRQ2 (каскад Slave PIC) -> 1111 1000 = 0xF8
    outb(0x21, 0xF8);
    // Slave PIC: разрешаем IRQ12 (мышь PS/2, бит 4 в Slave PIC) -> 1110 1111 = 0xEF
    outb(0xA1, 0xEF);
}

#[no_mangle]
pub extern "C" fn rust_isr_handler(frame: &InterruptFrame) {
    // Исключение из ring 3 не должно ронять ядро: завершаем пользовательскую задачу.
    if (frame.cs & 3) == 3 {
        let cr2: u64;
        unsafe {
            core::arch::asm!("mov {}, cr2", out(reg) cr2, options(nomem, nostack));
        }
        let msg = alloc::format!(
            "[ring3] fault: vector {} ({}) err=0x{:x} rip=0x{:x} cr2=0x{:x}. Task killed, kernel continues.",
            frame.int_no,
            fatal::exception_name(frame.int_no),
            frame.err_code,
            frame.rip,
            cr2
        );
        serial::write_str(&msg);
        serial::write_str("\n");
        terminal::println_colored(&msg, terminal::COL_FG_RED);
        user::exit_to_kernel(-1);
    }
    fatal::report_exception(
        frame.int_no,
        frame.err_code,
        frame.rip,
        frame.rsp,
        frame.rflags,
    )
}

#[no_mangle]
pub extern "C" fn rust_syscall_handler(frame: &mut InterruptFrame) {
    let result = crate::syscall::dispatch(frame.rax, frame.rdi, frame.rsi, frame.rdx, frame.r10);
    frame.rax = result;
}

#[no_mangle]
pub extern "C" fn rust_irq_handler(frame: &InterruptFrame) {
    match frame.int_no {
        32 => {
            timer::tick();
            sched::tick();
        }
        33 => keyboard::handle_irq(),
        44 => mouse::handle_irq(),
        _ => {}
    }

    unsafe {
        if frame.int_no >= 40 {
            outb(0xA0, 0x20);
        }
        outb(0x20, 0x20);
    }

    // Таймер: после EOI вытесняем текущую задачу, если истёк квант.
    if frame.int_no == 32 {
        sched::preempt();
    }
}

pub fn init() {
    unsafe {
        pic_remap();

        let isrs: [unsafe extern "C" fn(); 32] = [
            isr0, isr1, isr2, isr3, isr4, isr5, isr6, isr7, isr8, isr9, isr10, isr11, isr12, isr13,
            isr14, isr15, isr16, isr17, isr18, isr19, isr20, isr21, isr22, isr23, isr24, isr25,
            isr26, isr27, isr28, isr29, isr30, isr31,
        ];
        for (i, &handler) in isrs.iter().enumerate() {
            set_gate(i, handler, 0x8E);
        }

        let irqs: [unsafe extern "C" fn(); 16] = [
            irq0, irq1, irq2, irq3, irq4, irq5, irq6, irq7, irq8, irq9, irq10, irq11, irq12, irq13,
            irq14, irq15,
        ];
        for (i, &handler) in irqs.iter().enumerate() {
            set_gate(32 + i, handler, 0x8E);
        }

        // Системный вызов int 0x80: шлюз доступен из ring 3 (DPL = 3).
        set_gate(128, syscall_isr, 0xEE);

        let ptr = &mut *IDTP.get();
        ptr.limit = (core::mem::size_of::<[IdtEntry; IDT_ENTRIES]>() - 1) as u16;
        ptr.base = IDT.get() as u64;

        idt_flush(ptr as *const IdtPtr as u64);
    }
}
