//! GDT, TSS и стек ring 0.

use crate::sync::SyncCell;
use core::arch::asm;

pub const KERNEL_CODE_SEL: u16 = 0x08;
pub const KERNEL_DATA_SEL: u16 = 0x10;
pub const USER_CODE_SEL: u16 = 0x18 | 3;
pub const USER_DATA_SEL: u16 = 0x20 | 3;
pub const TSS_SEL: u16 = 0x28;

const DOUBLE_FAULT_IST_INDEX: usize = 0;
const IST_STACK_SIZE: usize = 4096 * 2; // 8 КБ аварийного стека
const RING0_STACK_SIZE: usize = 4096 * 8; // 32 КБ стек ядра для прерываний и syscall из ring 3

#[repr(C, packed)]
#[derive(Copy, Clone)]
struct GdtEntry {
    limit_low: u16,
    base_low: u16,
    base_mid: u8,
    access: u8,
    granularity: u8,
    base_high: u8,
}

impl GdtEntry {
    const fn null() -> Self {
        Self {
            limit_low: 0,
            base_low: 0,
            base_mid: 0,
            access: 0,
            granularity: 0,
            base_high: 0,
        }
    }

    const fn new(access: u8, flags: u8) -> Self {
        Self {
            limit_low: 0xFFFF,
            base_low: 0,
            base_mid: 0,
            access,
            granularity: (flags & 0xF0) | 0x0F,
            base_high: 0,
        }
    }
}

// 64-битный дескриптор TSS занимает 16 байт (2 слота в GDT)
#[repr(C, packed)]
#[derive(Copy, Clone)]
struct TssDescriptor {
    limit_low: u16,
    base_low: u16,
    base_mid1: u8,
    access: u8,
    granularity: u8,
    base_mid2: u8,
    base_high: u32,
    reserved: u32,
}

#[repr(C, packed)]
pub struct TaskStateSegment {
    reserved1: u32,
    pub rsp0: u64,
    pub rsp1: u64,
    pub rsp2: u64,
    reserved2: u64,
    pub ist: [u64; 7],
    reserved3: u64,
    reserved4: u16,
    pub iomap_base: u16,
}

impl TaskStateSegment {
    const fn new() -> Self {
        Self {
            reserved1: 0,
            rsp0: 0,
            rsp1: 0,
            rsp2: 0,
            reserved2: 0,
            ist: [0; 7],
            reserved3: 0,
            reserved4: 0,
            iomap_base: core::mem::size_of::<TaskStateSegment>() as u16,
        }
    }
}

#[repr(C, packed)]
struct GdtTable {
    null: GdtEntry,
    kernel_code: GdtEntry,
    kernel_data: GdtEntry,
    user_code: GdtEntry,
    user_data: GdtEntry,
    tss: TssDescriptor,
}

#[repr(C, packed)]
struct GdtPtr {
    limit: u16,
    base: u64,
}

#[repr(align(16))]
#[allow(dead_code)]
struct AlignedStack([u8; IST_STACK_SIZE]);

static TSS: SyncCell<TaskStateSegment> = SyncCell::new(TaskStateSegment::new());
static DOUBLE_FAULT_STACK: SyncCell<AlignedStack> =
    SyncCell::new(AlignedStack([0; IST_STACK_SIZE]));

#[repr(align(16))]
#[allow(dead_code)]
struct Ring0Stack([u8; RING0_STACK_SIZE]);

static RING0_STACK: SyncCell<Ring0Stack> = SyncCell::new(Ring0Stack([0; RING0_STACK_SIZE]));

static GDT: SyncCell<GdtTable> = SyncCell::new(GdtTable {
    null: GdtEntry::null(),
    // 0x9A = Present | Ring 0 | Code | Exec/Read, 0x20 = Long Mode (L=1)
    kernel_code: GdtEntry::new(0x9A, 0x20),
    // 0x92 = Present | Ring 0 | Data | Read/Write
    kernel_data: GdtEntry::new(0x92, 0x00),
    // 0xFA = Present | Ring 3 | Code | Exec/Read, 0x20 = Long Mode (L=1)
    user_code: GdtEntry::new(0xFA, 0x20),
    // 0xF2 = Present | Ring 3 | Data | Read/Write
    user_data: GdtEntry::new(0xF2, 0x00),
    tss: TssDescriptor {
        limit_low: 0,
        base_low: 0,
        base_mid1: 0,
        access: 0,
        granularity: 0,
        base_mid2: 0,
        base_high: 0,
        reserved: 0,
    },
});

static GDTP: SyncCell<GdtPtr> = SyncCell::new(GdtPtr { limit: 0, base: 0 });

pub fn init() {
    unsafe {
        let tss = &mut *TSS.get();
        let stack_start = DOUBLE_FAULT_STACK.get() as u64;
        let stack_end = stack_start + IST_STACK_SIZE as u64;
        tss.ist[DOUBLE_FAULT_IST_INDEX] = stack_end;
        // RSP0 — стек ядра, на который CPU переключается при входе из ring 3.
        tss.rsp0 = RING0_STACK.get() as u64 + RING0_STACK_SIZE as u64;

        let tss_addr = tss as *const TaskStateSegment as u64;
        let tss_limit = (core::mem::size_of::<TaskStateSegment>() - 1) as u16;

        let gdt = &mut *GDT.get();
        gdt.tss = TssDescriptor {
            limit_low: tss_limit,
            base_low: (tss_addr & 0xFFFF) as u16,
            base_mid1: ((tss_addr >> 16) & 0xFF) as u8,
            access: 0x89, // Present | 64-bit TSS (Available)
            granularity: 0x00,
            base_mid2: ((tss_addr >> 24) & 0xFF) as u8,
            base_high: ((tss_addr >> 32) & 0xFFFFFFFF) as u32,
            reserved: 0,
        };

        let ptr = &mut *GDTP.get();
        ptr.limit = (core::mem::size_of::<GdtTable>() - 1) as u16;
        ptr.base = gdt as *const GdtTable as u64;

        // Загружаем новый GDTR и перезагружаем CS через far return (retfq)
        asm!(
            "lgdt [{gdtp}]",
            "push {kcode}",
            "lea {tmp}, [rip + 2f]",
            "push {tmp}",
            "retfq",
            "2:",
            "mov ds, {kdata:x}",
            "mov es, {kdata:x}",
            "mov fs, {kdata:x}",
            "mov gs, {kdata:x}",
            "mov ss, {kdata:x}",
            "ltr {tss:x}",
            gdtp = in(reg) ptr,
            kcode = in(reg) KERNEL_CODE_SEL as u64,
            kdata = in(reg) KERNEL_DATA_SEL,
            tss = in(reg) TSS_SEL,
            tmp = lateout(reg) _,
            options(preserves_flags),
        );
    }
}
