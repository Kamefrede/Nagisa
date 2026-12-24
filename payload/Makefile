# Builds payload.bin, the C code the patcher appends to the eboot's text segment.
# The blob is committed, so players never need VitaSDK. After editing a source, run
# `make -C payload` and commit payload.bin. The builder's payload test rebuilds it when
# VITASDK is set and fails if the committed blob is stale.

VITASDK ?= /usr/local/vitasdk
PREFIX := $(VITASDK)/bin/arm-vita-eabi-
OUT ?= .
# The retail text end, 0x810c6ff4, rounded up to 16. builder/src/eboot.rs asserts the same.
PAYLOAD_BASE := 0x810c7000

CFLAGS := -std=c11 -Os -mthumb -march=armv7-a -mfpu=neon -mfloat-abi=hard -fPIC \
	-ffreestanding -fno-builtin -fno-tree-loop-distribute-patterns -ffunction-sections \
	-fno-asynchronous-unwind-tables -fno-stack-protector -Wall -Wextra -Werror

OBJS := $(OUT)/entry.o $(OUT)/engine.o $(OUT)/wrap.o $(OUT)/names.o $(OUT)/dango.o $(OUT)/page.o $(OUT)/config.o $(OUT)/date.o $(OUT)/split.o $(OUT)/choice.o $(OUT)/texts.o

$(OUT)/payload.bin: $(OUT)/payload.elf
	$(PREFIX)objcopy -O binary -j .text $< $@

$(OUT)/payload.elf: $(OBJS) payload.ld
	$(PREFIX)ld -nostdlib --no-undefined --defsym=PAYLOAD_BASE=$(PAYLOAD_BASE) -T payload.ld $(OBJS) -o $@

$(OUT)/%.o: %.c payload.h dango.h
	@mkdir -p $(OUT)
	$(PREFIX)gcc $(CFLAGS) -c $< -o $@

$(OUT)/%.o: %.S
	@mkdir -p $(OUT)
	$(PREFIX)gcc -c $< -o $@

clean:
	rm -f $(OUT)/*.o $(OUT)/payload.elf

.PHONY: clean
