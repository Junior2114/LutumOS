ENTRY(_start)

SECTIONS {
    /* Должен совпадать с USER_BASE в kernel/rust/src/user.rs */
    . = 0x40000000;

    .text : {
        *(.text.start)
        *(.text .text.*)
    }

    .rodata ALIGN(16) : {
        *(.rodata .rodata.*)
    }

    .data ALIGN(16) : {
        *(.data .data.*)
    }

    /DISCARD/ : {
        *(.eh_frame*)
        *(.comment*)
        *(.note*)
        *(.bss .bss.*)
        *(COMMON)
    }
}
