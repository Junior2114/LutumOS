//! Запуск пользовательской программы в ring 3.
//! Виртуальный адрес USER_BASE отображён на отдельные физические страницы
//! с флагом PAGE_USER. Память ядра остаётся только для ring 0.

use crate::pmm::{self, PAGE_SIZE};
use crate::sync::IrqMutex;
use crate::vmm::{self, PAGE_NX, PAGE_USER, PAGE_WRITABLE};

/// Виртуальный адрес загрузки пользовательской программы (1 ГБ).
/// Модель кода x86-64 требует адреса в пределах 2 ГБ.
pub const USER_BASE: u64 = 0x4000_0000;

const USER_STACK_SIZE: u64 = 16 * 1024; // 4 страницы
const USER_STACK_BASE: u64 = USER_BASE + 0x10_0000; // на 1 МБ выше кода
const MAX_USER_IMAGE: usize = 0x10_0000;

// Бинарник собирается из user/ и встраивается в ядро.
const USER_BIN: &[u8] = include_bytes!("../../../user/build/user.bin");

extern "C" {
    fn enter_user(entry: u64, rsp: u64) -> i64;
    fn exit_user(code: i64) -> !;
}

/// Возврат в ядро из ring 3 (вызывается из syscall exit и при исключении CPU).
pub fn exit_to_kernel(code: i64) -> ! {
    unsafe { exit_user(code) }
}

#[derive(Copy, Clone)]
struct UserImage {
    entry: u64,
    stack_top: u64,
}

static USER_IMAGE: IrqMutex<Option<UserImage>> = IrqMutex::new(None);

fn ensure_loaded() -> Option<UserImage> {
    let mut guard = USER_IMAGE.lock();
    if let Some(img) = *guard {
        return Some(img);
    }

    if USER_BIN.is_empty() || USER_BIN.len() > MAX_USER_IMAGE {
        return None;
    }

    // Код: только чтение и исполнение из ring 3 (без WRITABLE и без NX).
    // Страница под стеком не отображена и служит защитной страницей.
    let code_flags = PAGE_USER;
    // Данные и стек: запись разрешена, исполнение запрещено (NX).
    let data_flags = PAGE_WRITABLE | PAGE_USER | PAGE_NX;

    let code_pages = USER_BIN.len().div_ceil(PAGE_SIZE as usize);
    for i in 0..code_pages {
        let phys = pmm::alloc_frame()?;
        let virt = USER_BASE + (i as u64) * PAGE_SIZE;
        if !vmm::map_page(virt, phys, code_flags) {
            return None;
        }
        // Пишем образ по физическому адресу через identity-отображение:
        // страница кода для ring 3 только для чтения.
        unsafe {
            let start = i * PAGE_SIZE as usize;
            let end = (start + PAGE_SIZE as usize).min(USER_BIN.len());
            core::ptr::copy_nonoverlapping(
                USER_BIN.as_ptr().add(start),
                phys as *mut u8,
                end - start,
            );
        }
    }

    let stack_pages = (USER_STACK_SIZE / PAGE_SIZE) as usize;
    for i in 0..stack_pages {
        let phys = pmm::alloc_frame()?;
        let virt = USER_STACK_BASE + (i as u64) * PAGE_SIZE;
        if !vmm::map_page(virt, phys, data_flags) {
            return None;
        }
    }

    let img = UserImage {
        entry: USER_BASE,
        stack_top: USER_STACK_BASE + USER_STACK_SIZE - 16,
    };
    *guard = Some(img);
    Some(img)
}

/// Запускает пользовательскую программу в ring 3 и возвращает код её выхода.
pub fn run_demo() -> i64 {
    let img = match ensure_loaded() {
        Some(i) => i,
        None => return -100,
    };
    unsafe { enter_user(img.entry, img.stack_top) }
}
