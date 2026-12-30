NVME_DISK = build/nvme512.img
DATA_DISK = build/disk.img
ASM = nasm
LD = ld
OBJCOPY = objcopy
CARGO = cargo
QEMU = qemu-system-x86_64

BUILD_DIR = build
LDFLAGS = -m elf_x86_64 -no-pie --no-warn-rwx-segments -T linker.ld

IMAGE = $(BUILD_DIR)/os-image.bin
LOG = $(BUILD_DIR)/qemu.log

# Загрузчик грузит ядро с 0x10000 в реальном режиме. Область 0xA0000 — это
# VGA/BIOS, а не RAM. Поэтому ядро не должно заходить дальше 0x9F000.
KERNEL_MAX_SIZE = 585728

ASM_SRCS = $(wildcard kernel/*.asm)
OBJS     = $(patsubst kernel/%.asm,$(BUILD_DIR)/%.o,$(ASM_SRCS))
RUST_LIB = kernel/rust/target/x86_64-unknown-none/release/liblutum_kernel.a
USER_BIN = user/build/user.bin

all: $(IMAGE)

$(BUILD_DIR):
	mkdir -p $(BUILD_DIR)

$(BUILD_DIR)/%.o: kernel/%.asm | $(BUILD_DIR)
	$(ASM) -f elf64 $< -o $@

# Пользовательская программа для ring 3 встраивается в ядро через include_bytes!
$(USER_BIN): $(wildcard user/src/*.rs) user/Cargo.toml user/.cargo/config.toml user/linker.ld
	mkdir -p user/build
	cd user && $(CARGO) build --release --target x86_64-unknown-none
	$(OBJCOPY) -O binary user/target/x86_64-unknown-none/release/user $@

$(RUST_LIB): $(wildcard kernel/rust/src/*.rs) $(wildcard kernel/rust/src/*/*.rs) kernel/rust/Cargo.toml kernel/rust/.cargo/config.toml $(USER_BIN)
	touch kernel/rust/src/user.rs
	cd kernel/rust && $(CARGO) build --release --target x86_64-unknown-none

$(BUILD_DIR)/kernel.elf: $(OBJS) $(RUST_LIB) linker.ld | $(BUILD_DIR)
	$(LD) $(LDFLAGS) $(OBJS) $(RUST_LIB) -o $@

$(BUILD_DIR)/kernel.bin: $(BUILD_DIR)/kernel.elf
	$(OBJCOPY) -O binary $< $@
	@size=$$(stat -c%s $@); \
	if [ $$size -gt $(KERNEL_MAX_SIZE) ]; then \
		echo "ОШИБКА: kernel.bin = $$size байт, максимум $(KERNEL_MAX_SIZE) (572 КБ)."; \
		echo "Ядро загружается в 0x10000..0x9F000: дальше начинается VGA/BIOS."; \
		rm -f $@; exit 1; \
	fi

# Число секторов ядра передаётся загрузчику при сборке.
$(BUILD_DIR)/boot.bin: boot/boot.asm $(BUILD_DIR)/kernel.bin | $(BUILD_DIR)
	@sectors=$$(( ($$(stat -c%s $(BUILD_DIR)/kernel.bin) + 511) / 512 )); \
	$(ASM) -f bin -D KERNEL_SECTORS=$$sectors $< -o $@

$(IMAGE): $(BUILD_DIR)/boot.bin $(BUILD_DIR)/kernel.bin
	cat $(BUILD_DIR)/boot.bin $(BUILD_DIR)/kernel.bin > $@
	@sectors=$$(( ($$(stat -c%s $(BUILD_DIR)/kernel.bin) + 511) / 512 )); \
	truncate -s $$(( 512 + sectors * 512 )) $@

$(DATA_DISK):
	mkdir -p build
	dd if=/dev/zero of=$(DATA_DISK) bs=1M count=64 status=none

$(NVME_DISK):
	mkdir -p build
	truncate -s 512G $(NVME_DISK)

run: $(IMAGE) $(DATA_DISK) $(NVME_DISK)
	$(QEMU) -drive format=raw,file=$(IMAGE),index=0,media=disk -drive format=raw,file=$(DATA_DISK),index=1,media=disk -drive format=raw,file=$(NVME_DISK),if=none,id=nvme0 -device nvme,serial=LUTUMNVME512,drive=nvme0

debug: $(IMAGE)
	rm -f $(LOG)
	$(QEMU) -drive format=raw,file=$(IMAGE),index=0,media=disk -drive format=raw,file=$(DATA_DISK),index=1,media=disk -drive format=raw,file=$(NVME_DISK),if=none,id=nvme0 -device nvme,serial=LUTUMNVME512,drive=nvme0 -d int,cpu_reset -D $(LOG) -no-reboot -no-shutdown || true
	@echo "=== Начало лога QEMU ==="
	@head -n 30 $(LOG)
	@echo "=== Конец лога QEMU ==="
	@tail -n 30 $(LOG)

clean:
	rm -rf $(BUILD_DIR)
	cd kernel/rust && $(CARGO) clean
	cd user && $(CARGO) clean
	rm -rf user/build

.PHONY: all run debug clean run-real-disk

# Реальный диск подключается только по явному пути и только для чтения.
# Пример: make run-real-disk DEV=/dev/nvme0n1
run-real-disk: $(IMAGE) $(DATA_DISK)
	@if [ -z "$(DEV)" ]; then \
		echo "Укажите диск явно: make run-real-disk DEV=/dev/sdX"; \
		echo "Диск подключается в QEMU только для чтения (readonly=on)."; \
		exit 1; \
	fi
	@if [ ! -b "$(DEV)" ]; then \
		echo "ОШИБКА: $(DEV) не является блочным устройством."; exit 1; \
	fi
	@type=$$(lsblk -dno TYPE "$(DEV)" 2>/dev/null | tr -d ' '); \
	if [ "$$type" != "disk" ]; then \
		echo "ОШИБКА: $(DEV) не целый диск (тип: '$$type'). Укажите /dev/sdX или /dev/nvme0n1."; \
		exit 1; \
	fi
	@root_src=$$(findmnt -n -o SOURCE / 2>/dev/null); \
	root_disk=$$(lsblk -no PKNAME "$$root_src" 2>/dev/null | head -n1); \
	dev_name=$$(basename "$$(readlink -f "$(DEV)")"); \
	if [ -n "$$root_disk" ] && [ "$$dev_name" = "$$root_disk" ]; then \
		echo "ОТКАЗ: $(DEV) — диск, на котором установлена система ($$root_disk)."; \
		exit 1; \
	fi
	@echo "Диск $(DEV) будет подключён в QEMU ТОЛЬКО ДЛЯ ЧТЕНИЯ."
	@printf "Введите yes для продолжения: "; read ans; [ "$$ans" = "yes" ] || { echo "Отменено."; exit 1; }
	sudo $(QEMU) -m 256M -vga std \
		-drive format=raw,file=$(IMAGE),index=0,media=disk \
		-drive format=raw,file=$(DATA_DISK),index=1,media=disk \
		-drive format=raw,file=$(DEV),if=none,id=realssd,readonly=on \
		-device nvme,serial=REALSSD512,drive=realssd
