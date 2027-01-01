//! Перечисление и конфигурация устройств PCI.

use crate::io::{inl, outl};
use alloc::vec::Vec;

const PCI_CONFIG_ADDR: u16 = 0xCF8;
const PCI_CONFIG_DATA: u16 = 0xCFC;

#[derive(Debug, Clone, Copy)]
pub struct PciDevice {
    pub bus: u8,
    pub slot: u8,
    pub func: u8,
    pub vendor_id: u16,
    pub device_id: u16,
    pub class_code: u8,
    pub subclass: u8,
    pub prog_if: u8,
    pub header_type: u8,
}

impl PciDevice {
    pub fn vendor_name(&self) -> &'static str {
        match self.vendor_id {
            0x8086 => "Intel",
            0x1234 => "QEMU",
            0x1AF4 => "Red Hat / VirtIO",
            0x1B36 => "QEMU PCI",
            0x10EC => "Realtek",
            0x1022 => "AMD",
            0x10DE => "NVIDIA",
            0x80EE => "VirtualBox",
            _ => "Unknown Vendor",
        }
    }

    pub fn class_name(&self) -> &'static str {
        match (self.class_code, self.subclass) {
            (0x00, 0x01) => "VGA-Compatible Device",
            (0x01, 0x01) => "IDE Storage Controller",
            (0x01, 0x06) => "SATA AHCI Controller",
            (0x01, 0x08) => "NVMe Controller",
            (0x01, _) => "Mass Storage Controller",
            (0x02, 0x00) => "Ethernet Controller",
            (0x02, _) => "Network Controller",
            (0x03, 0x00) => "VGA Display Controller",
            (0x03, _) => "Display Controller",
            (0x04, 0x01) | (0x04, 0x03) => "Audio Device",
            (0x04, _) => "Multimedia Controller",
            (0x05, _) => "Memory Controller",
            (0x06, 0x00) => "Host Bridge",
            (0x06, 0x01) => "ISA Bridge",
            (0x06, 0x04) => "PCI-to-PCI Bridge",
            (0x06, 0x80) => "Other Bridge Device",
            (0x06, _) => "Bridge Device",
            (0x07, _) => "Communication Controller",
            (0x08, _) => "System Peripheral",
            (0x0C, 0x03) => "USB Controller",
            (0x0C, 0x05) => "SMBus Controller",
            (0x0C, _) => "Serial Bus Controller",
            _ => "Other Device",
        }
    }
}

fn config_address(bus: u8, slot: u8, func: u8, offset: u8) -> u32 {
    (1 << 31)
        | ((bus as u32) << 16)
        | (((slot & 0x1F) as u32) << 11)
        | (((func & 0x07) as u32) << 8)
        | ((offset & 0xFC) as u32)
}

pub fn config_read_u32(bus: u8, slot: u8, func: u8, offset: u8) -> u32 {
    unsafe {
        outl(PCI_CONFIG_ADDR, config_address(bus, slot, func, offset));
        inl(PCI_CONFIG_DATA)
    }
}

pub fn config_read_u16(bus: u8, slot: u8, func: u8, offset: u8) -> u16 {
    let raw = config_read_u32(bus, slot, func, offset & !0x03);
    ((raw >> (((offset & 0x02) * 8) as u32)) & 0xFFFF) as u16
}

pub fn config_read_u8(bus: u8, slot: u8, func: u8, offset: u8) -> u8 {
    let raw = config_read_u32(bus, slot, func, offset & !0x03);
    ((raw >> (((offset & 0x03) * 8) as u32)) & 0xFF) as u8
}

pub fn config_write_u32(bus: u8, slot: u8, func: u8, offset: u8, val: u32) {
    unsafe {
        outl(PCI_CONFIG_ADDR, config_address(bus, slot, func, offset));
        outl(PCI_CONFIG_DATA, val);
    }
}

fn read_device(bus: u8, slot: u8, func: u8) -> Option<PciDevice> {
    let reg0 = config_read_u32(bus, slot, func, 0x00);
    let vendor_id = (reg0 & 0xFFFF) as u16;
    if vendor_id == 0xFFFF || vendor_id == 0x0000 {
        return None;
    }

    let device_id = ((reg0 >> 16) & 0xFFFF) as u16;
    let reg2 = config_read_u32(bus, slot, func, 0x08);
    let prog_if = ((reg2 >> 8) & 0xFF) as u8;
    let subclass = ((reg2 >> 16) & 0xFF) as u8;
    let class_code = ((reg2 >> 24) & 0xFF) as u8;

    let reg3 = config_read_u32(bus, slot, func, 0x0C);
    let header_type = ((reg3 >> 16) & 0xFF) as u8;

    Some(PciDevice {
        bus,
        slot,
        func,
        vendor_id,
        device_id,
        class_code,
        subclass,
        prog_if,
        header_type,
    })
}

/// Сканирует все шины (0..255), слоты (0..31) и функции (0..7) PCI.
pub fn scan_bus() -> Vec<PciDevice> {
    let mut devices = Vec::new();

    for bus in 0..=255u8 {
        for slot in 0..32u8 {
            if let Some(dev0) = read_device(bus, slot, 0) {
                let is_multifunction = (dev0.header_type & 0x80) != 0;
                devices.push(dev0);

                if is_multifunction {
                    for func in 1..8u8 {
                        if let Some(dev_fn) = read_device(bus, slot, func) {
                            devices.push(dev_fn);
                        }
                    }
                }
            }
        }
    }

    devices
}

pub fn read_u32(bus: u8, slot: u8, func: u8, offset: u8) -> u32 {
    config_read_u32(bus, slot, func, offset)
}

pub fn write_u32(bus: u8, slot: u8, func: u8, offset: u8, val: u32) {
    config_write_u32(bus, slot, func, offset, val);
}

pub fn enable_bus_master_and_mem(bus: u8, slot: u8, func: u8) {
    let cmd_status = read_u32(bus, slot, func, 0x04);
    // Бит 1 = Memory Space Enable, Бит 2 = Bus Master Enable (нужно для DMA в NVMe)
    let updated = cmd_status | (1 << 1) | (1 << 2);
    write_u32(bus, slot, func, 0x04, updated);
}

/// Читает Base Address Register по индексу (0..5). Поддерживает 32- и
/// 64-битные BAR, а также I/O BAR (возвращает адрес без служебных битов).
pub fn read_bar_at(bus: u8, slot: u8, func: u8, bar: u8) -> u64 {
    if bar > 5 {
        return 0;
    }
    let offset = 0x10 + bar * 4;
    let value = config_read_u32(bus, slot, func, offset);
    if (value & 1) != 0 {
        // I/O пространство
        return (value & !0x3) as u64;
    }
    let is_64bit = ((value >> 1) & 0x3) == 0x2;
    let low = (value & 0xFFFF_FFF0) as u64;
    if is_64bit && bar < 5 {
        let high = config_read_u32(bus, slot, func, offset + 4) as u64;
        low | (high << 32)
    } else {
        low
    }
}

pub fn read_bar64(bus: u8, slot: u8, func: u8) -> u64 {
    read_bar_at(bus, slot, func, 0)
}
