ENTRY(entry_layout_text)
SECTIONS
{
  . = PAYLOAD_BASE;
  .text : { KEEP(*(.text.entry)) *(.text*) *(.rodata*) }
  .writable : { *(.data*) *(.bss*) *(COMMON) *(.got*) }
  ASSERT(SIZEOF(.writable) == 0, "the payload lives in read-only text: no writable globals")
  /DISCARD/ : { *(.ARM.exidx*) *(.ARM.attributes) *(.comment) *(.note*) }
}
