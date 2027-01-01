//! Драйвер ATA PIO: определение дисков, чтение и запись секторов (LBA28/LBA48).

use crate::io::{inb, inw, outb, outw};
use crate::sync::IrqMutex;
use alloc::string::String;
use alloc::vec::Vec;

const PRIMARY_IO: u16 = 0x1F0;
const PRIMARY_CTRL: u16 = 0x3F6;
const SECONDARY_IO: u16 = 0x170;
const SECONDARY_CTRL: u16 = 0x376;

const ATA_CMD_READ_PIO: u8 = 0x20;
const ATA_CMD_READ_PIO_EXT: u8 = 0x24;
const ATA_CMD_WRITE_PIO: u8 = 0x30;
const ATA_CMD_WRITE_PIO_EXT: u8 = 0x34;
const ATA_CMD_CACHE_FLUSH: u8 = 0xE7;
const ATA_CMD_CACHE_FLUSH_EXT: u8 = 0xEA;
const ATA_CMD_IDENTIFY: u8 = 0xEC;

const ATA_SR_BSY: u8 = 0x80;
const ATA_SR_DF: u8 = 0x20;
const ATA_SR_DRQ: u8 = 0x08;
const ATA_SR_ERR: u8 = 0x01;

#[derive(Clone, Debug)]
pub struct AtaDrive {
    pub index: usize,
    pub io_base: u16,
    pub ctrl_base: u16,
    pub is_slave: bool,
    pub is_lba48: bool,
    pub channel_name: &'static str,
    pub model: String,
    pub sectors: u64,
    pub size_mb: u64,
}

static DRIVES: IrqMutex<Vec<AtaDrive>> = IrqMutex::new(Vec::new());

#[inline]
unsafe fn io_wait(ctrl_base: u16) {
    for _ in 0..4 {
        let _ = inb(ctrl_base);
    }
}

unsafe fn poll_ready(io_base: u16, check_drq: bool) -> Result<(), &'static str> {
    for _ in 0..1_000_000 {
        let status = inb(io_base + 7);
        if (status & ATA_SR_BSY) == 0 {
            if (status & ATA_SR_ERR) != 0 {
                return Err("ATA Error bit set");
            }
            if (status & ATA_SR_DF) != 0 {
                return Err("ATA Device Fault");
            }
            if !check_drq || (status & ATA_SR_DRQ) != 0 {
                return Ok(());
            }
        }
    }
    Err("ATA Timeout")
}

unsafe fn probe_drive(
    index: usize,
    io_base: u16,
    ctrl_base: u16,
    is_slave: bool,
    channel_name: &'static str,
) -> Option<AtaDrive> {
    outb(io_base + 6, if is_slave { 0xB0 } else { 0xA0 });
    io_wait(ctrl_base);

    outb(io_base + 2, 0);
    outb(io_base + 3, 0);
    outb(io_base + 4, 0);
    outb(io_base + 5, 0);

    outb(io_base + 7, ATA_CMD_IDENTIFY);
    io_wait(ctrl_base);

    let status = inb(io_base + 7);
    if status == 0 || status == 0xFF {
        return None;
    }

    let mut spins = 0;
    while (inb(io_base + 7) & ATA_SR_BSY) != 0 {
        spins += 1;
        if spins > 500_000 {
            return None;
        }
    }

    let lba_mid = inb(io_base + 4);
    let lba_hi = inb(io_base + 5);
    if lba_mid != 0 || lba_hi != 0 {
        return None;
    }

    let mut drq_spins = 0u32;
    loop {
        let st = inb(io_base + 7);
        if (st & (ATA_SR_ERR | ATA_SR_DF)) != 0 {
            return None;
        }
        if (st & ATA_SR_DRQ) != 0 {
            break;
        }
        drq_spins += 1;
        if drq_spins > 1_000_000 {
            return None;
        }
    }

    let mut ident = [0u16; 256];
    for word in ident.iter_mut() {
        *word = inw(io_base);
    }

    let mut model_bytes = [0u8; 40];
    for i in 0..20 {
        let w = ident[27 + i];
        model_bytes[i * 2] = (w >> 8) as u8;
        model_bytes[i * 2 + 1] = (w & 0xFF) as u8;
    }

    let mut model = String::new();
    if let Ok(raw_str) = core::str::from_utf8(&model_bytes) {
        model.push_str(raw_str.trim());
    }
    if model.is_empty() {
        model.push_str("Generic ATA Drive");
    }

    // Слово 49, бит 9: устройство поддерживает LBA. Без LBA работать нельзя.
    if (ident[49] & (1 << 9)) == 0 {
        return None;
    }

    // Бит 10 в слове 83 указывает на поддержку LBA48
    let supports_lba48 = (ident[83] & (1 << 10)) != 0;
    let lba28_sectors = (ident[60] as u64) | ((ident[61] as u64) << 16);
    let lba48_sectors = (ident[100] as u64)
        | ((ident[101] as u64) << 16)
        | ((ident[102] as u64) << 32)
        | ((ident[103] as u64) << 48);

    let (sectors, is_lba48) = if supports_lba48 && lba48_sectors > 0 {
        (lba48_sectors, true)
    } else {
        (lba28_sectors, false)
    };

    let size_mb = (sectors * 512) / (1024 * 1024);

    Some(AtaDrive {
        index,
        io_base,
        ctrl_base,
        is_slave,
        is_lba48,
        channel_name,
        model,
        sectors,
        size_mb,
    })
}

pub fn init() {
    let candidates = [
        (PRIMARY_IO, PRIMARY_CTRL, false, "Primary Master"),
        (PRIMARY_IO, PRIMARY_CTRL, true, "Primary Slave"),
        (SECONDARY_IO, SECONDARY_CTRL, false, "Secondary Master"),
        (SECONDARY_IO, SECONDARY_CTRL, true, "Secondary Slave"),
    ];

    let mut found = Vec::new();
    for (io, ctrl, slave, name) in candidates {
        if let Some(drive) = unsafe { probe_drive(found.len(), io, ctrl, slave, name) } {
            found.push(drive);
        }
    }

    *DRIVES.lock() = found;
}

pub fn list_drives() -> Vec<AtaDrive> {
    DRIVES.lock().clone()
}

/// Программный сброс канала ATA (SRST). Используется для повтора после ошибки.
unsafe fn soft_reset(ctrl_base: u16) {
    outb(ctrl_base, 0x04);
    io_wait(ctrl_base);
    io_wait(ctrl_base);
    outb(ctrl_base, 0x00);
    io_wait(ctrl_base);
    for _ in 0..1_000_000 {
        if (inb(ctrl_base) & ATA_SR_BSY) == 0 {
            break;
        }
    }
}

fn check_range(drive: &AtaDrive, lba: u64, sector_count: u8) -> Result<(), &'static str> {
    if sector_count == 0 || drive.sectors == 0 {
        return Ok(());
    }
    match lba.checked_add(sector_count as u64) {
        Some(end) if end <= drive.sectors => Ok(()),
        _ => Err("LBA out of range"),
    }
}

/// Записывает адрес и команду чтения/записи. Возвращает, выбран ли режим LBA48.
unsafe fn issue_rw_command(
    drive: &AtaDrive,
    lba: u64,
    sector_count: u8,
    write: bool,
) -> Result<bool, &'static str> {
    let io_base = drive.io_base;
    let ctrl_base = drive.ctrl_base;
    let slave_bit = if drive.is_slave { 0x10 } else { 0x00 };
    let end = lba.saturating_add(sector_count as u64);
    let use_lba48 = drive.is_lba48 && (lba >= 0x0FFF_FFFF || end > 0x0FFF_FFFF);

    poll_ready(io_base, false)?;

    if use_lba48 {
        outb(io_base + 6, 0x40 | slave_bit);
        io_wait(ctrl_base);

        outb(io_base + 2, 0);
        outb(io_base + 3, ((lba >> 24) & 0xFF) as u8);
        outb(io_base + 4, ((lba >> 32) & 0xFF) as u8);
        outb(io_base + 5, ((lba >> 40) & 0xFF) as u8);

        outb(io_base + 2, sector_count);
        outb(io_base + 3, (lba & 0xFF) as u8);
        outb(io_base + 4, ((lba >> 8) & 0xFF) as u8);
        outb(io_base + 5, ((lba >> 16) & 0xFF) as u8);

        outb(
            io_base + 7,
            if write {
                ATA_CMD_WRITE_PIO_EXT
            } else {
                ATA_CMD_READ_PIO_EXT
            },
        );
    } else {
        if lba >= 0x0FFF_FFFF {
            return Err("LBA28 out of range");
        }
        outb(io_base + 6, 0xE0 | slave_bit | ((lba >> 24) & 0x0F) as u8);
        io_wait(ctrl_base);

        outb(io_base + 2, sector_count);
        outb(io_base + 3, (lba & 0xFF) as u8);
        outb(io_base + 4, ((lba >> 8) & 0xFF) as u8);
        outb(io_base + 5, ((lba >> 16) & 0xFF) as u8);

        outb(
            io_base + 7,
            if write {
                ATA_CMD_WRITE_PIO
            } else {
                ATA_CMD_READ_PIO
            },
        );
    }

    Ok(use_lba48)
}

unsafe fn read_sectors_raw(
    drive: &AtaDrive,
    lba: u64,
    sector_count: u8,
    out_buf: &mut [u8],
) -> Result<(), &'static str> {
    let io_base = drive.io_base;
    let ctrl_base = drive.ctrl_base;
    issue_rw_command(drive, lba, sector_count, false)?;

    for s in 0..(sector_count as usize) {
        io_wait(ctrl_base);
        poll_ready(io_base, true)?;

        let offset = s * 512;
        for w in 0..256 {
            let word = inw(io_base);
            out_buf[offset + w * 2] = (word & 0xFF) as u8;
            out_buf[offset + w * 2 + 1] = (word >> 8) as u8;
        }
    }
    Ok(())
}

pub fn read_sectors(
    drive_idx: usize,
    lba: u64,
    sector_count: u8,
    out_buf: &mut [u8],
) -> Result<(), &'static str> {
    if sector_count == 0 {
        return Ok(());
    }
    let required_bytes = (sector_count as usize) * 512;
    if out_buf.len() < required_bytes {
        return Err("Buffer too small");
    }

    let drives = DRIVES.lock();
    let drive = drives.get(drive_idx).ok_or("Drive not found")?;
    check_range(drive, lba, sector_count)?;

    match unsafe { read_sectors_raw(drive, lba, sector_count, out_buf) } {
        Ok(()) => Ok(()),
        Err(e) => {
            // Один повтор после программного сброса канала.
            unsafe { soft_reset(drive.ctrl_base) };
            unsafe { read_sectors_raw(drive, lba, sector_count, out_buf) }.map_err(|_| e)
        }
    }
}

unsafe fn write_sectors_raw(
    drive: &AtaDrive,
    lba: u64,
    sector_count: u8,
    data: &[u8],
) -> Result<(), &'static str> {
    let io_base = drive.io_base;
    let ctrl_base = drive.ctrl_base;
    let use_lba48 = issue_rw_command(drive, lba, sector_count, true)?;

    for s in 0..(sector_count as usize) {
        io_wait(ctrl_base);
        poll_ready(io_base, true)?;

        let offset = s * 512;
        for w in 0..256 {
            let lo = data[offset + w * 2] as u16;
            let hi = data[offset + w * 2 + 1] as u16;
            outw(io_base, lo | (hi << 8));
        }
    }

    outb(
        io_base + 7,
        if use_lba48 {
            ATA_CMD_CACHE_FLUSH_EXT
        } else {
            ATA_CMD_CACHE_FLUSH
        },
    );
    poll_ready(io_base, false)?;
    Ok(())
}

pub fn write_sectors(
    drive_idx: usize,
    lba: u64,
    sector_count: u8,
    data: &[u8],
) -> Result<(), &'static str> {
    if sector_count == 0 {
        return Ok(());
    }
    let required_bytes = (sector_count as usize) * 512;
    if data.len() < required_bytes {
        return Err("Input slice too small");
    }

    let drives = DRIVES.lock();
    let drive = drives.get(drive_idx).ok_or("Drive not found")?;
    check_range(drive, lba, sector_count)?;

    match unsafe { write_sectors_raw(drive, lba, sector_count, data) } {
        Ok(()) => Ok(()),
        Err(e) => {
            unsafe { soft_reset(drive.ctrl_base) };
            unsafe { write_sectors_raw(drive, lba, sector_count, data) }.map_err(|_| e)
        }
    }
}
