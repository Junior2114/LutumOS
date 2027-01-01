//! Аллокатор кучи ядра (связный список свободных блоков).

use crate::pmm::{self, PAGE_SIZE};
use crate::sync::IrqMutex;
use core::alloc::{GlobalAlloc, Layout};
use core::ptr::{self, NonNull};

const INITIAL_HEAP_PAGES: usize = 64; // Начальный размер кучи: 256 КБ

#[repr(C)]
struct FreeBlock {
    size: usize,
    next: Option<NonNull<FreeBlock>>,
}

struct LinkedListAllocator {
    head: Option<NonNull<FreeBlock>>,
    total_bytes: usize,
    allocated_bytes: usize,
}

unsafe impl Send for LinkedListAllocator {}

impl LinkedListAllocator {
    const fn new() -> Self {
        Self {
            head: None,
            total_bytes: 0,
            allocated_bytes: 0,
        }
    }

    unsafe fn add_region(&mut self, addr: usize, size: usize) {
        if size < core::mem::size_of::<FreeBlock>() {
            return;
        }
        let block = addr as *mut FreeBlock;
        (*block).size = size;
        (*block).next = None;
        self.insert_free_block(NonNull::new_unchecked(block));
        self.total_bytes += size;
    }

    /// Вставляет свободный блок в отсортированный по адресам список и объединяет смежные блоки
    unsafe fn insert_free_block(&mut self, block: NonNull<FreeBlock>) {
        let block_addr = block.as_ptr() as usize;
        let mut prev: Option<NonNull<FreeBlock>> = None;
        let mut curr = self.head;

        while let Some(c) = curr {
            if (c.as_ptr() as usize) > block_addr {
                break;
            }
            prev = curr;
            curr = (*c.as_ptr()).next;
        }

        // Пробуем объединить со следующим блоком
        if let Some(next_blk) = curr {
            let next_addr = next_blk.as_ptr() as usize;
            if block_addr + (*block.as_ptr()).size == next_addr {
                (*block.as_ptr()).size += (*next_blk.as_ptr()).size;
                (*block.as_ptr()).next = (*next_blk.as_ptr()).next;
            } else {
                (*block.as_ptr()).next = Some(next_blk);
            }
        } else {
            (*block.as_ptr()).next = None;
        }

        // Пробуем объединить с предыдущим блоком
        if let Some(prev_blk) = prev {
            let prev_addr = prev_blk.as_ptr() as usize;
            if prev_addr + (*prev_blk.as_ptr()).size == block_addr {
                (*prev_blk.as_ptr()).size += (*block.as_ptr()).size;
                (*prev_blk.as_ptr()).next = (*block.as_ptr()).next;
            } else {
                (*prev_blk.as_ptr()).next = Some(block);
            }
        } else {
            self.head = Some(block);
        }
    }

    /// Размер блока после выравнивания до границы FreeBlock (8 байт).
    #[inline]
    fn aligned_size(size: usize) -> usize {
        let min_size = core::mem::size_of::<FreeBlock>();
        (size.max(min_size) + (min_size - 1)) & !(min_size - 1)
    }

    unsafe fn allocate(&mut self, layout: Layout) -> *mut u8 {
        let min_size = core::mem::size_of::<FreeBlock>();
        let align = layout.align().max(core::mem::align_of::<FreeBlock>());
        let req_size = Self::aligned_size(layout.size());

        let mut prev: Option<NonNull<FreeBlock>> = None;
        let mut curr = self.head;

        while let Some(blk) = curr {
            let blk_addr = blk.as_ptr() as usize;
            let blk_size = (*blk.as_ptr()).size;

            let aligned_addr = (blk_addr + align - 1) & !(align - 1);
            let front_padding = aligned_addr - blk_addr;

            // Если перед выровненным адресом есть отступ, он должен вмещать заголовок FreeBlock
            let effective_front = if front_padding > 0 && front_padding < min_size {
                let next_aligned = (blk_addr + min_size + align - 1) & !(align - 1);
                next_aligned - blk_addr
            } else {
                front_padding
            };

            let total_needed = effective_front + req_size;

            if blk_size >= total_needed {
                let next_blk = (*blk.as_ptr()).next;

                // Отсоединяем текущий блок из списка
                if let Some(p) = prev {
                    (*p.as_ptr()).next = next_blk;
                } else {
                    self.head = next_blk;
                }

                // Возвращаем передний отступ в список свободных блоков, если он есть
                if effective_front >= min_size {
                    let front_blk = blk_addr as *mut FreeBlock;
                    (*front_blk).size = effective_front;
                    (*front_blk).next = None;
                    self.insert_free_block(NonNull::new_unchecked(front_blk));
                }

                // Всегда отделяем остаток в конце блока. Благодаря выравниванию
                // размера до 8 байт остаток тоже кратен 8, поэтому он либо 0,
                // либо вмещает заголовок FreeBlock. Так размер при освобождении
                // всегда совпадает с размером при выделении.
                let alloc_addr = blk_addr + effective_front;
                let remaining = blk_size - total_needed;
                if remaining >= min_size {
                    let tail_blk = (alloc_addr + req_size) as *mut FreeBlock;
                    (*tail_blk).size = remaining;
                    (*tail_blk).next = None;
                    self.insert_free_block(NonNull::new_unchecked(tail_blk));
                }
                self.allocated_bytes += req_size;

                return alloc_addr as *mut u8;
            }

            prev = curr;
            curr = (*blk.as_ptr()).next;
        }

        ptr::null_mut()
    }

    unsafe fn deallocate(&mut self, ptr: *mut u8, layout: Layout) {
        let size = Self::aligned_size(layout.size());
        let block = ptr as *mut FreeBlock;
        (*block).size = size;
        (*block).next = None;
        self.allocated_bytes = self.allocated_bytes.saturating_sub(size);
        self.insert_free_block(NonNull::new_unchecked(block));
    }
}

pub struct KernelAllocator {
    inner: IrqMutex<LinkedListAllocator>,
}

impl KernelAllocator {
    pub const fn new() -> Self {
        Self {
            inner: IrqMutex::new(LinkedListAllocator::new()),
        }
    }

    pub fn init(&self) {
        if let Some(phys_addr) = pmm::alloc_contiguous_frames(INITIAL_HEAP_PAGES) {
            let mut alloc = self.inner.lock();
            unsafe {
                alloc.add_region(phys_addr as usize, INITIAL_HEAP_PAGES * PAGE_SIZE as usize);
            }
        }
    }

    pub fn stats_bytes(&self) -> (usize, usize, usize) {
        let alloc = self.inner.lock();
        let total = alloc.total_bytes;
        let used = alloc.allocated_bytes;
        let free = total.saturating_sub(used);
        (total, used, free)
    }
}

impl Default for KernelAllocator {
    fn default() -> Self {
        Self::new()
    }
}

unsafe impl GlobalAlloc for KernelAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let mut alloc = self.inner.lock();
        let ptr = alloc.allocate(layout);
        if !ptr.is_null() {
            return ptr;
        }

        // Если места в куче не хватило — расширяем кучу новыми страницами из PMM
        let needed_bytes = layout.size().max(layout.align()) + 64;
        let pages = needed_bytes.div_ceil(PAGE_SIZE as usize).max(16);
        drop(alloc);

        if let Some(new_region) = pmm::alloc_contiguous_frames(pages) {
            let mut alloc = self.inner.lock();
            alloc.add_region(new_region as usize, pages * PAGE_SIZE as usize);
            return alloc.allocate(layout);
        }

        ptr::null_mut()
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if ptr.is_null() {
            return;
        }
        let mut alloc = self.inner.lock();
        alloc.deallocate(ptr, layout);
    }
}

#[global_allocator]
pub static ALLOCATOR: KernelAllocator = KernelAllocator::new();
