//! Драйвер NVMe (PCIe): очереди команд и чтение секторов через DMA.

use crate::sync::IrqMutex;
use crate::{pci, pmm, vmm};
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr::{read_volatile, write_volatile};

// Смещения регистров контроллера NVMe в BAR0 (MMIO)
const NVME_REG_CAP: usize = 0x00; // Controller Capabilities (64-bit)
const NVME_REG_CC: usize = 0x14; // Controller Configuration (32-bit)
const NVME_REG_CSTS: usize = 0x1C; // Controller Status (32-bit)
const NVME_REG_AQA: usize = 0x24; // Admin Queue Attributes (32-bit)
const NVME_REG_ASQ: usize = 0x28; // Admin Submission Queue Base Address (64-bit)
const NVME_REG_ACQ: usize = 0x30; // Admin Completion Queue Base Address (64-bit)

const QUEUE_DEPTH: usize = 16;

#[repr(C, align(64))]
#[derive(Copy, Clone, Default)]
struct NvmeSubmissionEntry {
    cdw0: u32,
    nsid: u32,
    rsvd2: u64,
    mptr: u64,
    prp1: u64,
    prp2: u64,
    cdw10: u32,
    cdw11: u32,
    cdw12: u32,
    cdw13: u32,
    cdw14: u32,
    cdw15: u32,
}

#[repr(C, align(16))]
#[derive(Copy, Clone, Default)]
struct NvmeCompletionEntry {
    result: u32,
    rsvd: u32,
    sq_head: u16,
    sq_id: u16,
    cid: u16,
    status: u16,
}

#[derive(Clone, Debug)]
pub struct NvmeDrive {
    pub index: usize,
    pub pci_bus: u8,
    pub pci_slot: u8,
    pub pci_func: u8,
    pub model: String,
    pub serial: String,
    pub sectors: u64,
    pub block_size: u32,
    pub size_gb: u64,
}

struct NvmeController {
    drive: NvmeDrive,
    bar0: usize,
    doorbell_stride: usize,
    admin_sq: *mut NvmeSubmissionEntry,
    admin_cq: *mut NvmeCompletionEntry,
    admin_sq_tail: usize,
    admin_cq_head: usize,
    admin_phase: u16,
    io_sq: *mut NvmeSubmissionEntry,
    io_cq: *mut NvmeCompletionEntry,
    io_sq_tail: usize,
    io_cq_head: usize,
    io_phase: u16,
    next_cid: u16,
}

unsafe impl Send for NvmeController {}

static NVME_CTRL: IrqMutex<Option<NvmeController>> = IrqMutex::new(None);

impl NvmeController {
    #[inline]
    unsafe fn read32(&self, offset: usize) -> u32 {
        read_volatile((self.bar0 + offset) as *const u32)
    }

    #[inline]
    unsafe fn write32(&self, offset: usize, val: u32) {
        write_volatile((self.bar0 + offset) as *mut u32, val);
    }

    #[inline]
    unsafe fn read64(&self, offset: usize) -> u64 {
        let lo = self.read32(offset) as u64;
        let hi = self.read32(offset + 4) as u64;
        lo | (hi << 32)
    }

    #[inline]
    unsafe fn write64(&self, offset: usize, val: u64) {
        self.write32(offset, val as u32);
        self.write32(offset + 4, (val >> 32) as u32);
    }

    #[inline]
    unsafe fn ring_sq_doorbell(&self, qid: usize, tail: usize) {
        let offset = 0x1000 + (2 * qid) * self.doorbell_stride;
        self.write32(offset, tail as u32);
    }

    #[inline]
    unsafe fn ring_cq_doorbell(&self, qid: usize, head: usize) {
        let offset = 0x1000 + (2 * qid + 1) * self.doorbell_stride;
        self.write32(offset, head as u32);
    }

    unsafe fn submit_admin(&mut self, mut cmd: NvmeSubmissionEntry) -> Result<u32, &'static str> {
        let cid = self.next_cid;
        self.next_cid = self.next_cid.wrapping_add(1);
        cmd.cdw0 = (cmd.cdw0 & 0x0000_FFFF) | ((cid as u32) << 16);

        let idx = self.admin_sq_tail;
        write_volatile(self.admin_sq.add(idx), cmd);
        self.admin_sq_tail = (idx + 1) % QUEUE_DEPTH;
        self.ring_sq_doorbell(0, self.admin_sq_tail);

        for _ in 0..2_000_000 {
            if (self.read32(NVME_REG_CSTS) & 0x02) != 0 {
                return Err("NVMe Controller Fatal Status");
            }
            let cqe = read_volatile(self.admin_cq.add(self.admin_cq_head));
            let phase = cqe.status & 1;
            if phase == self.admin_phase {
                self.admin_cq_head += 1;
                if self.admin_cq_head >= QUEUE_DEPTH {
                    self.admin_cq_head = 0;
                    self.admin_phase ^= 1;
                }
                self.ring_cq_doorbell(0, self.admin_cq_head);

                let status_code = (cqe.status >> 1) & 0x7FF;
                if status_code != 0 {
                    return Err("NVMe Admin Command Failed");
                }
                return Ok(cqe.result);
            }
            core::hint::spin_loop();
        }
        Err("NVMe Admin Timeout")
    }

    unsafe fn submit_io(&mut self, mut cmd: NvmeSubmissionEntry) -> Result<u32, &'static str> {
        let cid = self.next_cid;
        self.next_cid = self.next_cid.wrapping_add(1);
        cmd.cdw0 = (cmd.cdw0 & 0x0000_FFFF) | ((cid as u32) << 16);

        let idx = self.io_sq_tail;
        write_volatile(self.io_sq.add(idx), cmd);
        self.io_sq_tail = (idx + 1) % QUEUE_DEPTH;
        self.ring_sq_doorbell(1, self.io_sq_tail);

        for _ in 0..2_000_000 {
            if (self.read32(NVME_REG_CSTS) & 0x02) != 0 {
                return Err("NVMe Controller Fatal Status");
            }
            let cqe = read_volatile(self.io_cq.add(self.io_cq_head));
            let phase = cqe.status & 1;
            if phase == self.io_phase {
                self.io_cq_head += 1;
                if self.io_cq_head >= QUEUE_DEPTH {
                    self.io_cq_head = 0;
                    self.io_phase ^= 1;
                }
                self.ring_cq_doorbell(1, self.io_cq_head);

                let status_code = (cqe.status >> 1) & 0x7FF;
                if status_code != 0 {
                    return Err("NVMe I/O Command Failed");
                }
                return Ok(cqe.result);
            }
            core::hint::spin_loop();
        }
        Err("NVMe I/O Timeout")
    }
}

pub fn init() {
    let devices = pci::scan_bus();
    // Ищем PCIe NVMe контроллер: Class 0x01 (Mass Storage), Subclass 0x08 (NVM), ProgIF 0x02 (NVMe)
    let nvme_pci = match devices
        .into_iter()
        .find(|d| d.class_code == 0x01 && d.subclass == 0x08 && d.prog_if == 0x02)
    {
        Some(d) => d,
        None => return,
    };

    pci::enable_bus_master_and_mem(nvme_pci.bus, nvme_pci.slot, nvme_pci.func);
    let bar0_phys = pci::read_bar64(nvme_pci.bus, nvme_pci.slot, nvme_pci.func);
    if bar0_phys == 0 {
        return;
    }

    // Отображаем 16 КБ MMIO регистров NVMe в виртуальную память (на случай если BAR0 > 4 ГБ на реальном ПК)
    for page_i in 0..4u64 {
        let addr = bar0_phys + page_i * 4096;
        if vmm::virt_to_phys(addr).is_none() {
            vmm::map_page(addr, addr, vmm::PAGE_WRITABLE);
        }
    }

    let admin_sq_phys = match pmm::alloc_frame() {
        Some(p) => p,
        None => return,
    };
    let admin_cq_phys = match pmm::alloc_frame() {
        Some(p) => p,
        None => return,
    };
    let io_sq_phys = match pmm::alloc_frame() {
        Some(p) => p,
        None => return,
    };
    let io_cq_phys = match pmm::alloc_frame() {
        Some(p) => p,
        None => return,
    };
    let identify_buf_phys = match pmm::alloc_frame() {
        Some(p) => p,
        None => return,
    };

    unsafe {
        let mut ctrl = NvmeController {
            drive: NvmeDrive {
                index: 0,
                pci_bus: nvme_pci.bus,
                pci_slot: nvme_pci.slot,
                pci_func: nvme_pci.func,
                model: String::from("NVMe SSD"),
                serial: String::new(),
                sectors: 0,
                block_size: 512,
                size_gb: 0,
            },
            bar0: bar0_phys as usize,
            doorbell_stride: 4,
            admin_sq: admin_sq_phys as *mut NvmeSubmissionEntry,
            admin_cq: admin_cq_phys as *mut NvmeCompletionEntry,
            admin_sq_tail: 0,
            admin_cq_head: 0,
            admin_phase: 1,
            io_sq: io_sq_phys as *mut NvmeSubmissionEntry,
            io_cq: io_cq_phys as *mut NvmeCompletionEntry,
            io_sq_tail: 0,
            io_cq_head: 0,
            io_phase: 1,
            next_cid: 1,
        };

        let cap = ctrl.read64(NVME_REG_CAP);
        let dstrd = ((cap >> 32) & 0xF) as usize;
        ctrl.doorbell_stride = 4 << dstrd;

        // 1. Отключаем контроллер перед настройкой очередей (CC.EN = 0)
        let mut cc = ctrl.read32(NVME_REG_CC);
        if (cc & 1) != 0 {
            ctrl.write32(NVME_REG_CC, cc & !1);
            let mut disabled = false;
            for _ in 0..1_000_000 {
                if (ctrl.read32(NVME_REG_CSTS) & 1) == 0 {
                    disabled = true;
                    break;
                }
            }
            if !disabled {
                pmm::free_frame(admin_sq_phys);
                pmm::free_frame(admin_cq_phys);
                pmm::free_frame(io_sq_phys);
                pmm::free_frame(io_cq_phys);
                pmm::free_frame(identify_buf_phys);
                return;
            }
        }

        // 2. Настраиваем Admin Submission & Completion Queues
        let aqa = (((QUEUE_DEPTH - 1) as u32) << 16) | ((QUEUE_DEPTH - 1) as u32);
        ctrl.write32(NVME_REG_AQA, aqa);
        ctrl.write64(NVME_REG_ASQ, admin_sq_phys);
        ctrl.write64(NVME_REG_ACQ, admin_cq_phys);

        // 3. Включаем контроллер: IOSQES=6 (64B), IOCQES=4 (16B), MPS=0 (4KB), EN=1
        cc = (6 << 16) | (4 << 20) | 1;
        ctrl.write32(NVME_REG_CC, cc);

        let mut ready = false;
        for _ in 0..2_000_000 {
            if (ctrl.read32(NVME_REG_CSTS) & 1) != 0 {
                ready = true;
                break;
            }
        }
        if !ready {
            pmm::free_frame(identify_buf_phys);
            return;
        }

        // 4. Команда Admin Identify Controller (Opcode 0x06, CNS = 1)
        let id_ctrl_cmd = NvmeSubmissionEntry {
            cdw0: 0x06,
            prp1: identify_buf_phys,
            cdw10: 1,
            ..NvmeSubmissionEntry::default()
        };

        if ctrl.submit_admin(id_ctrl_cmd).is_ok() {
            let raw = core::slice::from_raw_parts(identify_buf_phys as *const u8, 4096);
            if let Ok(sn) = core::str::from_utf8(&raw[4..24]) {
                ctrl.drive.serial = String::from(sn.trim());
            }
            if let Ok(mn) = core::str::from_utf8(&raw[24..64]) {
                let trimmed = mn.trim();
                if !trimmed.is_empty() {
                    ctrl.drive.model = String::from(trimmed);
                }
            }
        }

        // 5. Команда Admin Identify Namespace 1 (Opcode 0x06, NSID = 1, CNS = 0)
        core::ptr::write_bytes(identify_buf_phys as *mut u8, 0, 4096);
        let id_ns_cmd = NvmeSubmissionEntry {
            cdw0: 0x06,
            nsid: 1,
            prp1: identify_buf_phys,
            cdw10: 0,
            ..NvmeSubmissionEntry::default()
        };

        if ctrl.submit_admin(id_ns_cmd).is_ok() {
            let ns_ptr = identify_buf_phys as *const u8;
            let nsze = read_volatile(ns_ptr as *const u64); // Total Namespace Size в блоках
            let flbas = read_volatile(ns_ptr.add(26));
            let fmt_idx = (flbas & 0xF) as usize;
            let lbaf = read_volatile((ns_ptr.add(128 + fmt_idx * 4)) as *const u32);
            let lbads = (lbaf >> 16) & 0xFF;
            let block_size = if lbads >= 9 { 1u32 << lbads } else { 512 };

            ctrl.drive.sectors = nsze;
            ctrl.drive.block_size = block_size;
            ctrl.drive.size_gb = (nsze.saturating_mul(block_size as u64)) / (1024 * 1024 * 1024);
        }

        // 6. Создаём I/O Completion Queue #1 (Opcode 0x05)
        let create_cq = NvmeSubmissionEntry {
            cdw0: 0x05,
            prp1: io_cq_phys,
            cdw10: (((QUEUE_DEPTH - 1) as u32) << 16) | 1, // QSIZE | QID=1
            cdw11: 1,                                      // Physically Contiguous (PC = 1)
            ..NvmeSubmissionEntry::default()
        };
        if ctrl.submit_admin(create_cq).is_err() {
            pmm::free_frame(identify_buf_phys);
            return;
        }

        // 7. Создаём I/O Submission Queue #1 (Opcode 0x01)
        let create_sq = NvmeSubmissionEntry {
            cdw0: 0x01,
            prp1: io_sq_phys,
            cdw10: (((QUEUE_DEPTH - 1) as u32) << 16) | 1, // QSIZE | QID=1
            cdw11: (1 << 16) | 1, // CQID=1 | Physically Contiguous (PC = 1)
            ..NvmeSubmissionEntry::default()
        };
        if ctrl.submit_admin(create_sq).is_err() {
            pmm::free_frame(identify_buf_phys);
            return;
        }

        pmm::free_frame(identify_buf_phys);
        *NVME_CTRL.lock() = Some(ctrl);
    }
}

pub fn list_drives() -> Vec<NvmeDrive> {
    let guard = NVME_CTRL.lock();
    match *guard {
        Some(ref c) => alloc::vec![c.drive.clone()],
        None => Vec::new(),
    }
}

/// Читает 1 сектор (512 Б) по 64-битному LBA через DMA с NVMe SSD
pub fn read_sector(lba: u64, out_buf: &mut [u8]) -> Result<(), &'static str> {
    let mut guard = NVME_CTRL.lock();
    let ctrl = guard.as_mut().ok_or("No NVMe controller found")?;

    let block_size = (ctrl.drive.block_size as usize).max(512);
    if block_size > 4096 {
        return Err("Unsupported NVMe block size");
    }
    if out_buf.len() < block_size {
        return Err("Buffer too small");
    }
    if ctrl.drive.sectors != 0 && lba >= ctrl.drive.sectors {
        return Err("LBA out of range");
    }

    let dma_page = pmm::alloc_frame().ok_or("Out of DMA memory")?;

    let read_cmd = NvmeSubmissionEntry {
        cdw0: 0x02, // NVMe I/O Read Opcode
        nsid: 1,
        prp1: dma_page,
        cdw10: lba as u32,
        cdw11: (lba >> 32) as u32,
        cdw12: 0, // 0 = 1 логический блок (NLB = count - 1)
        ..NvmeSubmissionEntry::default()
    };

    let res = unsafe { ctrl.submit_io(read_cmd) };
    if res.is_ok() {
        unsafe {
            core::ptr::copy_nonoverlapping(dma_page as *const u8, out_buf.as_mut_ptr(), block_size);
        }
    }
    pmm::free_frame(dma_page);
    res.map(|_| ())
}
