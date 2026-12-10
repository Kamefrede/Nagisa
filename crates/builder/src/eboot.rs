//! The patched `eboot.bin`: the player's eboot, decrypted, with the payload's C code appended to
//! its text segment and the engine's calls redirected into it, then fake-signed for rePatch.
//!
//! The payload is `payload/payload.bin`, built from `payload/*.c` with `VitaSDK` and committed,
//! so building the patch needs no `VitaSDK`. See `payload/Makefile`.

use eboot::{DecryptError, EditError, Elf, ElfError};

use crate::NAME_MAX;
use crate::names::{Clash, Clashes};
use crate::strings::{Encoding, SYSTEM_STRINGS, SystemString};

/// The payload, linked for [`PAYLOAD_BASE`].
pub const PAYLOAD: &[u8] = include_bytes!("../../../payload/payload.bin");
/// The retail text end, `0x810c6ff4`, rounded up to 16: where [`Elf::append_to_text`] puts the
/// payload. `payload/Makefile` links it here.
pub const PAYLOAD_BASE: u32 = 0x810c_7000;

/// The fixed entry points of `payload/entry.S`.
const LAYOUT_HOOK: u32 = PAYLOAD_BASE;
const PLATE_HOOK: u32 = PAYLOAD_BASE + 4;
const SUBSTITUTE_HOOK: u32 = PAYLOAD_BASE + 8;
const SET_SURNAME_HOOK: u32 = PAYLOAD_BASE + 12;
const SET_GIVEN_NAME_HOOK: u32 = PAYLOAD_BASE + 16;
const GET_SURNAME_HOOK: u32 = PAYLOAD_BASE + 20;
const GET_GIVEN_NAME_HOOK: u32 = PAYLOAD_BASE + 24;
const CHECK_NAME_HOOK: u32 = PAYLOAD_BASE + 28;
const NAME_BOX_HOOK: u32 = PAYLOAD_BASE + 32;
const SET_MESSAGE_HOOK: u32 = PAYLOAD_BASE + 36;
const ADV_INPUT_HOOK: u32 = PAYLOAD_BASE + 40;
/// The word `payload/entry.S` keeps for the Dangopedia data's offset from the word itself.
const DANGO_DATA_SLOT: u32 = PAYLOAD_BASE + 44;
const SAVE_DATE_HOOK: u32 = PAYLOAD_BASE + 48;
// PAYLOAD_BASE + 52 is free.
const END_MESSAGE_HOOK: u32 = PAYLOAD_BASE + 56;
const VOICE_IDLE_HOOK: u32 = PAYLOAD_BASE + 60;
const WINDOW_MESSAGE_HOOK: u32 = PAYLOAD_BASE + 64;
const CHOICE_UPDATE_HOOK: u32 = PAYLOAD_BASE + 68;
const BUTTONS_READ_HOOK: u32 = PAYLOAD_BASE + 72;
const BUTTONS_WRITE_HOOK: u32 = PAYLOAD_BASE + 76;

/// The payload's writable state: BSS appended to the data segment, at the offset and size
/// `payload/dango.c` expects (`STATE_DATA_OFFSET`, `STATE_BYTES`).
const STATE_OFFSET: u32 = 0x1_e0d0;
const STATE_BYTES: u32 = 4096;

/// The engine's text layout routine, `(params, Shift-JIS text, layout or NULL)`.
pub const LAYOUT_TEXT: u32 = 0x8103_a25a;
/// Every direct call to [`LAYOUT_TEXT`]. Nothing calls it indirectly.
pub const LAYOUT_CALLERS: [u32; 8] = [
    0x8100_ba72, // backlog entries
    0x8102_9536, // these four build `【speaker】text` rows in one function, 0x81029430
    0x8102_95c6,
    0x8102_965a,
    0x8102_97c4,
    0x8102_ce0c, // these two sit in functions that also build voice paths
    0x8102_d6b8,
    0x8104_e168, // the text sprite: message window, name plate and other single strings
];

/// The placeholder expansion, `(dst, size, src, expand, context)`. The payload's `substitute`
/// replaces it at every call.
const SUBSTITUTE: u32 = 0x8108_fd24;
/// Its calls apart from the message window's and the speaker setter's: a second speaker setter
/// at 0x8106031a (32 bytes, enough for every speaker the scripts use) and two 256-byte callers
/// reached through vtables.
const SUBSTITUTE_CALLERS: [u32; 3] = [0x8106_033c, 0x8106_037e, 0x8106_44e8];
/// The message window's call, which expands into 256 bytes. The payload expands the message
/// into a buffer of its own as well, which holds the longest messages.
const WINDOW_MESSAGE: (u32, [u32; 1]) = (SUBSTITUTE, [0x8105_cf42]);
/// The speaker setter 0x8105d018 expands the names into 32 bytes, then calls the plate's text
/// setter. These rewrites make it call the payload's `hook_plate(plate, index, speaker, flag)`
/// in place of both: the three moves load its arguments, its BL replaces the expansion's, and
/// the old argument moves and setter call become no-ops.
const PLATE_ARGUMENTS: Rewrite = Rewrite {
    address: 0x8105_d038,
    // adds r0, r6, #0; movs r1, #32; movs r3, #1
    original: &[0x30, 0x1c, 0x20, 0x21, 0x01, 0x23],
    // adds r0, r4, #0; adds r1, r5, #0; adds r3, r7, #0
    patched: &[0x20, 0x1c, 0x29, 0x1c, 0x3b, 0x1c],
};
const PLATE_CALL: u32 = 0x8105_d03e;
const PLATE_SETTER_CALL: Rewrite = Rewrite {
    address: 0x8105_d042,
    // adds r0, r4, #0; adds r1, r5, #0; adds r2, r6, #0; adds r3, r7, #0; bl 0x81006074
    original: &[
        0x20, 0x1c, 0x29, 0x1c, 0x32, 0x1c, 0x3b, 0x1c, 0xa9, 0xf7, 0x13, 0xf8,
    ],
    patched: &[
        0x00, 0xbf, 0x00, 0xbf, 0x00, 0xbf, 0x00, 0xbf, 0x00, 0xbf, 0x00, 0xbf,
    ],
};

/// The message window's set-message method calls the routine that lays a message into a slot's
/// text sprite. The payload's `hook_set_message` wraps it to colour Dangopedia terms.
const SET_MESSAGE: (u32, [u32; 1]) = (0x8100_5ec0, [0x8105_cf50]);

/// The ADV system's message-wait input poll. The payload's `hook_adv_input` takes its place to
/// open the Dangopedia page.
const ADV_INPUT: (u32, [u32; 1]) = (0x8102_99e6, [0x8102_9f7c]);

/// The Config buttons tab's methods that read its row values from the button bindings and write
/// them back. The payload's `hook_buttons_read` and `hook_buttons_write` turn the "D-pad right"
/// row into Dangopedia, Next line and Same as R (`payload/config.c`).
const BUTTONS_READ: (u32, [u32; 2]) = (0x8101_2054, [0x8101_2300, 0x810a_19fe]);
const BUTTONS_WRITE: (u32, [u32; 2]) = (0x8101_2174, [0x8101_2e34, 0x8101_2e9a]);

/// The save and load screens print a slot's time stamp with `sprintf` and a Japanese
/// year-first format. The payload's `format_save_date` takes the same arguments and writes an
/// English date.
const SAVE_DATE: (u32, [u32; 1]) = (0x810a_9398, [0x8101_afe4]);

/// Opcode 11's voice check `(channel)`, which plays the message's voice when the channel is
/// idle. The payload's `hook_voice_idle` keeps a split message's voice from starting again in
/// its continuation boxes.
const VOICE_IDLE: (u32, [u32; 1]) = (0x8104_5794, [0x8102_cf84]);

/// Opcode 14's method, which ends a box. It starts with a 4-byte push that the payload runs
/// itself after its detour (`payload/entry.S`). The payload's `hook_end_message` keeps a split
/// message's voice playing into its next box.
const END_MESSAGE: (u32, [u8; 4]) = (0x8102_df42, [0x2d, 0xe9, 0xf0, 0x47]);

/// The choice object's per-frame update, as its vtable at 0x810c4984 holds it, Thumb bit set.
/// The payload's `hook_choice_update` takes its place to lay out taller buttons.
const CHOICE_UPDATE: u32 = 0x8105_dfa1;
/// `movs.w r3, #960`, the story choices' text width, becomes `#472`
/// (`wrap::choice::CHOICE_WIDTH`), so their buttons keep the art's width. The copy at
/// 0x8105d980 belongs to a second choice style no story choice uses.
const CHOICE_WRAP: Rewrite = Rewrite {
    address: 0x8105_d94e,
    original: &[0x5f, 0xf4, 0x70, 0x73],
    patched: &[0x5f, 0xf4, 0xec, 0x73],
};

/// `movs.w r1, #960`, the width the save routine at 0x81029430 lays a message out at to find the
/// text up to its current click, becomes `#0x8000`. That layout has no fonts, so it measures
/// every glyph 32 px wide and breaks lines every 30 glyphs. The saved text keeps those breaks,
/// and the save and load screens' preview then showed 30 letters a line. Now no line breaks, and
/// the preview wraps its text to its own width (`payload/wrap.c`).
const SAVE_TEXT_WIDTH: Rewrite = Rewrite {
    address: 0x8102_9462,
    original: &[0x5f, 0xf4, 0x70, 0x71],
    patched: &[0x5f, 0xf4, 0x00, 0x41],
};

/// The name storage: setters `(name, size, context)` and getters `(dst, size, context)`, with
/// their calls outside the replaced expansion.
const SET_SURNAME: (u32, [u32; 1]) = (0x8109_03d2, [0x8106_7e18]);
const SET_GIVEN_NAME: (u32, [u32; 1]) = (0x8109_037c, [0x8106_7e24]);
const GET_SURNAME: (u32, [u32; 2]) = (0x8109_04ec, [0x8106_6ae4, 0x8109_12a0]);
const GET_GIVEN_NAME: (u32, [u32; 2]) = (0x8109_0564, [0x8106_6af2, 0x8109_12c0]);
/// The name entry screen's character check `(task, name)`, after each IME result.
const CHECK_NAME: (u32, [u32; 2]) = (0x8106_6e6c, [0x8106_7990, 0x8106_7ac8]);
/// The text sprite, which the name entry screen calls once per name box.
const TEXT_SPRITE: (u32, [u32; 2]) = (0x8104_e0f8, [0x8106_6c3c, 0x8106_6c60]);

/// The IME setup: `movs.w r8, #0x2000` (Japanese) becomes `#0x4` (English).
const IME_LANGUAGE: Rewrite = Rewrite {
    address: 0x8105_1268,
    original: &[0x5f, 0xf4, 0x00, 0x58],
    patched: &[0x5f, 0xf0, 0x04, 0x08],
};
/// `str.w r5, [r4, #0xdc]` stores type 0 (default). r7 holds 1, `SCE_IME_TYPE_BASIC_LATIN`.
const IME_TYPE: Rewrite = Rewrite {
    address: 0x8105_128e,
    original: &[0xc4, 0xf8, 0xdc, 0x50],
    patched: &[0xc4, 0xf8, 0xdc, 0x70],
};
/// `movs r3, #4`: the IME's maximum length for the surname and the given name.
const IME_MAX_LENGTH: [u32; 2] = [0x8106_7940, 0x8106_7a7a];
const MOVS_R3: u8 = 0x23;
const VITA_NAME_MAX: u8 = 4;
const ENGLISH_NAME_MAX: u8 = 16;
const _: () = assert!(ENGLISH_NAME_MAX as usize == NAME_MAX);

/// 8-byte rodata slots: the default names and the IME titles.
const DEFAULT_SURNAME: StringSlot = StringSlot {
    address: 0x810b_45f8,
    text: b"Okazaki",
};
const DEFAULT_GIVEN_NAME: StringSlot = StringSlot {
    address: 0x810b_4600,
    text: b"Tomoya",
};
const IME_SURNAME_TITLE: StringSlot = StringSlot {
    address: 0x810b_ce74,
    text: b"Surname",
};
const IME_GIVEN_NAME_TITLE: StringSlot = StringSlot {
    address: 0x810b_ce7c,
    text: b"Name",
};
const STRING_SLOT: usize = 8;

/// The clash tables: 16-byte slots, copied to the stack and read in step until the first empty
/// slot of either table.
const CLASH_SLOT: usize = 16;
const MAJOR_SURNAMES: u32 = 0x810b_c4c4;
const MAJOR_GIVEN_NAMES: u32 = 0x810b_c6e4;
const MAJOR_SLOTS: usize = 34;
const MINOR_SURNAMES: u32 = 0x810b_c904;
const MINOR_GIVEN_NAMES: u32 = 0x810b_cba4;
const MINOR_SLOTS: usize = 42;

struct Rewrite {
    address: u32,
    original: &'static [u8],
    patched: &'static [u8],
}

struct StringSlot {
    address: u32,
    text: &'static [u8],
}

#[derive(Debug, thiserror::Error)]
pub enum EbootError {
    #[error("couldn't decrypt the eboot: {0}")]
    Decrypt(#[from] DecryptError),
    #[error("the decrypted eboot isn't the expected ELF: {0}")]
    Elf(#[from] ElfError),
    #[error("couldn't patch the eboot: {0}")]
    Edit(#[from] EditError),
    #[error("the payload landed at {0:#x}, but it is linked for {PAYLOAD_BASE:#x}")]
    PayloadBase(u32),
    #[error("the payload's state landed at data offset {0:#x}, but it expects {STATE_OFFSET:#x}")]
    StateOffset(u32),
    #[error("the eboot has other bytes at {0:#x} than the retail version")]
    UnexpectedBytes(u32),
    #[error("{count} {kind} names don't fit the eboot's {slots} slots")]
    TooManyClashes {
        kind: &'static str,
        count: usize,
        slots: usize,
    },
    #[error("the clash name {0:?} is longer than a slot")]
    ClashTooLong(String),
    #[error("the eboot has no string of {room} bytes at {address:#x}, unlike the retail version")]
    UnexpectedString { address: u32, room: usize },
    #[error("{0:?} has characters Shift-JIS lacks")]
    Unencodable(&'static str),
    #[error("nothing references the string at {0:#x}, so it can't move")]
    Unreferenced(u32),
}

/// Returns the signed eboot for `rePatch/PCSG00415/eboot.bin`.
///
/// Decrypts the player's NPDRM `eboot.bin` with their `NoNpDrm` license, adds the payload and
/// sets up English name entry, with `clashes` as the names it warns about, puts the eboot's
/// own strings into English, and adds the Dangopedia data (`dango::data`).
///
/// # Errors
///
/// Fails when the license does not decrypt the eboot, the eboot is not the retail version whose
/// code the payload expects, or the clash names don't fit their tables.
pub fn patch(
    self_file: &[u8],
    license: &[u8],
    clashes: &Clashes,
    dangopedia: &[u8],
) -> Result<Vec<u8>, EbootError> {
    let mut elf = Elf::parse(&eboot::decrypt(self_file, license)?)?;
    let base = elf.append_to_text(PAYLOAD)?;
    if base != PAYLOAD_BASE {
        return Err(EbootError::PayloadBase(base));
    }
    let state = elf.append_bss(STATE_BYTES)?;
    if state != STATE_OFFSET {
        return Err(EbootError::StateOffset(state));
    }
    for site in LAYOUT_CALLERS {
        elf.redirect_call(site, LAYOUT_TEXT, LAYOUT_HOOK)?;
    }
    for site in SUBSTITUTE_CALLERS {
        elf.redirect_call(site, SUBSTITUTE, SUBSTITUTE_HOOK)?;
    }
    rewrite(&mut elf, &PLATE_ARGUMENTS)?;
    elf.redirect_call(PLATE_CALL, SUBSTITUTE, PLATE_HOOK)?;
    rewrite(&mut elf, &PLATE_SETTER_CALL)?;

    let redirects: [(u32, &[u32], u32); 13] = [
        (SET_SURNAME.0, &SET_SURNAME.1, SET_SURNAME_HOOK),
        (SET_GIVEN_NAME.0, &SET_GIVEN_NAME.1, SET_GIVEN_NAME_HOOK),
        (GET_SURNAME.0, &GET_SURNAME.1, GET_SURNAME_HOOK),
        (GET_GIVEN_NAME.0, &GET_GIVEN_NAME.1, GET_GIVEN_NAME_HOOK),
        (CHECK_NAME.0, &CHECK_NAME.1, CHECK_NAME_HOOK),
        (TEXT_SPRITE.0, &TEXT_SPRITE.1, NAME_BOX_HOOK),
        (SET_MESSAGE.0, &SET_MESSAGE.1, SET_MESSAGE_HOOK),
        (ADV_INPUT.0, &ADV_INPUT.1, ADV_INPUT_HOOK),
        (SAVE_DATE.0, &SAVE_DATE.1, SAVE_DATE_HOOK),
        (VOICE_IDLE.0, &VOICE_IDLE.1, VOICE_IDLE_HOOK),
        (WINDOW_MESSAGE.0, &WINDOW_MESSAGE.1, WINDOW_MESSAGE_HOOK),
        (BUTTONS_READ.0, &BUTTONS_READ.1, BUTTONS_READ_HOOK),
        (BUTTONS_WRITE.0, &BUTTONS_WRITE.1, BUTTONS_WRITE_HOOK),
    ];
    for (function, sites, hook) in redirects {
        for &site in sites {
            elf.redirect_call(site, function, hook)?;
        }
    }
    elf.detour(END_MESSAGE.0, END_MESSAGE.1, END_MESSAGE_HOOK)?;

    rewrite(&mut elf, &CHOICE_WRAP)?;
    rewrite(&mut elf, &SAVE_TEXT_WIDTH)?;
    if elf.retarget(CHOICE_UPDATE, CHOICE_UPDATE_HOOK | 1)? != 1 {
        return Err(EbootError::UnexpectedBytes(CHOICE_UPDATE));
    }

    rewrite(&mut elf, &IME_LANGUAGE)?;
    rewrite(&mut elf, &IME_TYPE)?;
    for address in IME_MAX_LENGTH {
        replace(
            &mut elf,
            address,
            &[VITA_NAME_MAX, MOVS_R3],
            &[ENGLISH_NAME_MAX, MOVS_R3],
        )?;
    }
    for slot in [
        DEFAULT_SURNAME,
        DEFAULT_GIVEN_NAME,
        IME_SURNAME_TITLE,
        IME_GIVEN_NAME_TITLE,
    ] {
        let mut text = slot.text.to_vec();
        text.resize(STRING_SLOT, 0);
        elf.write(slot.address, &text)?;
    }
    write_clashes(
        &mut elf,
        "major",
        &clashes.major,
        MAJOR_SURNAMES,
        MAJOR_GIVEN_NAMES,
        MAJOR_SLOTS,
    )?;
    write_clashes(
        &mut elf,
        "minor",
        &clashes.minor,
        MINOR_SURNAMES,
        MINOR_GIVEN_NAMES,
        MINOR_SLOTS,
    )?;
    translate_strings(&mut elf)?;
    let data = elf.append_to_text(dangopedia)?;
    replace(
        &mut elf,
        DANGO_DATA_SLOT,
        &[0; 4],
        &(data - DANGO_DATA_SLOT).to_le_bytes(),
    )?;
    Ok(elf.to_fself())
}

/// Writes [`SYSTEM_STRINGS`] in place where they fit. The rest go after the payload, with their
/// references repointed.
fn translate_strings(elf: &mut Elf) -> Result<(), EbootError> {
    let mut moved = Vec::new();
    for string in SYSTEM_STRINGS {
        let unexpected = EbootError::UnexpectedString {
            address: string.address,
            room: string.room,
        };
        let slot = elf.read(string.address, string.room)?;
        let Some(original_len) = slot.iter().position(|&byte| byte == 0) else {
            return Err(unexpected);
        };
        if original_len == 0 || slot[original_len..].iter().any(|&byte| byte != 0) {
            return Err(unexpected);
        }
        let mut bytes = encode(string)?;
        bytes.push(0);
        if bytes.len() <= string.room {
            bytes.resize(string.room, 0);
            elf.write(string.address, &bytes)?;
        } else {
            moved.push((string.address, bytes));
        }
    }
    if moved.is_empty() {
        return Ok(());
    }
    let appended: Vec<u8> = moved.iter().flat_map(|(_, bytes)| bytes).copied().collect();
    let mut at = elf.append_to_text(&appended)?;
    for (address, bytes) in moved {
        if elf.retarget(address, at)? == 0 {
            return Err(EbootError::Unreferenced(address));
        }
        at += u32::try_from(bytes.len()).map_err(|_| EditError::TooLarge)?;
    }
    Ok(())
}

fn encode(string: &SystemString) -> Result<Vec<u8>, EbootError> {
    match string.encoding {
        Encoding::Utf8 => Ok(string.english.as_bytes().to_vec()),
        Encoding::ShiftJis => psb::SjisString::encode(string.english)
            .map(|encoded| encoded.as_bytes().to_vec())
            .map_err(|_| EbootError::Unencodable(string.english)),
    }
}

fn rewrite(elf: &mut Elf, rewrite: &Rewrite) -> Result<(), EbootError> {
    replace(elf, rewrite.address, rewrite.original, rewrite.patched)
}

fn replace(elf: &mut Elf, address: u32, original: &[u8], patched: &[u8]) -> Result<(), EbootError> {
    if elf.read(address, original.len())? != original {
        return Err(EbootError::UnexpectedBytes(address));
    }
    elf.write(address, patched)?;
    Ok(())
}

/// Fills a pair of clash tables, leaving at least one empty slot to end them.
fn write_clashes(
    elf: &mut Elf,
    kind: &'static str,
    clashes: &[Clash],
    surnames: u32,
    given_names: u32,
    slots: usize,
) -> Result<(), EbootError> {
    if clashes.len() >= slots {
        return Err(EbootError::TooManyClashes {
            kind,
            count: clashes.len(),
            slots: slots - 1,
        });
    }
    let mut surname_table = vec![0; slots * CLASH_SLOT];
    let mut given_table = vec![0; slots * CLASH_SLOT];
    for (index, clash) in clashes.iter().enumerate() {
        let at = index * CLASH_SLOT;
        for (table, name) in [
            (&mut surname_table, &clash.surname),
            (&mut given_table, &clash.given),
        ] {
            if name.len() >= CLASH_SLOT {
                return Err(EbootError::ClashTooLong(
                    String::from_utf8_lossy(name).into_owned(),
                ));
            }
            table[at..at + name.len()].copy_from_slice(name);
        }
    }
    elf.write(surnames, &surname_table)?;
    elf.write(given_names, &given_table)?;
    Ok(())
}
