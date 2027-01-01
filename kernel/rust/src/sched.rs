//! Кооперативный планировщик (round-robin) для ядра с поддержкой таймера.
//!
//! - `tick()` вызывается из обработчика IRQ0 (PIT). Ведёт счётчик кванта
//!   и устанавливает флаг `NEED_RESCHED`, когда квант исчерпан; также
//!   будит задачи, чей срок сна истёк.
//! - `yield_now()` переключает контекст, если есть готовая задача или
//!   установлен флаг `NEED_RESCHED`.
//! - `sleep(ticks)` блокирует текущую задачу на указанное число тиков.
//!
//! Состояние планировщика защищено `IrqMutex`: пока идёт работа с таблицей
//! задач, прерывания отключены, поэтому гонок с таймером нет. Блокировка
//! снимается до переключения стека; `sched_switch` пишет RSP текущей задачи
//! напрямую в её атомарное поле.

use crate::sync::IrqMutex;
use alloc::vec::Vec;
use core::arch::asm;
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
    rsp: AtomicU64,
    _stack: Vec<u8>,
    wake_at: u64, // тик, на котором задача проснётся (для Blocked)
}

struct Scheduler {
    tasks: [Option<Task>; MAX_TASKS],
    current: usize,
    count: usize,
}

static SCHED: IrqMutex<Scheduler> = IrqMutex::new(Scheduler {
    tasks: [const { None }; MAX_TASKS],
    current: 0,
    count: 0,
});

static NEXT_ID: AtomicU64 = AtomicU64::new(1);
static QUANTUM_LEFT: AtomicU64 = AtomicU64::new(QUANTUM);
static NEED_RESCHED: AtomicBool = AtomicBool::new(false);
static TICKS: AtomicU64 = AtomicU64::new(0);

#[no_mangle]
#[inline(never)]
pub extern "C" fn sched_switch(old_rsp_ptr: *mut u64, new_rsp: u64) {
    unsafe {
        asm!(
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

fn build_task(entry: fn(), id: u64, state: TaskState) -> Task {
    let mut stack = alloc::vec![0u8; STACK_SIZE];
    let top = (stack.as_mut_ptr() as usize + STACK_SIZE) & !0xF;
    let mut sp = top;
    sp -= 8 * 7;
    let slots = sp as *mut u64;
    unsafe {
        for k in 0..6 {
            slots.add(k).write(0);
        }
        slots.add(6).write(entry as usize as u64);
    }
    Task {
        id,
        state,
        rsp: AtomicU64::new(sp as u64),
        _stack: stack,
        wake_at: 0,
    }
}

pub fn spawn(entry: fn()) {
    let mut s = SCHED.lock();
    for i in 0..MAX_TASKS {
        if s.tasks[i].is_none() {
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            s.tasks[i] = Some(build_task(entry, id, TaskState::Ready));
            s.count += 1;
            return;
        }
    }
}

fn wake_expired(s: &mut Scheduler, now: u64) {
    for task in s.tasks.iter_mut().flatten() {
        if task.state == TaskState::Blocked && now >= task.wake_at {
            task.state = TaskState::Ready;
        }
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
    let mut s = SCHED.lock();
    wake_expired(&mut s, now);
}

pub fn get_ticks() -> u64 {
    TICKS.load(Ordering::Relaxed)
}

pub fn yield_now() {
    let now = TICKS.load(Ordering::Relaxed);
    let switch = {
        let mut s = SCHED.lock();
        // Будим просроченные задачи (на случай ручного вызова).
        wake_expired(&mut s, now);

        // Сброс флага.
        NEED_RESCHED.store(false, Ordering::Relaxed);

        let start = s.current;
        let mut next = (start + 1) % MAX_TASKS;
        while next != start {
            if matches!(s.tasks[next].as_ref(), Some(t) if t.state == TaskState::Ready) {
                break;
            }
            next = (next + 1) % MAX_TASKS;
        }
        let other_ready = if next != start {
            true
        } else {
            matches!(s.tasks[next].as_ref(), Some(t) if t.state == TaskState::Ready)
        };
        if !other_ready || next == start {
            return;
        }

        if let Some(t) = s.tasks[start].as_mut() {
            if t.state == TaskState::Running {
                t.state = TaskState::Ready;
            }
        }
        if let Some(t) = s.tasks[next].as_mut() {
            t.state = TaskState::Running;
        }

        let old_rsp_ptr = s.tasks[start].as_ref().unwrap().rsp.as_ptr();
        let new_rsp = s.tasks[next].as_ref().unwrap().rsp.load(Ordering::Relaxed);
        s.current = next;
        QUANTUM_LEFT.store(QUANTUM, Ordering::Relaxed);

        (old_rsp_ptr, new_rsp)
    };

    // Блокировка снята: прерывания снова разрешены, таймер может идти.
    sched_switch(switch.0, switch.1);
}

/// Заблокировать текущую задачу на `ticks` тиков PIT.
pub fn sleep(ticks: u64) {
    let wake = TICKS.load(Ordering::Relaxed) + ticks.max(1);
    {
        let mut s = SCHED.lock();
        let current = s.current;
        if let Some(t) = s.tasks[current].as_mut() {
            t.state = TaskState::Blocked;
            t.wake_at = wake;
        }
    }
    loop {
        yield_now();
        let still_blocked = {
            let s = SCHED.lock();
            matches!(
                s.tasks[s.current].as_ref(),
                Some(t) if t.state == TaskState::Blocked
            )
        };
        if !still_blocked {
            return;
        }
        // Других готовых задач нет: ждём тик таймера с разрешёнными прерываниями.
        unsafe {
            asm!("sti; hlt; cli", options(nomem, nostack));
        }
    }
}

pub fn init() {
    let rsp: u64;
    unsafe {
        asm!("mov {}, rsp", out(reg) rsp, options(nomem, nostack));
    }
    let mut s = SCHED.lock();
    s.tasks[0] = Some(Task {
        id: 0,
        state: TaskState::Running,
        rsp: AtomicU64::new(rsp),
        _stack: Vec::new(),
        wake_at: 0,
    });
    s.current = 0;
    s.count = 1;
    QUANTUM_LEFT.store(QUANTUM, Ordering::Relaxed);
}

pub fn task_count() -> usize {
    SCHED.lock().count
}

pub fn current_id() -> u64 {
    let s = SCHED.lock();
    s.tasks[s.current].as_ref().map(|t| t.id).unwrap_or(0)
}
