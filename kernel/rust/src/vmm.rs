use crate::pmm::{self, PAGE_SIZE};
use crate::sync::IrqMutex;
use core::arch::asm;

// Флаги записей таблиц страниц x86-64
pub const PAGE_PRESENT: u64 = 1 << 0;
pub const PAGE_WRITABLE: u64 = 1 << 1;
pub const PAGE_USER: u64 = 1 << 2;
pub const PAGE_HUGE: u64 = 1 << 7; // 2 МБ страница в PD

const ADDR_MASK: u64 = 0x000F_FFFF_FFFF_F000;

#[repr(C, align(4096))]
struct PageTable {
    entries: [u64; 512],
}

static VMM_LOCK: IrqMutex<()> = IrqMutex::new(());

#[inline]
pub fn read_cr3() -> u64 {
    let cr3: u64;
    unsafe {
        asm!("mov {}, cr3", out(reg) cr3, options(nomem, nostack));
    }
    cr3 & ADDR_MASK
}

#[inline]
pub unsafe fn invlpg(virt_addr: u64) {
    asm!("invlpg [{}]", in(reg) virt_addr, options(nostack, preserves_flags));
}

unsafe fn get_or_create_table(parent: &mut PageTable, index: usize) -> Option<&'static mut PageTable> {
    let entry = parent.entries[index];
    if (entry & PAGE_PRESENT) != 0 {
        // Если встретили огромную страницу 2 МБ (PS=1) — разбиваем её на 512 страниц по 4 КБ!
        if (entry & PAGE_HUGE) != 0 {
            let huge_base = entry & 0x000F_FFFF_FFE0_0000;
            let flags = entry & (PAGE_PRESENT | PAGE_WRITABLE | PAGE_USER);
            let new_pt_phys = pmm::alloc_frame()?;
            let new_pt = &mut *(new_pt_phys as *mut PageTable);
            for i in 0..512 {
                new_pt.entries[i] = (huge_base + (i as u64) * PAGE_SIZE) | flags;
            }
            parent.entries[index] = new_pt_phys | PAGE_PRESENT | PAGE_WRITABLE | PAGE_USER;
            return Some(new_pt);
        }
        let table_phys = entry & ADDR_MASK;
        Some(&mut *(table_phys as *mut PageTable))
    } else {
        let new_table_phys = pmm::alloc_frame()?;
        parent.entries[index] = new_table_phys | PAGE_PRESENT | PAGE_WRITABLE | PAGE_USER;
        Some(&mut *(new_table_phys as *mut PageTable))
    }
}

/// Отображает виртуальную страницу 4 КБ (`virt_addr`) на физический кадр (`phys_addr`)
pub fn map_page(virt_addr: u64, phys_addr: u64, flags: u64) -> bool {
    let _guard = VMM_LOCK.lock();

    let pml4_idx = ((virt_addr >> 39) & 0x1FF) as usize;
    let pdpt_idx = ((virt_addr >> 30) & 0x1FF) as usize;
    let pd_idx = ((virt_addr >> 21) & 0x1FF) as usize;
    let pt_idx = ((virt_addr >> 12) & 0x1FF) as usize;

    unsafe {
        let pml4 = &mut *(read_cr3() as *mut PageTable);
        let user = (flags & PAGE_USER) != 0;
        let pdpt = match get_or_create_table(pml4, pml4_idx) {
            Some(t) => t,
            None => return false,
        };
        // Для доступа из ring 3 флаг USER должен стоять на всех уровнях таблицы.
        if user {
            pml4.entries[pml4_idx] |= PAGE_USER | PAGE_WRITABLE;
        }
        let pd = match get_or_create_table(pdpt, pdpt_idx) {
            Some(t) => t,
            None => return false,
        };
        if user {
            pdpt.entries[pdpt_idx] |= PAGE_USER | PAGE_WRITABLE;
        }
        let pt = match get_or_create_table(pd, pd_idx) {
            Some(t) => t,
            None => return false,
        };
        if user {
            pd.entries[pd_idx] |= PAGE_USER | PAGE_WRITABLE;
        }

        pt.entries[pt_idx] = (phys_addr & ADDR_MASK) | flags | PAGE_PRESENT;
        invlpg(virt_addr);
    }
    true
}

/// Снимает отображение виртуальной страницы 4 КБ и возвращает физический адрес кадра
pub fn unmap_page(virt_addr: u64) -> Option<u64> {
    let _guard = VMM_LOCK.lock();

    let pml4_idx = ((virt_addr >> 39) & 0x1FF) as usize;
    let pdpt_idx = ((virt_addr >> 30) & 0x1FF) as usize;
    let pd_idx = ((virt_addr >> 21) & 0x1FF) as usize;
    let pt_idx = ((virt_addr >> 12) & 0x1FF) as usize;

    unsafe {
        let pml4 = &*(read_cr3() as *const PageTable);
        let e4 = pml4.entries[pml4_idx];
        if (e4 & PAGE_PRESENT) == 0 {
            return None;
        }

        let pdpt = &*((e4 & ADDR_MASK) as *const PageTable);
        let e3 = pdpt.entries[pdpt_idx];
        if (e3 & PAGE_PRESENT) == 0 || (e3 & PAGE_HUGE) != 0 {
            return None;
        }

        let pd = &*((e3 & ADDR_MASK) as *const PageTable);
        let e2 = pd.entries[pd_idx];
        if (e2 & PAGE_PRESENT) == 0 || (e2 & PAGE_HUGE) != 0 {
            return None;
        }

        let pt = &mut *((e2 & ADDR_MASK) as *mut PageTable);
        let e1 = pt.entries[pt_idx];
        if (e1 & PAGE_PRESENT) == 0 {
            return None;
        }

        pt.entries[pt_idx] = 0;
        invlpg(virt_addr);
        Some(e1 & ADDR_MASK)
    }
}

/// Возвращает флаги листовой записи для виртуального адреса
pub fn virt_flags(virt_addr: u64) -> Option<u64> {
    let _guard = VMM_LOCK.lock();

    let pml4_idx = ((virt_addr >> 39) & 0x1FF) as usize;
    let pdpt_idx = ((virt_addr >> 30) & 0x1FF) as usize;
    let pd_idx = ((virt_addr >> 21) & 0x1FF) as usize;
    let pt_idx = ((virt_addr >> 12) & 0x1FF) as usize;

    unsafe {
        let pml4 = &*(read_cr3() as *const PageTable);
        let e4 = pml4.entries[pml4_idx];
        if (e4 & PAGE_PRESENT) == 0 {
            return None;
        }
        let pdpt = &*((e4 & ADDR_MASK) as *const PageTable);
        let e3 = pdpt.entries[pdpt_idx];
        if (e3 & PAGE_PRESENT) == 0 {
            return None;
        }
        if (e3 & PAGE_HUGE) != 0 {
            return Some(e3);
        }
        let pd = &*((e3 & ADDR_MASK) as *const PageTable);
        let e2 = pd.entries[pd_idx];
        if (e2 & PAGE_PRESENT) == 0 {
            return None;
        }
        if (e2 & PAGE_HUGE) != 0 {
            return Some(e2);
        }
        let pt = &*((e2 & ADDR_MASK) as *const PageTable);
        let e1 = pt.entries[pt_idx];
        if (e1 & PAGE_PRESENT) == 0 {
            return None;
        }
        Some(e1)
    }
}

/// Проверяет, что весь диапазон [addr, addr + len) отображён как пользовательский
/// и доступен для чтения и записи (PAGE_USER | PAGE_WRITABLE).
pub fn is_user_range(addr: u64, len: usize) -> bool {
    if len == 0 {
        return true;
    }
    let end = match addr.checked_add(len as u64) {
        Some(e) => e,
        None => return false,
    };
    let mut page = addr & !(PAGE_SIZE - 1);
    let last = (end - 1) & !(PAGE_SIZE - 1);
    loop {
        match virt_flags(page) {
            Some(flags)
                if (flags & (PAGE_PRESENT | PAGE_USER | PAGE_WRITABLE))
                    == (PAGE_PRESENT | PAGE_USER | PAGE_WRITABLE) => {}
            _ => return false,
        }
        if page == last {
            break;
        }
        page += PAGE_SIZE;
    }
    true
}

/// Транслирует произвольный виртуальный адрес в физический через 4-уровневую таблицу страниц
pub fn virt_to_phys(virt_addr: u64) -> Option<u64> {
    let _guard = VMM_LOCK.lock();

    let pml4_idx = ((virt_addr >> 39) & 0x1FF) as usize;
    let pdpt_idx = ((virt_addr >> 30) & 0x1FF) as usize;
    let pd_idx = ((virt_addr >> 21) & 0x1FF) as usize;
    let pt_idx = ((virt_addr >> 12) & 0x1FF) as usize;

    unsafe {
        let pml4 = &*(read_cr3() as *const PageTable);
        let e4 = pml4.entries[pml4_idx];
        if (e4 & PAGE_PRESENT) == 0 {
            return None;
        }

        let pdpt = &*((e4 & ADDR_MASK) as *const PageTable);
        let e3 = pdpt.entries[pdpt_idx];
        if (e3 & PAGE_PRESENT) == 0 {
            return None;
        }
        if (e3 & PAGE_HUGE) != 0 {
            return Some((e3 & 0x000F_FFFF_C000_0000) + (virt_addr & 0x3FFF_FFFF));
        }

        let pd = &*((e3 & ADDR_MASK) as *const PageTable);
        let e2 = pd.entries[pd_idx];
        if (e2 & PAGE_PRESENT) == 0 {
            return None;
        }
        if (e2 & PAGE_HUGE) != 0 {
            return Some((e2 & 0x000F_FFFF_FFE0_0000) + (virt_addr & 0x1F_FFFF));
        }

        let pt = &*((e2 & ADDR_MASK) as *const PageTable);
        let e1 = pt.entries[pt_idx];
        if (e1 & PAGE_PRESENT) == 0 {
            return None;
        }
        Some((e1 & ADDR_MASK) + (virt_addr & 0xFFF))
    }
}
