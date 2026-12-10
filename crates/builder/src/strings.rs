//! The eboot's own player-facing strings in English: dialogs, prompts, labels and the save data
//! titles. See `docs/technical.md#system-strings` for how they were found.
//!
//! Each entry names a string by its retail address and its room: the bytes the string and the
//! zero padding after it take up before the next object. English that fits its room replaces the
//! string in place. Longer English moves to space appended to text, and its references are
//! repointed.
//!
//! The engine draws every one of them with its own message font, which reads Shift-JIS. The
//! three save data titles go to the system's save data list instead, which reads UTF-8. In the
//! engine's text, `\c` centres a line and `\n` breaks it.

use crate::text::speakers::JOINED;

/// How the consumer reads the string.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    ShiftJis,
    Utf8,
}

#[derive(Debug, Clone, Copy)]
pub struct SystemString {
    pub address: u32,
    pub room: usize,
    pub encoding: Encoding,
    pub english: &'static str,
}

const fn sjis(address: u32, room: usize, english: &'static str) -> SystemString {
    SystemString {
        address,
        room,
        encoding: Encoding::ShiftJis,
        english,
    }
}

const fn utf8(address: u32, room: usize, english: &'static str) -> SystemString {
    SystemString {
        address,
        room,
        encoding: Encoding::Utf8,
        english,
    }
}

pub const SYSTEM_STRINGS: &[SystemString] = &[
    // The configuration's text preview, the skip progress line and the backlog's choice marker.
    sjis(0x810b_2d34, 44, r"Skipping. Please wait.\n"),
    sjis(0x810b_2d60, 20, r"Text Preview"),
    sjis(0x810b_2d74, 48, r"Shows text settings such as text speed."),
    sjis(0x810b_2da8, 8, r"Choice【"),
    // Dialogs: their buttons, the save and load screens, and the system message table at
    // 0x810b4288. The trial, install and UMD messages are PSP leftovers, likely unreachable.
    sjis(
        0x810b_2f98,
        72,
        r"This can't be changed during the game.\nChange it from Config on the title screen.",
    ),
    sjis(0x810b_30a0, 8, r"Yes"),
    sjis(0x810b_30a8, 8, r"No"),
    sjis(0x810b_30b0, 8, r"OK"),
    sjis(0x810b_34bc, 12, r"Quick Save"),
    sjis(
        0x810b_3540,
        32,
        r"\cDo you wish to delete this save file?\c",
    ),
    sjis(
        0x810b_3560,
        64,
        r"This save file is corrupted and can't be loaded. Delete it?",
    ),
    sjis(0x810b_35a0, 36, r"\cDo you wish to load?\c"),
    sjis(
        0x810b_35c4,
        36,
        r"\cDo you wish to overwrite this save file?\c",
    ),
    sjis(0x810b_35e8, 36, r"\cDo you wish to save?\c"),
    sjis(0x810b_360c, 8, r"Close"),
    sjis(0x810b_37b8, 28, r"Not available in the trial version."),
    sjis(0x810b_37d4, 44, r"Return to title?"),
    sjis(
        0x810b_3800,
        92,
        r"Return to title?\nAny unsaved progress will be lost.",
    ),
    sjis(
        0x810b_385c,
        56,
        r"\cResume the game from the selected message?\c",
    ),
    sjis(0x810b_3894, 44, r"\cReturn to previous choice?\c"),
    sjis(0x810b_38c0, 40, r"\cSkip to the next choice?\c"),
    sjis(0x810b_38e8, 64, r"Skipping stopped at unread text."),
    sjis(0x810b_3928, 28, r"Couldn't skip."),
    sjis(0x810b_3944, 48, r"\cSkipping. Please wait.\c"),
    sjis(
        0x810b_3974,
        40,
        r"\cRestore this page's default settings?\c",
    ),
    sjis(0x810b_399c, 24, r"Exit Configuration."),
    sjis(
        0x810b_39b4,
        88,
        r"This button is assigned to another function. Unassign it and assign it to this one?",
    ),
    sjis(
        0x810b_3a0c,
        104,
        r"Press the button to assign. The up and down directional buttons, the ○ button and the × button can't be assigned.",
    ),
    sjis(
        0x810b_3a74,
        92,
        r"No button is assigned to the system menu. Please assign it to a button.",
    ),
    sjis(0x810b_3ad0, 40, r"\cThere is no quick save data.\c"),
    sjis(
        0x810b_3af8,
        80,
        r"The quick save data is corrupted and can't be loaded. Stop loading?",
    ),
    sjis(0x810b_3b48, 52, r"Saving. Do not remove the memory card."),
    sjis(0x810b_3b7c, 52, r"Loading. Do not remove the memory card."),
    sjis(
        0x810b_3bb0,
        68,
        r"Saving system data. Do not remove the memory card.",
    ),
    sjis(
        0x810b_3bf4,
        68,
        r"Loading system data. Do not remove the memory card.",
    ),
    sjis(0x810b_3c38, 52, r"Save your clear data (system data)?"),
    sjis(
        0x810b_3c6c,
        84,
        r"Any unsaved progress will be lost. Are you sure you want to quit the game?",
    ),
    sjis(0x810b_3cc0, 40, r"System data not found."),
    sjis(
        0x810b_3ce8,
        72,
        r"System data not found.\nCreate system data?",
    ),
    sjis(
        0x810b_3d30,
        72,
        r"System data not found.\nCreating system data.",
    ),
    sjis(
        0x810b_3d78,
        92,
        r"The system data is corrupted and can't be loaded.\nCreate new system data?",
    ),
    sjis(
        0x810b_3dd4,
        88,
        r"The system data is corrupted and can't be loaded.\nCreating new system data.",
    ),
    sjis(
        0x810b_3e2c,
        64,
        r"Couldn't save the system data. Stop saving?",
    ),
    sjis(
        0x810b_3e6c,
        64,
        r"Couldn't load the system data. Stop loading?",
    ),
    sjis(0x810b_3eac, 52, r"Saving was stopped. Try saving again?"),
    sjis(0x810b_3ee0, 52, r"Loading was stopped. Try loading again?"),
    sjis(
        0x810b_3f14,
        48,
        r"Deleting was stopped. Try deleting again?",
    ),
    sjis(0x810b_3f44, 44, r"\cLoad the quick save data?\c"),
    sjis(0x810b_3f70, 40, r"Couldn't save the data."),
    sjis(
        0x810b_3f98,
        132,
        r"No memory card is inserted. Use a memory card? To use one, insert it, then select Yes.",
    ),
    sjis(
        0x810b_401c,
        76,
        r"No memory card is inserted. Save the system data anyway?",
    ),
    sjis(
        0x810b_4068,
        76,
        r"No memory card is inserted. Load the system data anyway?",
    ),
    sjis(0x810b_40b4, 40, r"No memory card is inserted."),
    sjis(0x810b_40dc, 32, r"Already installed."),
    sjis(
        0x810b_40fc,
        64,
        r"Installation was stopped. Try installing again?",
    ),
    sjis(
        0x810b_413c,
        84,
        r"Couldn't read the installed data. Reading from the UMD instead.",
    ),
    sjis(
        0x810b_4190,
        76,
        r"The installed data is corrupted. Reading from the UMD instead.",
    ),
    sjis(0x810b_41dc, 28, r"\cSave complete.\c"),
    sjis(0x810b_41fc, 68, r"Couldn't quick save. Stop saving?"),
    sjis(0x810b_4240, 68, r"Couldn't save the data.\nStop saving?"),
    // The separator the engine puts between the speakers of a message several characters say
    // at once, on the plate, in the save preview and at two more joins (`wrap::plate`).
    sjis(0x810b_4550, 8, JOINED),
    // Save data titles for the system's save data list.
    utf8(0x810b_91fc, 24, r"System Data"),
    utf8(0x810b_9228, 24, r"Quick Save"),
    utf8(0x810b_9240, 20, r"Save Data"),
    // The voice switch, and the name entry screen's table at 0x810c8940.
    sjis(0x810b_bec4, 68, r"Voices are turned off.\nTurn them on?"),
    sjis(
        0x810b_bf08,
        136,
        r"Voices are turned off.\nTurning them on resets the protagonist's name to Tomoya Okazaki.\nReset the name?",
    ),
    sjis(
        0x810b_bf94,
        116,
        r"Turning voices on resets the protagonist's name to Tomoya Okazaki.\nReset the name?",
    ),
    sjis(
        0x810b_c008,
        72,
        r"This can't be changed during the game.\nChange it from CONFIG on the title screen.",
    ),
    sjis(
        0x810b_c278,
        68,
        r"Names can only use letters and numbers.\nPlease try again.",
    ),
    sjis(
        0x810b_c2bc,
        56,
        r"A main character has the same surname. Keep it?",
    ),
    sjis(
        0x810b_c2f4,
        56,
        r"A main character has the same given name. Keep it?",
    ),
    sjis(
        0x810b_c32c,
        64,
        r"A main character has the same name. Keep it?",
    ),
    sjis(
        0x810b_c36c,
        56,
        r"A minor character has the same surname. Keep it?",
    ),
    sjis(
        0x810b_c3a4,
        56,
        r"A minor character has the same given name. Keep it?",
    ),
    sjis(
        0x810b_c3dc,
        64,
        r"A minor character has the same name. Keep it?",
    ),
    sjis(
        0x810b_c41c,
        104,
        r"Changing the name from Tomoya Okazaki turns voices off. Turn voices off?",
    ),
    sjis(
        0x810b_c484,
        48,
        r"Restore the default surname and given name?",
    ),
    // Fuko's titles and combos (tables at 0x810c9078 and 0x810c928c), then the quick save notice
    // and the skip dialog's button.
    sjis(
        0x810b_fae4,
        48,
        r#"\cMastered "Make Fuko Drink Juice Through Her Nose"!"#,
    ),
    sjis(0x810b_fb14, 44, r#"\cMastered "Leave Fuko Somewhere"!"#),
    sjis(
        0x810b_fb40,
        44,
        r#"\cMastered "Swap Who Fuko Is Talking To"!"#,
    ),
    sjis(
        0x810b_fb6c,
        44,
        r#"\cMastered "Swap the Carving Fuko Holds"!"#,
    ),
    sjis(0x810b_fb98, 36, r#"\cYou became a "Fuko Handler"!"#),
    sjis(
        0x810b_fbbc,
        44,
        r#"\cMastered the hidden skill "Pinch Fuko's Nose"!"#,
    ),
    sjis(0x810b_fbe8, 44, r#"\cClass changed to "Fuko Master"!"#),
    sjis(0x810c_0bcc, 24, r"\cCombo!"),
    sjis(0x810c_0be4, 28, r"\cThe combo continues!"),
    sjis(
        0x810c_2cc0,
        68,
        r"\cQuick saving.\nDo not remove the memory card.\c",
    ),
    sjis(0x810c_2dc8, 8, r"Stop"),
];
