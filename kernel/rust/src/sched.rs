//! Кооперативный планировщик (round-robin) для ядра с поддержкой таймера.
//!
//! - `tick()` вызывается из обработчика IRQ0 (PIT). Ведёт счётчик кванта
//!   и устанавливает флаг `NEED_RESCHED`, когда квант исчерпан; также
//!   будит задачи, чей срок сна истёк.
//! - `yield_now()` переключает контекст, если есть готовая задача или
//!   установлен флаг `NEED_RESCHED`.
//! - `sleep(ticks)` блокирует текущую задачу на указанное число тиков.

use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

const STACK_SIZE: usize = 16 * 1024;
const MAX_TASKS: usize = 16;
const QUANTUM: u64 = 5; // тиков PIT на один квант

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TaskState {
    Ready,
    Running,
    Blocked,
    Dead,
}

pub struct Task {
    pub id: u64,
    pub state: TaskState,
    pub rsp: u64,
    pub stack: Vec<u8>,
    pub wake_at: u64, // тик, на котором задача проснётся (для Blocked)
}

static mut TASKS: [Option<Task>; MAX_TASKS] = [const { None }; MAX_TASKS];
static mut CURRENT: usize = 0;
static mut TASK_COUNT: usize = 0;
static NEXT_ID: AtomicU64 = AtomicU64::new(1);
static QUANTUM_LEFT: AtomicU64 = AtomicU64::new(QUANTUM);
static NEED_RESCHED: AtomicBool = AtomicBool::new(false);
static TICKS: AtomicU64 = AtomicU64::new(0);

#[no_mangle]
#[inline(never)]
pub extern "C" fn sched_switch(old_rsp_ptr: *mut u64, new_rsp: u64) {
    unsafe {
        core::arch::asm!(
            "push rbx",
            "push rbp",
            "push r12",
            "push r13",
            "push r14",
            "push r15",
            "mov [rdi], rsp",
            "mov rsp, rsi",
            "pop r15",
            "pop r14",
            "pop r13",
            "pop r12",
            "pop rbp",
            "pop rbx",
            "ret",
            in("rdi") old_rsp_ptr,
            in("rsi") new_rsp,
            options(nostack)
        );
    }
}

unsafe fn alloc_task(entry: fn()) -> Option<usize> {
    for i in 0..MAX_TASKS {
        if TASKS[i].is_none() {
            let mut stack = alloc::vec![0u8; STACK_SIZE];
            let top = (stack.as_mut_ptr() as usize + STACK_SIZE) & !0xF;
            let mut sp = top;
            sp -= 8 * 7;
            let slots = sp as *mut u64;
            for k in 0..6 {
                slots.add(k).write(0);
            }
            slots.add(6).write(entry as usize as u64);
            let task = Task {
                id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
                state: TaskState::Ready,
                rsp: sp as u64,
                stack,
                wake_at: 0,
            };
            TASKS[i] = Some(task);
            TASK_COUNT += 1;
            return Some(i);
        }
    }
    None
}

pub fn spawn(entry: fn()) {
    unsafe {
        alloc_task(entry);
    }
}

/// Вызывается из обработчика IRQ0 (PIT, 100 Гц).
pub fn tick() {
    TICKS.fetch_add(1, Ordering::Relaxed);
    // Уменьшаем квант текущей задачи.
    let left = QUANTUM_LEFT.load(Ordering::Relaxed);
    if left <= 1 {
        NEED_RESCHED.store(true, Ordering::Relaxed);
        QUANTUM_LEFT.store(QUANTUM, Ordering::Relaxed);
    } else {
        QUANTUM_LEFT.store(left - 1, Ordering::Relaxed);
    }
    // Будим задачи, чей срок сна истёк.
    let now = TICKS.load(Ordering::Relaxed);
    unsafe {
        for i in 0..MAX_TASKS {
            if let Some(t) = &mut TASKS[i] {
                if t.state == TaskState::Blocked && now >= t.wake_at {
                    t.state = TaskState::Ready;
                }
            }
        }
    }
}

pub fn get_ticks() -> u64 {
    TICKS.load(Ordering::Relaxed)
}

pub fn yield_now() {
    unsafe {
        // Будим просроченные задачи (на случай ручного вызова).
        let now = TICKS.load(Ordering::Relaxed);
        for i in 0..MAX_TASKS {
            if let Some(t) = &mut TASKS[i] {
                if t.state == TaskState::Blocked && now >= t.wake_at {
                    t.state = TaskState::Ready;
                }
            }
        }

        // Сброс флага.
        NEED_RESCHED.store(false, Ordering::Relaxed);

        let start = CURRENT;
        let mut next = (CURRENT + 1) % MAX_TASKS;
        while next != start {
            if let Some(t) = &TASKS[next] {
                if t.state == TaskState::Ready {
                    break;
                }
            }
            next = (next + 1) % MAX_TASKS;
        }
        let other_ready = if next != start {
            true
        } else {
            TASKS[next].as_ref().map(|t| t.state == TaskState::Ready).unwrap_or(false)
        };
        if !other_ready {
            return;
        }
        if next == CURRENT {
            return;
        }

        if let Some(t) = &mut TASKS[CURRENT] {
            if t.state == TaskState::Running {
                t.state = TaskState::Ready;
            }
        }
        if let Some(t) = &mut TASKS[next] {
            t.state = TaskState::Running;
        }

        let old_rsp_ptr = &mut TASKS[CURRENT].as_mut().unwrap().rsp as *mut u64;
        let new_rsp = TASKS[next].as_ref().unwrap().rsp;
        CURRENT = next;
        QUANTUM_LEFT.store(QUANTUM, Ordering::Relaxed);

        sched_switch(old_rsp_ptr, new_rsp);
    }
}

/// Заблокировать текущую задачу на `ticks` тиков PIT.
pub fn sleep(ticks: u64) {
    unsafe {
        let wake = TICKS.load(Ordering::Relaxed) + ticks.max(1);
        if let Some(t) = &mut TASKS[CURRENT] {
            t.state = TaskState::Blocked;
            t.wake_at = wake;
        }
    }
    yield_now();
}

pub fn init() {
    unsafe {
        let rsp: u64;
        core::arch::asm!("mov {}, rsp", out(reg) rsp, options(nomem, nostack));
        let task = Task {
            id: 0,
            state: TaskState::Running,
            rsp,
            stack: Vec::new(),
            wake_at: 0,
        };
        TASKS[0] = Some(task);
        CURRENT = 0;
        TASK_COUNT = 1;
        QUANTUM_LEFT.store(QUANTUM, Ordering::Relaxed);
    }
}

pub fn task_count() -> usize {
    unsafe { TASK_COUNT }
}

pub fn current_id() -> u64 {
    unsafe { TASKS[CURRENT].as_ref().map(|t| t.id).unwrap_or(0) }
}
