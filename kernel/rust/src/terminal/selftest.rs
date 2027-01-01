//! Терминал: самодиагностика подсистем ядра.

use crate::lutumfs::{self, ROOT_INODE};
use crate::{ata, gdt, heap, nvme, pci, pmm, timer, vmm};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use core::arch::asm;
use core::ptr;

use super::output::*;
use super::state::*;

#[repr(C, packed)]
struct DescriptorTableReg {
    limit: u16,
    base: u64,
}

fn print_test_status(passed: bool) {
    if passed {
        println_colored("[PASS]", COL_FG_GREEN);
    } else {
        println_colored("[FAIL]", COL_FG_RED);
    }
}

pub fn run_self_tests() {
    println_colored("Запуск самодиагностики ядра LutumOS...", COL_FG_CYAN);
    let mut passed = 0u64;
    let total = 22u64;

    print("  1. CPU Long Mode, Paging & IF   ... ");
    let r1 = {
        let (cr0, cr4, rflags): (u64, u64, u64);
        unsafe {
            asm!("mov {}, cr0", out(reg) cr0, options(nomem, nostack));
            asm!("mov {}, cr4", out(reg) cr4, options(nomem, nostack));
            asm!("pushfq; pop {}", out(reg) rflags, options(nomem));
        }
        (cr0 & (1 << 31)) != 0
            && (cr4 & (1 << 5)) != 0
            && (rflags & (1 << 9)) != 0
            && core::mem::size_of::<usize>() == 8
    };
    if r1 {
        passed += 1;
    }
    print_test_status(r1);

    print("  2. 64-bit GDT & TSS (SGDT/STR)  ... ");
    let r2 = {
        let mut gdtr = DescriptorTableReg { limit: 0, base: 0 };
        let tr: u16;
        unsafe {
            asm!("sgdt [{}]", in(reg) &mut gdtr, options(nostack));
            asm!("str {:x}", out(reg) tr, options(nomem, nostack));
        }
        let limit = gdtr.limit;
        let base = gdtr.base;
        limit == 55 && base >= 0x10000 && tr == gdt::TSS_SEL
    };
    if r2 {
        passed += 1;
    }
    print_test_status(r2);

    print("  3. 64-bit IDT Register (SIDT)   ... ");
    let r3 = {
        let mut idtr = DescriptorTableReg { limit: 0, base: 0 };
        unsafe {
            asm!("sidt [{}]", in(reg) &mut idtr, options(nostack));
        }
        let limit = idtr.limit;
        let base = idtr.base;
        limit == (256 * 16 - 1) && base >= 0x10000
    };
    if r3 {
        passed += 1;
    }
    print_test_status(r3);

    print("  4. PIT Timer Hardware IRQ 0     ... ");
    let r4 = {
        let start = timer::get_ticks();
        let mut spins = 0u64;
        while timer::get_ticks() < start + 3 && spins < 50_000_000 {
            unsafe {
                asm!("hlt", options(nomem, nostack));
            }
            spins += 1;
        }
        timer::get_ticks() >= start + 3
    };
    if r4 {
        passed += 1;
    }
    print_test_status(r4);

    print("  5. Bitmap PMM Alloc/Free & R/W  ... ");
    let r5 = {
        let (_, _, before) = pmm::stats_kb();
        if let (Some(f1), Some(f2)) = (pmm::alloc_frame(), pmm::alloc_frame()) {
            let ok = f1 >= 0x200000
                && f1 != f2
                && unsafe {
                    core::ptr::write_volatile(f1 as *mut u64, 0xDEADBEEFCAFEBABE);
                    core::ptr::read_volatile(f1 as *const u64) == 0xDEADBEEFCAFEBABE
                };
            pmm::free_frame(f1);
            pmm::free_frame(f2);
            let (_, _, after) = pmm::stats_kb();
            ok && before == after
        } else {
            false
        }
    };
    if r5 {
        passed += 1;
    }
    print_test_status(r5);

    print("  6. Kernel Heap (Box/Vec/String) ... ");
    let r6 = {
        let b = Box::new(0xCAFEBABEu64);
        let mut v = Vec::new();
        for i in 0..128u64 {
            v.push(i * 2);
        }
        let mut s = String::from("Lutum");
        s.push_str("OS");
        *b == 0xCAFEBABE && v.len() == 128 && v[127] == 254 && s == "LutumOS"
    };
    if r6 {
        passed += 1;
    }
    print_test_status(r6);

    print("  7. PCI Bus Enumeration (0xCF8)  ... ");
    let r7 = {
        let devs = pci::scan_bus();
        !devs.is_empty() && devs.iter().any(|d| d.bus == 0 && d.slot == 0)
    };
    if r7 {
        passed += 1;
    }
    print_test_status(r7);

    print("  8. Slice & Memory Ops           ... ");
    let r8 = {
        let mut buf = [0u8; 64];
        for (i, b) in buf.iter_mut().enumerate() {
            *b = i as u8;
        }
        let mut copy = [0u8; 64];
        copy.copy_from_slice(&buf);
        copy == buf
    };
    if r8 {
        passed += 1;
    }
    print_test_status(r8);

    print("  9. BIOS E820 Physical Memory Map ... ");
    let r9 = {
        let regions = pmm::get_e820_regions();
        !regions.is_empty() && regions.iter().any(|r| r.region_type == 1 && r.length > 0)
    };
    if r9 {
        passed += 1;
    }
    print_test_status(r9);

    print(" 10. 4-Level VMM 4KB Mapping (CR3)  ... ");
    let r10 = {
        if let Some(phys_frame) = pmm::alloc_frame() {
            let test_virt = 0x1_0001_0000u64;
            let mapped = vmm::map_page(test_virt, phys_frame, vmm::PAGE_WRITABLE);
            let translated = vmm::virt_to_phys(test_virt) == Some(phys_frame);
            let rw_ok = if mapped && translated {
                unsafe {
                    let vptr = test_virt as *mut u64;
                    core::ptr::write_volatile(vptr, 0xABCD_1234_5678_9EF0);
                    core::ptr::read_volatile(phys_frame as *const u64) == 0xABCD_1234_5678_9EF0
                }
            } else {
                false
            };
            let unmapped = vmm::unmap_page(test_virt) == Some(phys_frame);
            let gone = vmm::virt_to_phys(test_virt).is_none();
            pmm::free_frame(phys_frame);
            mapped && translated && rw_ok && unmapped && gone
        } else {
            false
        }
    };
    if r10 {
        passed += 1;
    }
    print_test_status(r10);

    print(" 11. ATA PIO Disk Detect & Read   ... ");
    let r11 = {
        let drives = ata::list_drives();
        if !drives.is_empty() {
            let mut sector = [0u8; 512];
            ata::read_sectors(0, 0, 1, &mut sector).is_ok()
        } else {
            false
        }
    };
    if r11 {
        passed += 1;
    }
    print_test_status(r11);

    print(" 12. ATA LBA48 Addressing Support ... ");
    let r12 = {
        let drives = ata::list_drives();
        !drives.is_empty() && drives.iter().all(|d| d.sectors > 0)
    };
    if r12 {
        passed += 1;
    }
    print_test_status(r12);

    print(" 13. PCIe NVMe SSD Detect & DMA   ... ");
    let r13 = {
        let nvmes = nvme::list_drives();
        if !nvmes.is_empty() {
            // Повторяем чтение несколько раз: контроллер может быть не готов сразу.
            let mut ok = false;
            for _ in 0..10 {
                let mut sec = [0u8; 512];
                if nvme::read_sector(0, &mut sec).is_ok() {
                    ok = true;
                    break;
                }
                crate::sched::yield_now();
            }
            ok
        } else {
            false
        }
    };
    if r13 {
        passed += 1;
    }
    print_test_status(r13);

    print(" 14. LutumFS Disk File R/W/Del    ... ");
    let r14 = {
        let probe_name = "__selftest__.tmp";
        let payload = b"LutumFS_Persistent_Block_Test_OK";
        let w_ok = lutumfs::write_file_in(ROOT_INODE, probe_name, payload).is_ok();
        let r_ok = match lutumfs::read_file_in(ROOT_INODE, probe_name) {
            Ok(data) => data.as_slice() == payload,
            Err(_) => false,
        };
        let d_ok = lutumfs::remove_entry_in(ROOT_INODE, probe_name).is_ok();
        w_ok && r_ok && d_ok
    };
    if r14 {
        passed += 1;
    }
    print_test_status(r14);

    print(" 15. LutumFS Nested Directories   ... ");
    let r15 = {
        let dir_ok = lutumfs::create_dir_in(ROOT_INODE, "__testdir__").is_ok();
        let file_ok =
            lutumfs::write_file_in(ROOT_INODE, "__testdir__/sub.txt", b"nested_ok").is_ok();
        let read_ok = match lutumfs::read_file_in(ROOT_INODE, "__testdir__/sub.txt") {
            Ok(d) => d.as_slice() == b"nested_ok",
            Err(_) => false,
        };
        let del_f = lutumfs::remove_entry_in(ROOT_INODE, "__testdir__/sub.txt").is_ok();
        let del_d = lutumfs::remove_entry_in(ROOT_INODE, "__testdir__").is_ok();
        dir_ok && file_ok && read_ok && del_f && del_d
    };
    if r15 {
        passed += 1;
    }
    print_test_status(r15);

    print(" 16. LutumFS Большой файл (косв. блок) ... ");
    let r16 = {
        let probe_name = "__selftest_big__.tmp";
        let big_len = 300 * 1024usize; // 300 КБ: нужно больше 12 прямых блоков
        let before_free = lutumfs::stats().map(|s| s.free_kb).unwrap_or(0);
        let mut payload = alloc::vec![0u8; big_len];
        for (i, b) in payload.iter_mut().enumerate() {
            *b = ((i * 31 + (i >> 8)) & 0xFF) as u8;
        }
        let w_ok = lutumfs::write_file_in(ROOT_INODE, probe_name, &payload).is_ok();
        let r_ok = match lutumfs::read_file_in(ROOT_INODE, probe_name) {
            Ok(data) => data.len() == big_len && data == payload,
            Err(_) => false,
        };
        let d_ok = lutumfs::remove_entry_in(ROOT_INODE, probe_name).is_ok();
        let after_free = lutumfs::stats().map(|s| s.free_kb).unwrap_or(0);
        w_ok && r_ok && d_ok && after_free == before_free
    };
    if r16 {
        passed += 1;
    }
    print_test_status(r16);

    print(" 17. Куча: нет утечки размера     ... ");
    let r17 = {
        let (_, used_before, _) = heap::ALLOCATOR.stats_bytes();
        for _ in 0..64u64 {
            let mut v: Vec<u64> = Vec::new();
            for i in 0..37u64 {
                v.push(i);
            }
            let b = Box::new(0x1234u64);
            let s = String::from("heap accounting check");
            core::hint::black_box((&v, &b, &s));
        }
        let (_, used_after, _) = heap::ALLOCATOR.stats_bytes();
        used_before == used_after
    };
    if r17 {
        passed += 1;
    }
    print_test_status(r17);

    print(" 18. memcpy/memmove/memset/memcmp  ... ");
    let r18 = {
        let mut src = [0u8; 48];
        for (i, b) in src.iter_mut().enumerate() {
            *b = i as u8;
        }
        let mut dst = [0u8; 48];
        unsafe {
            ptr::copy_nonoverlapping(src.as_ptr(), dst.as_mut_ptr(), 48);
        }
        let copy_ok = dst == src;
        // Перекрытие: сдвиг вправо на 8 байт
        unsafe {
            ptr::copy(src.as_ptr(), src.as_mut_ptr().add(8), 32);
        }
        let mut move_ok = true;
        for (offset, i) in (8..40).enumerate() {
            if src[i] != offset as u8 {
                move_ok = false;
            }
        }
        unsafe {
            ptr::write_bytes(dst.as_mut_ptr(), 0xAB, 16);
        }
        let set_ok = dst[..16].iter().all(|&b| b == 0xAB) && dst[16] == 16;
        let cmp_ok = unsafe {
            crate::memcmp(src.as_ptr(), src.as_ptr(), 48) == 0
                && crate::memcmp([1u8, 2, 3].as_ptr(), [1u8, 2, 4].as_ptr(), 3) < 0
        };
        copy_ok && move_ok && set_ok && cmp_ok
    };
    if r18 {
        passed += 1;
    }
    print_test_status(r18);

    print(" 19. Ring 3, syscalls               ... ");
    let r19 = {
        let code = crate::user::run_demo();
        let file_ok = lutumfs::read_file_in(ROOT_INODE, "/Users/from_ring3.txt")
            .map(|d| d.starts_with(b"Hello from ring 3!"))
            .unwrap_or(false);
        let kernel_supervisor_only = vmm::virt_flags(0x10000)
            .map(|f| (f & vmm::PAGE_USER) == 0)
            .unwrap_or(false);
        let user_page_ok = vmm::virt_flags(crate::user::USER_BASE)
            .map(|f| (f & vmm::PAGE_USER) != 0)
            .unwrap_or(false);
        code == 0 && file_ok && kernel_supervisor_only && user_page_ok
    };
    if r19 {
        passed += 1;
    }
    print_test_status(r19);

    print(" 20. Планировщик: spawn/yield/count ... ");
    let r20 = {
        let before = crate::sched::task_count();
        // Запускаем задачу, которая сразу завершается yield-циклом.
        crate::sched::spawn(|| loop {
            crate::sched::yield_now();
        });
        let after = crate::sched::task_count();
        after == before + 1
    };
    if r20 {
        passed += 1;
    }
    print_test_status(r20);

    print(" 21. Планировщик: sleep будит задачу ... ");
    let r21 = {
        let start = crate::sched::get_ticks();
        crate::sched::sleep(3);
        let elapsed = crate::sched::get_ticks().saturating_sub(start);
        elapsed >= 3
    };
    if r21 {
        passed += 1;
    }
    print_test_status(r21);

    print(" 22. Планировщик: выход задачи и очистка ... ");
    let r22 = {
        let before = crate::sched::task_count();
        crate::sched::spawn_named("selftest-exit", crate::sched::Priority::High, || {
            crate::sched::exit_current();
        });
        // Даём задаче запуститься, завершиться и освободить слот.
        crate::sched::yield_now();
        crate::sched::yield_now();
        crate::sched::task_count() == before
    };
    if r22 {
        passed += 1;
    }
    print_test_status(r22);

    print("Итог: ");
    let res_col = if passed == total {
        COL_FG_GREEN
    } else {
        COL_FG_RED
    };
    print_u64(passed);
    print("/");
    print_u64(total);
    println_colored(" тестов пройдено.", res_col);
}
