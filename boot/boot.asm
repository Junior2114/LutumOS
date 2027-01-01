[bits 16]
[org 0x7c00]

; Сколько секторов ядра читать с диска. Задаётся при сборке:
; nasm -f bin -D KERNEL_SECTORS=<n> boot/boot.asm
%ifndef KERNEL_SECTORS
%define KERNEL_SECTORS 1
%endif

KERNEL_OFFSET  equ 0x10000
VBE_INFO_ADDR  equ 0x5000
E820_ADDR      equ 0x6000
VBE_MODE       equ 0x0114
MAX_CHUNK      equ 127       ; максимум секторов за один вызов INT 13h

start:
    cli
    cld
    xor ax, ax
    mov ds, ax
    mov es, ax
    mov ss, ax
    mov bp, 0x9000
    mov sp, bp
    sti

    mov [BOOT_DRIVE], dl

    call load_kernel
    call detect_e820
    call setup_vbe

    in al, 0x92
    or al, 2
    out 0x92, al

    cli
    lgdt [gdt_descriptor]
    mov eax, cr0
    or eax, 0x1
    mov cr0, eax
    jmp CODE_SEG:init_pm

; Загружаем ровно KERNEL_SECTORS секторов с 0x10000.
; Ядро занимает 0x10000 .. 0x100000 (не больше 960 КБ, см. Makefile).
load_kernel:
    mov cx, KERNEL_SECTORS
.read_loop:
    or cx, cx
    jz .done

    ; ax = сколько секторов читаем в этот раз (не больше MAX_CHUNK)
    mov ax, cx
    cmp ax, MAX_CHUNK
    jbe .chunk_size_ok
    mov ax, MAX_CHUNK
.chunk_size_ok:
    push cx
    push ax
    mov [dap_count], ax

    mov ah, 0x42
    mov dl, [BOOT_DRIVE]
    mov si, dap
    int 0x13
    jc disk_error

    pop ax                    ; число прочитанных секторов
    pop cx                    ; осталось всего
    sub cx, ax
    jz .done

    ; Сдвигаем сегмент назначения на ax * 512 / 16 = ax * 32 параграфов
    mov dx, ax
    shl dx, 5
    add [dap_seg], dx
    ; Сдвигаем начальный LBA на ax секторов
    movzx eax, word [dap_count]
    add dword [dap_lba], eax
    adc dword [dap_lba + 4], 0
    jmp .read_loop
.done:
    ret

detect_e820:
    xor ax, ax
    mov es, ax
    mov di, E820_ADDR + 4
    xor ebx, ebx
    xor bp, bp

.e820_loop:
    mov eax, 0xE820
    mov edx, 0x534D4150
    mov ecx, 24
    mov dword [es:di + 20], 1
    int 0x15
    jc .e820_done
    cmp eax, 0x534D4150
    jne .e820_done

    jcxz .skip_entry
    cmp cl, 20
    jbe .valid_entry
    test byte [es:di + 20], 1
    jz .skip_entry

.valid_entry:
    mov eax, [es:di + 8]
    or eax, [es:di + 12]
    jz .skip_entry

    inc bp
    cmp bp, 64
    jae .e820_done
    add di, 24

.skip_entry:
    test ebx, ebx
    jnz .e820_loop

.e820_done:
    mov [E820_ADDR], bp
    mov word [E820_ADDR + 2], 0
    ret

setup_vbe:
    xor ax, ax
    mov es, ax
    mov di, VBE_INFO_ADDR
    mov ax, 0x4F01
    mov cx, VBE_MODE
    int 0x10
    cmp ax, 0x004F
    jne vbe_error

    ; DISPI: 1920x1080x32
    mov dx, 0x01CE
    mov ax, 1
    out dx, ax
    mov dx, 0x01CF
    mov ax, 1920
    out dx, ax

    mov dx, 0x01CE
    mov ax, 2
    out dx, ax
    mov dx, 0x01CF
    mov ax, 1080
    out dx, ax

    mov dx, 0x01CE
    mov ax, 3
    out dx, ax
    mov dx, 0x01CF
    mov ax, 32
    out dx, ax

    mov dx, 0x01CE
    mov ax, 4
    out dx, ax
    mov dx, 0x01CF
    mov ax, 0x0041
    out dx, ax
    ret

vbe_error:
    mov ah, 0x0E
    mov al, 'V'
    int 0x10
    cli
    hlt
    jmp $

disk_error:
    mov ah, 0x0E
    mov al, 'E'
    int 0x10
    cli
    hlt
    jmp $

align 4
dap:
    db 0x10, 0x00
dap_count:
    dw 1
dap_off:
    dw 0x0000
dap_seg:
    dw 0x1000
dap_lba:
    dq 1

BOOT_DRIVE db 0

gdt_start:
    dq 0x0
gdt_code:
    dw 0xffff, 0x0
    db 0x0, 10011010b, 11001111b, 0x0
gdt_data:
    dw 0xffff, 0x0
    db 0x0, 10010010b, 11001111b, 0x0
gdt_end:

gdt_descriptor:
    dw gdt_end - gdt_start - 1
    dd gdt_start

CODE_SEG equ gdt_code - gdt_start
DATA_SEG equ gdt_data - gdt_start

[bits 32]
init_pm:
    mov ax, DATA_SEG
    mov ds, ax
    mov ss, ax
    mov es, ax
    mov fs, ax
    mov gs, ax

    mov ebp, 0x1FF000
    mov esp, ebp

    jmp CODE_SEG:KERNEL_OFFSET

times 510 - ($ - $$) db 0
dw 0xaa55
