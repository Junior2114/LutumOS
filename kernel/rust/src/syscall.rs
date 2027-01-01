//! Диспетчер системных вызовов int 0x80.
//! Номера вызовов: rax, аргументы: rdi, rsi, rdx, r10. Результат возвращается в rax.
//! Отрицательные значения — коды ошибок.

use crate::keyboard::{self, KeyEvent};
use crate::{lutumfs, pmm, sched, serial, terminal, timer, user, vmm};
use alloc::vec::Vec;

pub const SYS_WRITE: u64 = 1;
pub const SYS_EXIT: u64 = 2;
pub const SYS_GET_TICKS: u64 = 3;
pub const SYS_MEMINFO: u64 = 4;
pub const SYS_WRITE_FILE: u64 = 5;
pub const SYS_READ_FILE: u64 = 6;
pub const SYS_YIELD: u64 = 7;
pub const SYS_SLEEP: u64 = 8;
pub const SYS_GETCHAR: u64 = 9;

pub const E_FAULT: i64 = -1; // неверный указатель пользователя
pub const E_INVAL: i64 = -2; // неверный аргумент или ошибка ФС
pub const E_NOSPC: i64 = -3; // файл слишком большой
pub const E_AGAIN: i64 = -4; // ресурс временно недоступен

const MAX_WRITE_LEN: u64 = 4096;
const MAX_PATH_LEN: u64 = 256;

fn user_bytes<'a>(ptr: u64, len: u64, max_len: u64) -> Result<&'a [u8], i64> {
    if len > max_len {
        return Err(E_INVAL);
    }
    if !vmm::is_user_readable(ptr, len as usize) {
        return Err(E_FAULT);
    }
    Ok(unsafe { core::slice::from_raw_parts(ptr as *const u8, len as usize) })
}

fn user_str<'a>(ptr: u64, len: u64, max_len: u64) -> Result<&'a str, i64> {
    let bytes = user_bytes(ptr, len, max_len)?;
    core::str::from_utf8(bytes).map_err(|_| E_INVAL)
}

pub fn dispatch(num: u64, a1: u64, a2: u64, a3: u64, a4: u64) -> u64 {
    match num {
        SYS_WRITE => sys_write(a1, a2, a3),
        SYS_EXIT => user::exit_to_kernel(a1 as i64),
        SYS_GET_TICKS => timer::get_ticks(),
        SYS_MEMINFO => sys_meminfo(a1),
        SYS_WRITE_FILE => sys_write_file(a1, a2, a3, a4),
        SYS_READ_FILE => sys_read_file(a1, a2, a3, a4),
        SYS_YIELD => {
            sched::yield_now();
            0
        }
        SYS_SLEEP => {
            sched::sleep(a1);
            0
        }
        SYS_GETCHAR => sys_getchar(),
        _ => E_INVAL as u64,
    }
}

/// write(fd, buf, len) — вывод в консоль (терминал и COM1).
fn sys_write(_fd: u64, ptr: u64, len: u64) -> u64 {
    let bytes = match user_bytes(ptr, len, MAX_WRITE_LEN) {
        Ok(b) => b,
        Err(e) => return e as u64,
    };
    let text = match core::str::from_utf8(bytes) {
        Ok(s) => s,
        Err(_) => return E_INVAL as u64,
    };
    serial::write_str(text);
    terminal::print(text);
    len
}

/// meminfo(out_ptr) — записывает три u64: всего КБ, занято КБ, свободно КБ.
fn sys_meminfo(ptr: u64) -> u64 {
    if !vmm::is_user_range(ptr, 24) {
        return E_FAULT as u64;
    }
    let (total_kb, used_kb, free_kb) = pmm::stats_kb();
    let values = [total_kb, used_kb, free_kb];
    unsafe {
        let mut buf = [0u8; 24];
        for (i, v) in values.iter().enumerate() {
            buf[i * 8..i * 8 + 8].copy_from_slice(&v.to_le_bytes());
        }
        core::ptr::copy_nonoverlapping(buf.as_ptr(), ptr as *mut u8, 24);
    }
    0
}

/// write_file(path_ptr, path_len, data_ptr, data_len) — создать или перезаписать файл.
fn sys_write_file(path_ptr: u64, path_len: u64, data_ptr: u64, data_len: u64) -> u64 {
    let path = match user_str(path_ptr, path_len, MAX_PATH_LEN) {
        Ok(s) => s,
        Err(e) => return e as u64,
    };
    if data_len > lutumfs::MAX_FILE_SIZE as u64 {
        return E_NOSPC as u64;
    }
    let data = match user_bytes(data_ptr, data_len, lutumfs::MAX_FILE_SIZE as u64) {
        Ok(b) => b,
        Err(e) => return e as u64,
    };
    match lutumfs::write_file_in(lutumfs::ROOT_INODE, path, data) {
        Ok(()) => 0,
        Err(_) => E_INVAL as u64,
    }
}

/// read_file(path_ptr, path_len, buf_ptr, buf_len) — прочитать файл в буфер пользователя.
fn sys_read_file(path_ptr: u64, path_len: u64, buf_ptr: u64, buf_len: u64) -> u64 {
    let path = match user_str(path_ptr, path_len, MAX_PATH_LEN) {
        Ok(s) => s,
        Err(e) => return e as u64,
    };
    if buf_len == 0 || buf_len > lutumfs::MAX_FILE_SIZE as u64 {
        return E_INVAL as u64;
    }
    if !vmm::is_user_range(buf_ptr, buf_len as usize) {
        return E_FAULT as u64;
    }
    let data: Vec<u8> = match lutumfs::read_file_in(lutumfs::ROOT_INODE, path) {
        Ok(d) => d,
        Err(_) => return E_INVAL as u64,
    };
    // Буфер меньше файла: не обрезаем молча, сообщаем об ошибке.
    if data.len() > buf_len as usize {
        return E_NOSPC as u64;
    }
    let copy_len = data.len();
    unsafe {
        core::ptr::copy_nonoverlapping(data.as_ptr(), buf_ptr as *mut u8, copy_len);
    }
    copy_len as u64
}


/// getchar() — прочитать один символ из буфера клавиатуры.
/// Возвращает код символа (u64) или E_AGAIN, если очередь пуста.
fn sys_getchar() -> u64 {
    match keyboard::pop_event() {
        Some(KeyEvent::Char(ch)) => ch as u64,
        _ => E_AGAIN as u64,
    }
}
