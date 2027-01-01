#![allow(suspicious_runtime_symbol_definitions)]
#![no_std]

//! Ядро LutumOS: точка входа и функции работы с памятью.

extern crate alloc;

pub mod ata;
pub mod desktop;
pub mod editor;
pub mod explorer;
pub mod fatal;
pub mod font;
pub mod gdt;
pub mod graphics;
pub mod heap;
pub mod idt;
pub mod io;
pub mod keyboard;
pub mod lutumfs;
pub mod mouse;
pub mod nvme;
pub mod pci;
pub mod pmm;
pub mod rtc;
pub mod sched;
pub mod serial;
pub mod sync;
pub mod syscall;
pub mod sysmon;
pub mod terminal;
pub mod timer;
pub mod user;
pub mod vmm;

use core::arch::asm;
use core::panic::PanicInfo;

#[no_mangle]
pub extern "C" fn kmain() -> ! {
    serial::init();
    gdt::init();
    idt::init();
    pmm::init_from_e820();
    heap::ALLOCATOR.init();
    timer::init(100);
    terminal::init();
    ata::init();
    nvme::init();
    lutumfs::init();
    explorer::init();
    editor::init();
    sysmon::init();

    if let Some((width, height)) = graphics::init() {
        mouse::init(width, height);
        desktop::init(width, height);
    }

    // Вытесняющий планировщик: регистрируем текущую (idle) задачу и
    // запускаем две фоновые задачи для демонстрации многозадачности.
    sched::init();
    sched::spawn_named("demo-a", sched::Priority::Normal, demo_task_a);
    sched::spawn_named("demo-b", sched::Priority::Normal, demo_task_b);

    // Демонстрация: запускаем пользовательскую программу в ring 3.
    // Она работает до sti: прерывания в ring 3 запрещены, управление
    // возвращается в ядро по системному вызову exit.
    let _ = user::run_demo();

    unsafe {
        asm!("sti", options(nomem, nostack));
    }

    loop {
        let mut ui_dirty = terminal::take_dirty() | explorer::take_dirty() | editor::take_dirty();
        while let Some(ev) = keyboard::pop_event() {
            if desktop::is_terminal_open() {
                if terminal::handle_key_event(ev) {
                    ui_dirty = true;
                }
            } else if desktop::is_explorer_input_active() {
                if explorer::handle_key_event(ev) {
                    ui_dirty = true;
                }
            } else if desktop::is_editor_input_active() && editor::handle_key_event(ev) {
                ui_dirty = true;
            }
        }

        let (mx, my, left_btn, wheel_delta, mouse_changed) = mouse::take_state();
        desktop::render(mx, my, left_btn, wheel_delta, mouse_changed, ui_dirty);

        sched::yield_now();

        unsafe {
            asm!("hlt", options(nomem, nostack));
        }
    }
}

fn demo_task_a() {
    serial::write_str("[sched] task A started\n");
    loop {
        sched::yield_now();
    }
}

fn demo_task_b() {
    serial::write_str("[sched] task B started\n");
    loop {
        sched::yield_now();
    }
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    fatal::report_panic(info)
}

// Функции работы с памятью реализованы через строковые инструкции CPU.
// Rust-циклы здесь опасны: LLVM может сам превратить цикл в вызов memcpy
// и получить бесконечную рекурсию.

/// # Safety
/// `dest` and `src` must be valid for `n` bytes and must not overlap.
#[no_mangle]
pub unsafe extern "C" fn memcpy(dest: *mut u8, src: *const u8, n: usize) -> *mut u8 {
    asm!(
        "rep movsb",
        inout("rdi") dest => _,
        inout("rsi") src => _,
        inout("rcx") n => _,
        options(nostack, preserves_flags)
    );
    dest
}

/// # Safety
/// `dest` and `src` must be valid for `n` bytes; overlap is allowed.
#[no_mangle]
pub unsafe extern "C" fn memmove(dest: *mut u8, src: *const u8, n: usize) -> *mut u8 {
    if n == 0 {
        return dest;
    }
    let d = dest as usize;
    let s = src as usize;
    if d > s && d < s + n {
        // Перекрытие: копируем с конца в начало
        asm!(
            "std",
            "rep movsb",
            "cld",
            inout("rdi") dest.add(n - 1) => _,
            inout("rsi") src.add(n - 1) => _,
            inout("rcx") n => _,
            options(nostack)
        );
    } else {
        asm!(
            "rep movsb",
            inout("rdi") dest => _,
            inout("rsi") src => _,
            inout("rcx") n => _,
            options(nostack, preserves_flags)
        );
    }
    dest
}

/// # Safety
/// `s` must be valid for writes of `n` bytes.
#[no_mangle]
pub unsafe extern "C" fn memset(s: *mut u8, c: i32, n: usize) -> *mut u8 {
    asm!(
        "rep stosb",
        inout("rdi") s => _,
        inout("rcx") n => _,
        in("al") c as u8,
        options(nostack, preserves_flags)
    );
    s
}

/// # Safety
/// `s1` and `s2` must be valid for reads of `n` bytes.
#[no_mangle]
pub unsafe extern "C" fn memcmp(s1: *const u8, s2: *const u8, n: usize) -> i32 {
    let mut i = 0;
    while i < n {
        let a = core::ptr::read_volatile(s1.add(i));
        let b = core::ptr::read_volatile(s2.add(i));
        if a != b {
            return a as i32 - b as i32;
        }
        i += 1;
    }
    0
}
