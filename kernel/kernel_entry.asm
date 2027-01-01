[bits 32]
[extern kmain]
[extern __bss_start]
[extern __bss_end]

section .text
global _start
_start:
    cli

    ; 1. Включаем SSE
    mov eax, cr0
    and ax, 0xFFFB
    or ax, 0x2
    mov cr0, eax

    mov eax, cr4
    or ax, 3 << 9
    mov cr4, eax

    ; 2. Очищаем область таблиц страниц (0x1F0000 - 0x1F5FFF: PML4 + PDPT + 4xPD)
    ; Таблицы лежат в самом конце зарезервированных нижних 2 МБ, поэтому
    ; ядро и BSS могут расти до 0x1F0000 без перекрытия.
    mov edi, 0x1F0000
    mov cr3, edi
    xor eax, eax
    mov ecx, 6144           ; 6 страниц по 4 КБ (6144 * 4 = 24576 байт)
    rep stosd

    ; 3. Заполняем PML4[0] -> PDPT (0x1F1000)
    mov edi, 0x1F0000
    mov dword [edi], 0x1F1003

    ; 4. Заполняем PDPT[0..3] -> 4 таблицы PD (0x1F2000..0x1F5000) для покрытия 4 ГБ
    mov edi, 0x1F1000
    mov dword [edi + 0],  0x1F2003   ; 0..1 ГБ
    mov dword [edi + 8],  0x1F3003   ; 1..2 ГБ
    mov dword [edi + 16], 0x1F4003   ; 2..3 ГБ
    mov dword [edi + 24], 0x1F5003   ; 3..4 ГБ (включая LFB 0xFD000000)

    ; 5. Заполняем все 2048 записей PD (2048 * 2 МБ = 4 ГБ Identity Mapping)
    mov edi, 0x1F2000
    mov eax, 0x00000083
    mov ecx, 2048
.map_pd:
    mov dword [edi], eax
    add eax, 0x200000
    add edi, 8
    loop .map_pd

    ; 6. Включаем PAE (bit 5 в CR4)
    mov eax, cr4
    or eax, 1 << 5
    mov cr4, eax

    ; 7. Включаем Long Mode (bit 8 LME) и запрет исполнения для NX-страниц (bit 11 NXE)
    ;    в MSR 0xC0000080 (EFER)
    mov ecx, 0xC0000080
    rdmsr
    or eax, (1 << 8) | (1 << 11)
    wrmsr

    ; 8. Включаем Paging (bit 31 в CR0)
    mov eax, cr0
    or eax, 1 << 31
    mov cr0, eax

    ; 9. Загружаем 64-битный GDT и переходим в Long Mode
    mov eax, gdt64_descriptor
    lgdt [eax]
    jmp CODE64_SEG:init_lm

align 8
gdt64_start:
    dq 0x0
gdt64_code:
    dw 0x0
    dw 0x0
    db 0x0
    db 10011010b
    db 00100000b
    db 0x0
gdt64_data:
    dw 0x0
    dw 0x0
    db 0x0
    db 10010010b
    db 0x0
    db 0x0
gdt64_end:

gdt64_descriptor:
    dw gdt64_end - gdt64_start - 1
    dd gdt64_start

CODE64_SEG equ gdt64_code - gdt64_start
DATA64_SEG equ gdt64_data - gdt64_start

[bits 64]
init_lm:
    mov ax, DATA64_SEG
    mov ds, ax
    mov es, ax
    mov fs, ax
    mov gs, ax
    mov ss, ax

    ; DF должен быть 0: иначе rep stosb пойдёт назад и не обнулит BSS.
    cld
    mov rdi, __bss_start
    mov rcx, __bss_end
    sub rcx, rdi
    xor eax, eax
    rep stosb

    mov rsp, 0x1FF000
    and rsp, -16

    cld
    call kmain

.halt:
    hlt
    jmp .halt
