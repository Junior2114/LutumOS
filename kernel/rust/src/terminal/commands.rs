//! Терминал: разбор и выполнение команд.

use crate::heap::ALLOCATOR;
use crate::io::{inb, outb};
use crate::lutumfs::{self, EntryKind, ROOT_INODE};
use crate::{ata, explorer, nvme, pci, pmm, timer};
use alloc::string::String;
use alloc::vec::Vec;

use super::output::*;
use super::selftest::run_self_tests;
use super::state::*;

pub(super) fn execute_command(line: &str) {
    let args: Vec<&str> = line.split_whitespace().collect();
    if args.is_empty() {
        return;
    }

    match args[0] {
        "help" | "помощь" => {
            println_colored("Доступные команды LutumOS:", COL_FG_CYAN);
            println("  test        - Запустить все 22 тестов подсистем ядра");
            println("  ring3       - Запустить пользовательскую программу (ring 3 + syscalls)");
            println("  ls / cd / pwd / mkdir - Навигация по папкам LutumFS");
            println("  cat / touch / write / rm - Работа с файлами на диске");
            println("  df / mkfs / fsck - Статистика, форматирование и проверка LutumFS");
            println("  mmap        - Физическая карта памяти BIOS E820");
            println("  disks / nvme / lspci - Обзор дисков и устройств PCI");
            println("  ps / kill ID - Задачи планировщика: список и завершение");
            println("  mem / uptime / clear / about / reboot");
        }
        "ls" | "dir" => cmd_fs_ls(),
        "pwd" => cmd_fs_pwd(),
        "cd" => cmd_fs_cd(&args),
        "mkdir" => cmd_fs_mkdir(&args),
        "cat" => cmd_fs_cat(&args),
        "touch" => cmd_fs_touch(&args),
        "write" => cmd_fs_write(line),
        "rm" | "del" => cmd_fs_rm(&args),
        "df" => cmd_fs_df(),
        "mkfs" => cmd_fs_mkfs(),
        "fsck" => cmd_fs_fsck(),
        "date" => {
            if let Some(t) = crate::rtc::read_time() {
                let mut s = alloc::string::String::new();
                push_u64(&mut s, t.day as u64);
                s.push('.');
                push_u64(&mut s, t.month as u64);
                s.push('.');
                push_u64(&mut s, t.year as u64);
                s.push(' ');
                push_u64(&mut s, t.hour as u64);
                s.push(':');
                if t.minute < 10 {
                    s.push('0');
                }
                push_u64(&mut s, t.minute as u64);
                s.push(':');
                if t.second < 10 {
                    s.push('0');
                }
                push_u64(&mut s, t.second as u64);
                println_colored(&s, COL_FG_CYAN);
            } else {
                println_colored("RTC недоступны", COL_FG_RED);
            }
        }
        "theme" => {
            let args: Vec<&str> = line.split_whitespace().collect();
            if args.len() == 1 {
                println_colored("Доступные темы:", COL_FG_CYAN);
                for (i, th) in THEMES.iter().enumerate() {
                    let mut s = alloc::string::String::new();
                    push_u64(&mut s, i as u64);
                    s.push_str("  ");
                    s.push_str(th.name);
                    println(&s);
                }
                println_colored("Использование: theme <номер>", COL_FG_MUTED);
            } else if let Ok(n) = args[1].parse::<usize>() {
                if n < THEMES.len() {
                    let mut guard = TERM.lock();
                    if let Some(ref mut s) = *guard {
                        s.theme = n;
                        s.dirty = true;
                    }
                    let name = THEMES[n].name;
                    drop(guard);
                    let mut msg = alloc::string::String::from("Тема изменена: ");
                    msg.push_str(name);
                    println_colored(&msg, COL_FG_GREEN);
                } else {
                    println_colored("Неверный номер темы", COL_FG_RED);
                }
            } else {
                println_colored("Использование: theme <номер>", COL_FG_RED);
            }
        }
        "whoami" => {
            println_colored("LutumOS user", COL_FG_CYAN);
        }
        "mmap" => print_e820_map(),
        "disks" | "lsblk" => print_ata_drives(),
        "diskread" => cmd_disk_read(&args),
        "nvme" => print_nvme_drives(),
        "nvmeread" => cmd_nvme_read(&args),
        "history" => {
            let history_copy: Vec<String> = {
                let guard = TERM.lock();
                guard
                    .as_ref()
                    .map(|s| s.cmd_history.clone())
                    .unwrap_or_default()
            };
            for (idx, item) in history_copy.iter().enumerate() {
                print("  ");
                print_u64((idx + 1) as u64);
                print(": ");
                println(item);
            }
        }
        "test" => run_self_tests(),
        "ring3" | "user" => {
            println_colored(
                "[ring3] Запуск пользовательской программы (ring 3)...",
                COL_FG_CYAN,
            );
            let code = crate::user::run_demo();
            if code == 0 {
                println_colored("[ring3] Программа завершилась с кодом 0.", COL_FG_GREEN);
            } else {
                print("[ring3] Код возврата: ");
                print_u64(code as u64);
                println("");
            }
        }
        "lspci" => {
            let devices = pci::scan_bus();
            print_colored("Найдено устройств PCI: ", COL_FG_CYAN);
            print_u64(devices.len() as u64);
            println("");

            for dev in devices {
                print_hex_u8(dev.bus);
                print(":");
                print_hex_u8(dev.slot);
                print(".");
                print_u64(dev.func as u64);
                print(" [");
                print_hex_u16(dev.vendor_id);
                print(":");
                print_hex_u16(dev.device_id);
                print("] ");
                print_colored(dev.vendor_name(), COL_FG_YELLOW);
                print(" - ");
                println(dev.class_name());
            }
        }
        "echo" => {
            for (i, word) in args.iter().skip(1).enumerate() {
                if i > 0 {
                    print(" ");
                }
                print(word);
            }
            println("");
        }
        "clear" => clear(),
        "ps" | "tasks" => {
            println_colored(
                "Планировщик: вытесняющий round-robin с приоритетами",
                COL_FG_CYAN,
            );
            for t in crate::sched::snapshot() {
                print("  id=");
                print_u64(t.id);
                if t.current {
                    print_colored(" *", COL_FG_YELLOW);
                } else {
                    print("  ");
                }
                print(t.name);
                print("  состояние=");
                print_colored(t.state.label(), COL_FG_GREEN);
                print("  приоритет=");
                print(t.priority.label());
                print("  тиков=");
                print_u64(t.ticks);
                println("");
            }
            print("Переключений контекста: ");
            print_u64(crate::sched::switches());
            println("");
        }
        "kill" => match args.get(1).and_then(|s| s.parse::<u64>().ok()) {
            Some(0) => println_colored("Задачу ядра (id 0) завершить нельзя", COL_FG_RED),
            Some(id) => {
                if crate::sched::kill(id) {
                    print_colored("Задача завершена: id=", COL_FG_GREEN);
                    print_u64(id);
                    println("");
                } else {
                    print_colored("Задача не найдена: id=", COL_FG_RED);
                    print_u64(id);
                    println("");
                }
            }
            None => println_colored("Использование: kill <id>", COL_FG_MUTED),
        },
        "uptime" => {
            print("Время работы (Uptime): ");
            print_u64(timer::get_seconds());
            print("с (");
            print_u64(timer::get_ticks());
            println(" тиков @ 100Hz)");
        }
        "mem" => {
            let (total_kb, used_kb, free_kb) = pmm::stats_kb();
            println_colored("Физическая память (Bitmap PMM):", COL_FG_CYAN);
            print("  Всего:     ");
            print_u64(total_kb);
            println(" KB");
            print("  Занято:    ");
            print_u64(used_kb);
            println(" KB");
            print("  Свободно:  ");
            print_u64(free_kb);
            println(" KB");

            let (heap_total, heap_used, heap_free) = ALLOCATOR.stats_bytes();
            println_colored("Куча ядра (#[global_allocator]):", COL_FG_CYAN);
            print("  Всего:     ");
            print_u64(heap_total as u64);
            println(" B");
            print("  Занято:    ");
            print_u64(heap_used as u64);
            println(" B");
            print("  Свободно:  ");
            print_u64(heap_free as u64);
            println(" B");
        }
        "about" => {
            println_colored(
                "LutumOS v2.0 (x86-64 Long Mode | LutumFS v2 + Explorer)",
                COL_FG_CYAN,
            );
            println("E820 PMM | 4-Level VMM | ATA LBA48 | PCIe NVMe | LutumFS v2");
        }
        "reboot" => {
            println_colored("Перезагрузка системы...", COL_FG_YELLOW);
            unsafe {
                while (inb(0x64) & 0x02) != 0 {}
                outb(0x64, 0xFE);
            }
        }
        other => {
            print_colored("Неизвестная команда: ", COL_FG_RED);
            println(other);
            println("Введите 'help' для списка доступных команд.");
        }
    }
}

fn get_cwd() -> u16 {
    TERM.lock()
        .as_ref()
        .map(|s| s.cwd_inode)
        .unwrap_or(ROOT_INODE)
}

fn cmd_fs_pwd() {
    let path = lutumfs::get_dir_path(get_cwd());
    println_colored(&path, COL_FG_CYAN);
}

fn cmd_fs_cd(args: &[&str]) {
    let target = args.get(1).copied().unwrap_or("/");
    let cwd = get_cwd();
    match lutumfs::resolve_dir_path(cwd, target) {
        Ok(new_id) => {
            if let Some(ref mut s) = *TERM.lock() {
                s.cwd_inode = new_id;
            }
            let path = lutumfs::get_dir_path(new_id);
            print_colored("Текущая папка: ", COL_FG_MUTED);
            println_colored(&path, COL_FG_CYAN);
        }
        Err(e) => {
            print_colored("Ошибка cd: ", COL_FG_RED);
            println(e);
        }
    }
}

fn cmd_fs_mkdir(args: &[&str]) {
    let name = match args.get(1) {
        Some(n) => *n,
        None => {
            println_colored("Использование: mkdir <имя_папки>", COL_FG_YELLOW);
            return;
        }
    };
    match lutumfs::create_dir_in(get_cwd(), name) {
        Ok(_) => {
            explorer::refresh();
            print_colored("Создана папка: ", COL_FG_GREEN);
            println(name);
        }
        Err(e) => {
            print_colored("Ошибка mkdir: ", COL_FG_RED);
            println(e);
        }
    }
}

fn cmd_fs_ls() {
    let cwd = get_cwd();
    let path = lutumfs::get_dir_path(cwd);
    match lutumfs::list_dir(cwd) {
        Ok(entries) => {
            print_colored("Содержимое ", COL_FG_CYAN);
            print_colored(&path, COL_FG_CYAN);
            println_colored(":", COL_FG_CYAN);
            if entries.is_empty() {
                println_colored("  <папка пуста>", COL_FG_MUTED);
                return;
            }
            for e in entries {
                if e.kind == EntryKind::Dir {
                    print_colored("  [DIR]  ", COL_FG_YELLOW);
                    println_colored(&e.name, COL_FG_YELLOW);
                } else {
                    print("  [FILE] ");
                    print_colored(&e.name, COL_FG_GREEN);
                    print("  (");
                    print_u64(e.size as u64);
                    println(" Б)");
                }
            }
        }
        Err(e) => {
            print_colored("Ошибка LutumFS: ", COL_FG_RED);
            println(e);
        }
    }
}

fn cmd_fs_cat(args: &[&str]) {
    let name = match args.get(1) {
        Some(n) => *n,
        None => {
            println_colored("Использование: cat <имя_файла>", COL_FG_YELLOW);
            return;
        }
    };
    match lutumfs::read_file_in(get_cwd(), name) {
        Ok(data) => {
            if data.is_empty() {
                println_colored("<пустой файл>", COL_FG_MUTED);
                return;
            }
            match core::str::from_utf8(&data) {
                Ok(text) => println(text),
                Err(_) => {
                    print_colored("<бинарный файл, байт: ", COL_FG_MUTED);
                    print_u64(data.len() as u64);
                    println_colored(">", COL_FG_MUTED);
                }
            }
        }
        Err(e) => {
            print_colored("Ошибка чтения: ", COL_FG_RED);
            println(e);
        }
    }
}

fn cmd_fs_touch(args: &[&str]) {
    let name = match args.get(1) {
        Some(n) => *n,
        None => {
            println_colored("Использование: touch <имя_файла>", COL_FG_YELLOW);
            return;
        }
    };
    match lutumfs::write_file_in(get_cwd(), name, b"") {
        Ok(()) => {
            explorer::refresh();
            print_colored("Создан файл: ", COL_FG_GREEN);
            println(name);
        }
        Err(e) => {
            print_colored("Ошибка создания: ", COL_FG_RED);
            println(e);
        }
    }
}

fn cmd_fs_write(raw_line: &str) {
    let trimmed = raw_line.trim();
    let rest = match trimmed.strip_prefix("write") {
        Some(r) => r.trim_start(),
        None => return,
    };
    let mut split_idx = None;
    for (i, ch) in rest.char_indices() {
        if ch.is_whitespace() {
            split_idx = Some(i);
            break;
        }
    }
    let (name, content) = match split_idx {
        Some(idx) => (&rest[..idx], rest[idx..].trim_start()),
        None => (rest, ""),
    };
    if name.is_empty() {
        println_colored("Использование: write <имя_файла> <текст>", COL_FG_YELLOW);
        return;
    }
    match lutumfs::write_file_in(get_cwd(), name, content.as_bytes()) {
        Ok(()) => {
            explorer::refresh();
            print_colored("Записано на диск в '", COL_FG_GREEN);
            print(name);
            print_colored("' (", COL_FG_GREEN);
            print_u64(content.len() as u64);
            println_colored(" Б)", COL_FG_GREEN);
        }
        Err(e) => {
            print_colored("Ошибка записи: ", COL_FG_RED);
            println(e);
        }
    }
}

fn cmd_fs_rm(args: &[&str]) {
    let name = match args.get(1) {
        Some(n) => *n,
        None => {
            println_colored("Использование: rm <имя_файла_или_папки>", COL_FG_YELLOW);
            return;
        }
    };
    match lutumfs::remove_entry_in(get_cwd(), name) {
        Ok(()) => {
            explorer::refresh();
            print_colored("Удалено: ", COL_FG_GREEN);
            println(name);
        }
        Err(e) => {
            print_colored("Ошибка удаления: ", COL_FG_RED);
            println(e);
        }
    }
}

fn cmd_fs_df() {
    match lutumfs::stats() {
        Ok(st) => {
            println_colored("Файловая система LutumFS v3.0:", COL_FG_CYAN);
            print("  Диск:      Disk #");
            print_u64(st.drive_idx as u64);
            println("");
            print("  Всего:     ");
            print_u64(st.total_kb);
            println(" KB");
            print("  Занято:    ");
            print_u64(st.used_kb);
            println(" KB");
            print("  Свободно:  ");
            print_u64(st.free_kb);
            println(" KB");
            print("  Папок:     ");
            print_u64(st.dir_count as u64);
            println("");
            print("  Файлов:    ");
            print_u64(st.file_count as u64);
            print(" / ");
            print_u64(st.max_files as u64);
            println("");
        }
        Err(e) => {
            print_colored("Ошибка LutumFS: ", COL_FG_RED);
            println(e);
        }
    }
}

fn cmd_fs_mkfs() {
    match lutumfs::format() {
        Ok(()) => {
            if let Some(ref mut s) = *TERM.lock() {
                s.cwd_inode = ROOT_INODE;
            }
            explorer::refresh();
            println_colored(
                "Диск отформатирован в LutumFS v3.0 (/System, /Users, /Docs)!",
                COL_FG_GREEN,
            );
        }
        Err(e) => {
            print_colored("Ошибка форматирования: ", COL_FG_RED);
            println(e);
        }
    }
}

fn cmd_fs_fsck() {
    match lutumfs::fsck() {
        Ok(()) => {
            explorer::refresh();
            println_colored(
                "Проверка LutumFS завершена: битовая карта восстановлена.",
                COL_FG_GREEN,
            );
        }
        Err(e) => {
            print_colored("Ошибка проверки: ", COL_FG_RED);
            println(e);
        }
    }
}

fn print_e820_map() {
    let regions = pmm::get_e820_regions();
    print_colored("Физическая карта памяти BIOS E820 (регионов: ", COL_FG_CYAN);
    print_u64(regions.len() as u64);
    println_colored("):", COL_FG_CYAN);

    for (idx, reg) in regions.iter().enumerate() {
        print("  #");
        print_u64(idx as u64);
        print(": ");
        print_hex(reg.base);
        print(" - ");
        print_hex(reg.base.saturating_add(reg.length));
        print(" (");
        print_u64(reg.length / 1024);
        print(" KB) -> ");
        let col = if reg.region_type == 1 {
            COL_FG_GREEN
        } else {
            COL_FG_YELLOW
        };
        println_colored(reg.type_name(), col);
    }
}

fn print_ata_drives() {
    let drives = ata::list_drives();
    if drives.is_empty() {
        println_colored("Накопители ATA PIO не обнаружены.", COL_FG_RED);
        return;
    }

    print_colored("Обнаруженные диски ATA PIO (", COL_FG_CYAN);
    print_u64(drives.len() as u64);
    println_colored("):", COL_FG_CYAN);

    for d in drives {
        print("  [Disk #");
        print_u64(d.index as u64);
        print("] ");
        print_colored(d.channel_name, COL_FG_YELLOW);
        print(": ");
        print(&d.model);
        print(" — ");
        print_u64(d.size_mb);
        print(" MB (");
        print_u64(d.sectors);
        println(" секторов)");
    }
}

fn cmd_disk_read(args: &[&str]) {
    let drive_idx = args.get(1).and_then(|s| parse_u32(s)).unwrap_or(0) as usize;
    let lba = args.get(2).and_then(|s| parse_u32(s)).unwrap_or(0) as u64;

    let mut buf = [0u8; 512];
    match ata::read_sectors(drive_idx, lba, 1, &mut buf) {
        Ok(()) => {
            print_colored("Сектор LBA ", COL_FG_CYAN);
            print_u64(lba);
            print_colored(" с диска #", COL_FG_CYAN);
            print_u64(drive_idx as u64);
            println_colored(" (первые 64 байта):", COL_FG_CYAN);

            for row in 0..4 {
                print("  ");
                for col in 0..16 {
                    print_hex_u8(buf[row * 16 + col]);
                    print(" ");
                }
                println("");
            }
        }
        Err(e) => {
            print_colored("Ошибка чтения диска: ", COL_FG_RED);
            println(e);
        }
    }
}

fn print_nvme_drives() {
    let drives = nvme::list_drives();
    if drives.is_empty() {
        println_colored("Контроллеры PCIe NVMe SSD не обнаружены.", COL_FG_RED);
        return;
    }
    print_colored("Обнаруженные PCIe NVMe SSD (", COL_FG_CYAN);
    print_u64(drives.len() as u64);
    println_colored("):", COL_FG_CYAN);
    for d in drives {
        print("  [NVMe #");
        print_u64(d.index as u64);
        print("] PCI ");
        print_hex_u8(d.pci_bus);
        print(":");
        print_hex_u8(d.pci_slot);
        print(".");
        print_u64(d.pci_func as u64);
        print(" | ");
        print_colored(&d.model, COL_FG_YELLOW);
        if !d.serial.is_empty() {
            print(" (SN: ");
            print(&d.serial);
            print(")");
        }
        print(" — ");
        print_u64(d.size_gb);
        print(" GB (");
        print_u64(d.sectors);
        print(" блоков по ");
        print_u64(d.block_size as u64);
        println(" B)");
    }
}

fn cmd_nvme_read(args: &[&str]) {
    let lba = args.get(1).and_then(|s| parse_u32(s)).unwrap_or(0) as u64;
    let mut buf = [0u8; 512];
    match nvme::read_sector(lba, &mut buf) {
        Ok(()) => {
            print_colored("NVMe DMA LBA ", COL_FG_CYAN);
            print_u64(lba);
            println_colored(" (первые 64 байта):", COL_FG_CYAN);
            for row in 0..4 {
                print("  ");
                for col in 0..16 {
                    print_hex_u8(buf[row * 16 + col]);
                    print(" ");
                }
                println("");
            }
        }
        Err(e) => {
            print_colored("Ошибка NVMe DMA: ", COL_FG_RED);
            println(e);
        }
    }
}
