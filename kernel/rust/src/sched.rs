//! Вытесняющий планировщик (round-robin с приоритетами) для ядра.
//!
//! - `tick()` вызывается из обработчика IRQ0 (PIT, 100 Гц). Считает тики
//!   текущей задачи, будит просроченные задачи и по истечении кванта ставит
//!   флаг `NEED_RESCHED`.
//! - `preempt()` вызывается из IRQ0 сразу после EOI: если флаг установлен,
//!   переключает контекст принудительно, не дожидаясь `yield`.
//! - `yield_now()` добровольно уступает процессор следующей готовой задаче.
//! - `sleep(ticks)` блокирует текущую задачу на указанное число тиков.
//! - `exit_current()` и `kill(id)` завершают задачу; её стек освобождается
//!   при следующем планировании.
//!
//! Выбор задачи: сначала среди задач с самым высоким приоритетом
//! (`Priority::High`, затем `Normal`, затем `Idle`), внутри приоритета —
//! по кругу. Квант растёт с приоритетом: 5, 10, 20 тиков.
//!
//! Состояние защищено `IrqMutex`. Во время самого переключения стека
//! прерывания выключены, поэтому вложенный `tick`/`preempt` невозможен;
//! исходная маска IF восстанавливается после возврата в задачу.

use crate::sync::IrqMutex;
use alloc::vec::Vec;
use core::arch::{asm, global_asm};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

global_asm!(
    r#"
    .global sched_task_trampoline
sched_task_trampoline:
    sti
    call r12
    call sched_task_finished
"#
);

unsafe extern "C" {
    fn sched_task_trampoline();
}

/// Вызывается, если функция задачи вернулась без явного завершения.
#[no_mangle]
extern "C" fn sched_task_finished() -> ! {
    exit_current();
    loop {
        unsafe {
            asm!("cli; hlt", options(nomem, nostack));
        }
    }
}

const STACK_SIZE: usize = 16 * 1024;
const MAX_TASKS: usize = 16;
const BASE_QUANTUM: u64 = 5; // тиков PIT для приоритета Normal

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TaskState {
    Ready,
    Running,
    Blocked,
    Dead,
}

impl TaskState {
    pub fn label(self) -> &'static str {
        match self {
            TaskState::Ready => "Ready",
            TaskState::Running => "Running",
            TaskState::Blocked => "Blocked",
            TaskState::Dead => "Dead",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    Idle = 0,
    Normal = 1,
    High = 2,
}

impl Priority {
    /// Длина кванта в тиках PIT.
    fn slice(self) -> u64 {
        BASE_QUANTUM << (self as u64)
    }

    pub fn label(self) -> &'static str {
        match self {
            Priority::Idle => "Idle",
            Priority::Normal => "Normal",
            Priority::High => "High",
        }
    }
}

/// Снимок задачи для команды `ps` и монитора ресурсов.
#[derive(Clone, Copy)]
pub struct TaskInfo {
    pub id: u64,
    pub name: &'static str,
    pub state: TaskState,
    pub priority: Priority,
    pub ticks: u64,
    pub current: bool,
}

pub struct Task {
    pub id: u64,
    pub state: TaskState,
    name: &'static str,
    priority: Priority,
    rsp: AtomicU64,
    _stack: Vec<u8>,
    wake_at: u64, // тик, на котором задача проснётся (для Blocked)
    ticks_used: u64,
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
static QUANTUM_LEFT: AtomicU64 = AtomicU64::new(BASE_QUANTUM);
static NEED_RESCHED: AtomicBool = AtomicBool::new(false);
static TICKS: AtomicU64 = AtomicU64::new(0);
static CONTEXT_SWITCHES: AtomicU64 = AtomicU64::new(0);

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

/// Сохраняет RFLAGS и выключает прерывания.
#[inline]
fn irq_save_disable() -> u64 {
    let flags: u64;
    unsafe {
        asm!("pushfq; pop {}", out(reg) flags, options(nomem));
        asm!("cli", options(nomem, nostack));
    }
    flags
}

/// Восстанавливает прерывания, если они были включены до `irq_save_disable`.
#[inline]
fn irq_restore(flags: u64) {
    if flags & (1 << 9) != 0 {
        unsafe {
            asm!("sti", options(nomem, nostack));
        }
    }
}

fn build_task(
    entry: fn(),
    id: u64,
    name: &'static str,
    priority: Priority,
    state: TaskState,
) -> Task {
    let mut stack = alloc::vec![0u8; STACK_SIZE];
    let top = (stack.as_mut_ptr() as usize + STACK_SIZE) & !0xF;
    let mut sp = top;
    sp -= 8 * 7;
    let slots = sp as *mut u64;
    unsafe {
        for k in 0..6 {
            slots.add(k).write(0);
        }
        // r12 передаёт точку входа в трамплин: трамплин включает прерывания
        // и вызывает задачу с правильно выровненным стеком.
        slots.add(3).write(entry as usize as u64);
        slots
            .add(6)
            .write(sched_task_trampoline as *const () as usize as u64);
    }
    Task {
        id,
        state,
        name,
        priority,
        rsp: AtomicU64::new(sp as u64),
        _stack: stack,
        wake_at: 0,
        ticks_used: 0,
    }
}

/// Освобождает завершённые задачи, кроме текущей (её стек ещё в работе).
fn reap_dead(s: &mut Scheduler) {
    for i in 0..MAX_TASKS {
        if i == s.current {
            continue;
        }
        let dead = matches!(s.tasks[i].as_ref(), Some(t) if t.state == TaskState::Dead);
        if dead {
            s.tasks[i] = None;
            s.count = s.count.saturating_sub(1);
        }
    }
}

pub fn spawn(entry: fn()) {
    spawn_named("task", Priority::Normal, entry);
}

/// Добавляет задачу с именем и приоритетом. Возвращает id или 0, если мест нет.
pub fn spawn_named(name: &'static str, priority: Priority, entry: fn()) -> u64 {
    let mut s = SCHED.lock();
    reap_dead(&mut s);
    for i in 0..MAX_TASKS {
        if s.tasks[i].is_none() {
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            s.tasks[i] = Some(build_task(entry, id, name, priority, TaskState::Ready));
            s.count += 1;
            return id;
        }
    }
    0
}

fn wake_expired(s: &mut Scheduler, now: u64) -> bool {
    let mut woke = false;
    for task in s.tasks.iter_mut().flatten() {
        if task.state == TaskState::Blocked && now >= task.wake_at {
            task.state = TaskState::Ready;
            task.wake_at = 0;
            woke = true;
        }
    }
    woke
}

/// Выбирает следующую задачу: самый высокий приоритет, внутри приоритета —
/// по кругу от текущей. Текущая задача участвует, если она Running.
fn pick_next(s: &Scheduler) -> Option<usize> {
    let mut best: Option<usize> = None;
    for step in 1..=MAX_TASKS {
        let i = (s.current + step) % MAX_TASKS;
        let Some(task) = s.tasks[i].as_ref() else {
            continue;
        };
        let eligible =
            task.state == TaskState::Ready || (i == s.current && task.state == TaskState::Running);
        if !eligible {
            continue;
        }
        match best {
            None => best = Some(i),
            Some(b) => {
                let best_prio = s.tasks[b]
                    .as_ref()
                    .map(|t| t.priority)
                    .unwrap_or(Priority::Idle);
                if task.priority > best_prio {
                    best = Some(i);
                }
            }
        }
    }
    best
}

/// Готовит переключение: меняет состояния и возвращает (адрес RSP старой
/// задачи, RSP новой). `None`, если переключаться не нужно.
fn switch_locked(s: &mut Scheduler) -> Option<(*mut u64, u64)> {
    let next = pick_next(s)?;
    let cur = s.current;
    if next == cur {
        return None;
    }

    if let Some(t) = s.tasks[cur].as_mut() {
        if t.state == TaskState::Running {
            t.state = TaskState::Ready;
        }
    }
    let next_slice = {
        let t = s.tasks[next].as_mut()?;
        t.state = TaskState::Running;
        t.priority.slice()
    };

    let old_rsp_ptr = s.tasks[cur].as_ref()?.rsp.as_ptr();
    let new_rsp = s.tasks[next].as_ref()?.rsp.load(Ordering::Relaxed);
    s.current = next;
    QUANTUM_LEFT.store(next_slice, Ordering::Relaxed);
    Some((old_rsp_ptr, new_rsp))
}

/// Вызывается из обработчика IRQ0 (PIT, 100 Гц).
pub fn tick() {
    TICKS.fetch_add(1, Ordering::Relaxed);
    let now = TICKS.load(Ordering::Relaxed);

    let mut s = SCHED.lock();
    let cur = s.current;
    if let Some(t) = s.tasks[cur].as_mut() {
        t.ticks_used += 1;
    }
    let woke = wake_expired(&mut s, now);

    let left = QUANTUM_LEFT.load(Ordering::Relaxed);
    if left <= 1 {
        let slice = s.tasks[cur]
            .as_ref()
            .map(|t| t.priority.slice())
            .unwrap_or(BASE_QUANTUM);
        QUANTUM_LEFT.store(slice, Ordering::Relaxed);
        NEED_RESCHED.store(true, Ordering::Relaxed);
    } else {
        QUANTUM_LEFT.store(left - 1, Ordering::Relaxed);
    }
    if woke {
        NEED_RESCHED.store(true, Ordering::Relaxed);
    }
}

/// Принудительное вытеснение по таймеру. Вызывается из IRQ0 после EOI,
/// поэтому прерывания уже выключены и после переключения не включаются:
/// маску IF восстановит `iretq` прерванной задачи.
pub fn preempt() {
    if !NEED_RESCHED.swap(false, Ordering::Relaxed) {
        return;
    }
    let switch = {
        let mut s = SCHED.lock();
        switch_locked(&mut s)
    };
    if let Some((old, new)) = switch {
        CONTEXT_SWITCHES.fetch_add(1, Ordering::Relaxed);
        sched_switch(old, new);
    }
}

pub fn get_ticks() -> u64 {
    TICKS.load(Ordering::Relaxed)
}

pub fn switches() -> u64 {
    CONTEXT_SWITCHES.load(Ordering::Relaxed)
}

pub fn yield_now() {
    // Прерывания выключаются на всё время выбора и переключения задачи,
    // чтобы таймер не мог вложенно вызвать preempt до сохранения RSP.
    let flags = irq_save_disable();
    let switch = {
        let mut s = SCHED.lock();
        reap_dead(&mut s);
        NEED_RESCHED.store(false, Ordering::Relaxed);
        switch_locked(&mut s)
    };
    if let Some((old, new)) = switch {
        CONTEXT_SWITCHES.fetch_add(1, Ordering::Relaxed);
        sched_switch(old, new);
    }
    irq_restore(flags);
}

/// Завершить текущую задачу. Главная задача ядра (id 0) не завершается.
pub fn exit_current() {
    let should_yield = {
        let mut s = SCHED.lock();
        let cur = s.current;
        match s.tasks[cur].as_mut() {
            Some(t) if t.id != 0 => {
                t.state = TaskState::Dead;
                t.wake_at = 0;
                true
            }
            _ => false,
        }
    };
    if should_yield {
        yield_now();
    }
}

/// Завершить задачу по id. Возвращает false, если задачи нет или это id 0.
pub fn kill(id: u64) -> bool {
    if id == 0 {
        return false;
    }
    let (found, is_current) = {
        let mut s = SCHED.lock();
        let cur = s.current;
        let mut found = false;
        let mut is_current = false;
        for i in 0..MAX_TASKS {
            let matches =
                matches!(s.tasks[i].as_ref(), Some(t) if t.id == id && t.state != TaskState::Dead);
            if matches {
                if let Some(t) = s.tasks[i].as_mut() {
                    t.state = TaskState::Dead;
                    t.wake_at = 0;
                }
                found = true;
                is_current = i == cur;
                break;
            }
        }
        (found, is_current)
    };
    if found && is_current {
        yield_now();
    }
    found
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
        name: "kernel",
        priority: Priority::Normal,
        rsp: AtomicU64::new(rsp),
        _stack: Vec::new(),
        wake_at: 0,
        ticks_used: 0,
    });
    s.current = 0;
    s.count = 1;
    QUANTUM_LEFT.store(Priority::Normal.slice(), Ordering::Relaxed);
}

/// Число живых задач (не Dead).
pub fn task_count() -> usize {
    let s = SCHED.lock();
    s.tasks
        .iter()
        .flatten()
        .filter(|t| t.state != TaskState::Dead)
        .count()
}

pub fn current_id() -> u64 {
    let s = SCHED.lock();
    s.tasks[s.current].as_ref().map(|t| t.id).unwrap_or(0)
}

/// Снимок всех слотов задач для `ps` и монитора ресурсов.
pub fn snapshot() -> Vec<TaskInfo> {
    let s = SCHED.lock();
    let mut out = Vec::new();
    for (idx, slot) in s.tasks.iter().enumerate() {
        if let Some(t) = slot {
            out.push(TaskInfo {
                id: t.id,
                name: t.name,
                state: t.state,
                priority: t.priority,
                ticks: t.ticks_used,
                current: idx == s.current,
            });
        }
    }
    out
}
