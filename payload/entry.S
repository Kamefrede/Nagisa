@ Fixed entry points at the start of the payload, so the patcher's call-site targets never
@ move when the C code changes size. builder/src/eboot.rs lists the same offsets.
    .syntax unified
    .thumb
    .section .text.entry, "ax"
    .global entry_layout_text
entry_layout_text:              @ payload base + 0
    b.w hook_layout_text
    .global entry_plate
entry_plate:                    @ payload base + 4
    b.w hook_plate
    .global entry_substitute
entry_substitute:               @ payload base + 8
    b.w substitute
    .global entry_set_surname
entry_set_surname:              @ payload base + 12
    b.w set_surname
    .global entry_set_given_name
entry_set_given_name:           @ payload base + 16
    b.w set_given_name
    .global entry_get_surname
entry_get_surname:              @ payload base + 20
    b.w get_surname
    .global entry_get_given_name
entry_get_given_name:           @ payload base + 24
    b.w get_given_name
    .global entry_check_name
entry_check_name:               @ payload base + 28
    b.w check_name
    .global entry_name_box
entry_name_box:                 @ payload base + 32
    b.w hook_name_box
    .global entry_set_message
entry_set_message:              @ payload base + 36
    b.w hook_set_message
    .global entry_adv_input
entry_adv_input:                @ payload base + 40
    b.w hook_adv_input
@ The builder writes the Dangopedia data's offset from this word here.
    .global dango_data_offset
    .hidden dango_data_offset
dango_data_offset:              @ payload base + 44
    .word 0
    .global entry_save_date
entry_save_date:                @ payload base + 48
    b.w format_save_date
@ The offset of the payload's own texts from this word, also from the builder.
    .global texts_offset
    .hidden texts_offset
texts_offset:                   @ payload base + 52
    .word 0
@ For split messages, a detour from the start of opcode 14's method and opcode 11's voice check.
@ Then the window's name expansion, which takes the longest messages.
    .global entry_end_message
entry_end_message:              @ payload base + 56
    b.w hook_end_message
    .global entry_voice_idle
entry_voice_idle:               @ payload base + 60
    b.w hook_voice_idle
    .global entry_window_message
entry_window_message:           @ payload base + 64
    b.w expand_window_message
    .global entry_choice_update
entry_choice_update:            @ payload base + 68
    b.w hook_choice_update
    .global entry_buttons_read
entry_buttons_read:             @ payload base + 72
    b.w hook_buttons_read
    .global entry_buttons_write
entry_buttons_write:            @ payload base + 76
    b.w hook_buttons_write

@ The detoured method without its detour: runs the first instruction the detour replaced, then
@ the rest of the method.
    .global end_message_original
    .type end_message_original, %function
end_message_original:
    push.w {r4, r5, r6, r7, r8, r9, sl, lr}
    b.w end_message_body
