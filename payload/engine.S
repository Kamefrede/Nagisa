@ Engine functions and data the payload uses, at their addresses in the retail eboot's text
@ segment.
    .syntax unified
    .thumb
    .global layout_text
    .type layout_text, %function
    .thumb_set layout_text, 0x8103a25a
    .global set_speaker
    .type set_speaker, %function
    .thumb_set set_speaker, 0x81006074
    .global text_sprite
    .type text_sprite, %function
    .thumb_set text_sprite, 0x8104e0f8
@ The name variables: (bank, index) to the int at index of the bank's array at +0x1c.
    .global name_variable
    .type name_variable, %function
    .thumb_set name_variable, 0x81021dd4
@ The script variables: the same for the array at +0x14.
    .global script_variable
    .type script_variable, %function
    .thumb_set script_variable, 0x81021d9e
@ The message window's set-text routine, which lays a message out into a slot's text sprite.
    .global window_set_text
    .type window_set_text, %function
    .thumb_set window_set_text, 0x81005ec0
@ The read-flag test (context, read flag). Its setter, 0x81023f4c, runs when a message is left.
    .global is_read
    .type is_read, %function
    .thumb_set is_read, 0x81023f76
@ The window's speaker setter (window, index, name, flag), its vtable +96.
    .global window_set_speaker
    .type window_set_speaker, %function
    .thumb_set window_set_speaker, 0x8105d018
@ Reveals a window slot's glyphs (window, slot, count, last, fade). Glyphs below count show, and
@ last + 1 becomes the text sprite's glyph limit.
    .global window_reveal
    .type window_reveal, %function
    .thumb_set window_reveal, 0x810062ee
@ Uploads the glyph atlas pages the text renderer marked dirty (renderer).
    .global text_flush
    .type text_flush, %function
    .thumb_set text_flush, 0x8104e3a8
@ The ADV system's message-wait input poll (sys).
    .global adv_input
    .type adv_input, %function
    .thumb_set adv_input, 0x810299e6
@ (input manager, button, consume, owner): whether a button was pressed or repeats this frame.
    .global input_pressed
    .type input_pressed, %function
    .thumb_set input_pressed, 0x81040752
@ (out, input manager, -1, 0): the front touch panel's state.
    .global input_touch
    .type input_touch, %function
    .thumb_set input_touch, 0x81040c08
@ Opcode 14's method (sys, arg), past the push the payload's detour replaces.
    .global end_message_body
    .type end_message_body, %function
    .thumb_set end_message_body, 0x8102df46
@ (reader, offset): the script code's byte at offset.
    .global code_byte
    .type code_byte, %function
    .thumb_set code_byte, 0x81021900
@ (channel): whether the voice channel is idle.
    .global voice_idle
    .type voice_idle, %function
    .thumb_set voice_idle, 0x81045794
@ The engine's signed division, which the Cortex-A9 lacks in hardware.
    .global __aeabi_idiv
    .type __aeabi_idiv, %function
    .thumb_set __aeabi_idiv, 0x8109dba0
@ The default names in read-only data, 8 bytes each. The builder writes Okazaki and Tomoya.
    .global default_surname
    .hidden default_surname
    .set default_surname, 0x810b45f8
    .global default_given
    .hidden default_given
    .set default_given, 0x810b4600
@ A movw/movt pair that loads the engine globals' address, which the loader relocates.
    .global globals_site
    .hidden globals_site
    .set globals_site, 0x81029f18
@ The choice object's per-frame update (choice), its vtable +32.
    .global choice_update
    .type choice_update, %function
    .thumb_set choice_update, 0x8105dfa0
@ (sprite, image, left, top, right, bottom, 0, x, y): the sprite's quad, the image's rectangle
@ from (left, top) to (right, bottom), drawn from (x, y).
    .global sprite_rect
    .type sprite_rect, %function
    .thumb_set sprite_rect, 0x810421fe
@ (sprite, float x, float y, float z): moves the sprite's vertices so its quad starts there.
    .global sprite_origin
    .type sprite_origin, %function
    .thumb_set sprite_origin, 0x810422ee
@ (sprite, float x, float y, float z): the sprite's position, stored at +0x80.
    .global sprite_position
    .type sprite_position, %function
    .thumb_set sprite_position, 0x8104328a
@ (sprite, float x, float y, float z): scales the sprite, its position included.
    .global sprite_scale
    .type sprite_scale, %function
    .thumb_set sprite_scale, 0x810432ae
@ (sprite, float depth): the sort key. Lower draws in front.
    .global sprite_depth
    .type sprite_depth, %function
    .thumb_set sprite_depth, 0x81042b42
@ (sprite, visible).
    .global sprite_show
    .type sprite_show, %function
    .thumb_set sprite_show, 0x81042398
@ Import stubs are ARM code, so these get a BLX.
    .arm
    .global sce_clib_printf
    .type sce_clib_printf, %function
    .set sce_clib_printf, 0x810a9718
@ gcc copies structs with memcpy.
    .global memcpy
    .type memcpy, %function
    .set memcpy, 0x810a9388

@ The Dangopedia page's sprites, images and text sprites (page.c).
    .thumb
@ operator new (size).
    .global engine_new
    .type engine_new, %function
    .thumb_set engine_new, 0x81050140
@ (sprite, image or NULL, 1, 0): builds a 240-byte sprite and adds it to the render list.
    .global sprite_init
    .type sprite_init, %function
    .thumb_set sprite_init, 0x81041e36
@ (sprite): the 304-byte text sprite's base constructor, which adds it to the render list.
    .global text_sprite_base
    .type text_sprite_base, %function
    .thumb_set text_sprite_base, 0x81041e2e
@ (text sprite, 1): gives a text sprite its per-glyph colour block.
    .global text_sprite_colours
    .type text_sprite_colours, %function
    .thumb_set text_sprite_colours, 0x8103fc98
@ (loader, path, flags): an image loader for an archive path, as the name screen builds it.
    .global loader_init
    .type loader_init, %function
    .thumb_set loader_init, 0x81009b9c
@ (loader, 4): nonzero once the image has loaded. The loader is then the image.
    .global loader_poll
    .type loader_poll, %function
    .thumb_set loader_poll, 0x81009fa0
@ The text sprite class's vtable, which the message window gives its line sprites.
    .global text_sprite_class
    .hidden text_sprite_class
    .set text_sprite_class, 0x810c3f20
@ The Config buttons tab's methods that read its row values from the button bindings and write
@ them back (config.c).
    .global buttons_read
    .type buttons_read, %function
    .thumb_set buttons_read, 0x81012054
    .global buttons_write
    .type buttons_write, %function
    .thumb_set buttons_write, 0x81012174
