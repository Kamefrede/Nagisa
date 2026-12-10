ENTRY(hook_layout_text)
SECTIONS
{
  . = HOOK_BASE;
  .text : { *(.text.hook_layout_text) *(.text*) *(.rodata*) }
  /DISCARD/ : { *(.ARM.exidx*) *(.ARM.attributes) *(.comment) *(.data*) *(.bss*) }
}
