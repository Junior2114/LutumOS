ENTRY(_start)

SECTIONS {
    . = 0x10000;

    .text ALIGN(16) : {
        build/kernel_entry.o(.text*)
        *(.text .text.*)
    }

    .got ALIGN(16) : {
        *(.got .got.*)
    }

    .got.plt ALIGN(16) : {
        *(.got.plt .got.plt.*)
    }

    .rodata ALIGN(16) : {
        *(.rodata .rodata.*)
    }

    .data ALIGN(16) : {
        *(.data .data.*)
    }

    .bss ALIGN(16) : {
        __bss_start = .;
        *(COMMON)
        *(.bss .bss.*)
        __bss_end = .;
    }

    /DISCARD/ : {
        *(.eh_frame*)
        *(.comment*)
        *(.note*)
    }

    /* Таблицы страниц загрузчика и стек лежат на 0x1F0000..0x1FFFFF.
       Ядро вместе с BSS не должно до них дотянуться. */
    ASSERT(__bss_end <= 0x1F0000, "Kernel with BSS overlaps boot page tables at 0x1F0000")
    ASSERT(ADDR(.text) == 0x10000, "Kernel must start at 0x10000")
}
