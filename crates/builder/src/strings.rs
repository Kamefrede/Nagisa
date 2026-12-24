//! The eboot's own player-facing strings: dialogs, prompts, labels and the save data titles. See
//! `docs/technical.md#system-strings` for how they were found.
//!
//! Each entry names a string by its retail address and its room: the bytes the string and the
//! zero padding after it take up before the next object. The new text comes from the `system`
//! section of `translation.json`. Text that fits its room replaces the string in place. Longer
//! text moves to space appended to text, and its references are repointed. The engine copies a
//! few strings into buffers of their retail length, so those must fit.
//!
//! The engine draws every one of them with its own message font, which reads Shift-JIS. The
//! three save data titles go to the system's save data list instead, which reads UTF-8.

use translation::{Place, Problem, Texts, shorten};

use crate::charset::Charset;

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
    /// Whether the text may outgrow its room and move.
    pub moves: bool,
    /// The text's ID in the `system` section.
    pub id: &'static str,
}

const fn sjis(address: u32, room: usize, id: &'static str) -> SystemString {
    SystemString {
        address,
        room,
        encoding: Encoding::ShiftJis,
        moves: true,
        id,
    }
}

const fn utf8(address: u32, room: usize, id: &'static str) -> SystemString {
    SystemString {
        address,
        room,
        encoding: Encoding::Utf8,
        moves: false,
        id,
    }
}

/// The separator the engine puts between the speakers of a message several characters say at once.
pub const SPEAKER_JOINER: &str = "speaker_joiner";

pub const SYSTEM_STRINGS: &[SystemString] = &[
    // The configuration's text preview, the skip progress line and the backlog's choice marker.
    SystemString {
        moves: false,
        ..sjis(0x810b_2d34, 44, "skip_progress")
    },
    sjis(0x810b_2d60, 20, "text_preview_title"),
    sjis(0x810b_2d74, 48, "text_preview_help"),
    sjis(0x810b_2da8, 8, "backlog_choice_marker"),
    // Dialogs: their buttons, the save and load screens, and the system message table at
    // 0x810b4288. The trial, install and UMD messages are PSP leftovers, likely unreachable.
    sjis(0x810b_2f98, 72, "config_only_on_title_screen"),
    sjis(0x810b_30a0, 8, "yes"),
    sjis(0x810b_30a8, 8, "no"),
    sjis(0x810b_30b0, 8, "ok"),
    sjis(0x810b_34bc, 12, "quick_save"),
    sjis(0x810b_3540, 32, "delete_save_prompt"),
    sjis(0x810b_3560, 64, "corrupted_save_prompt"),
    sjis(0x810b_35a0, 36, "load_prompt"),
    sjis(0x810b_35c4, 36, "overwrite_save_prompt"),
    sjis(0x810b_35e8, 36, "save_prompt"),
    sjis(0x810b_360c, 8, "close"),
    sjis(0x810b_37b8, 28, "not_in_trial_version"),
    sjis(0x810b_37d4, 44, "return_to_title_prompt"),
    sjis(0x810b_3800, 92, "return_to_title_unsaved_prompt"),
    sjis(0x810b_385c, 56, "resume_from_message_prompt"),
    sjis(0x810b_3894, 44, "previous_choice_prompt"),
    sjis(0x810b_38c0, 40, "next_choice_prompt"),
    sjis(0x810b_38e8, 64, "skip_stopped_at_unread_text"),
    sjis(0x810b_3928, 28, "skip_failed"),
    sjis(0x810b_3944, 48, "skipping"),
    sjis(0x810b_3974, 40, "restore_defaults_prompt"),
    sjis(0x810b_399c, 24, "exit_config"),
    sjis(0x810b_39b4, 88, "button_in_use_prompt"),
    sjis(0x810b_3a0c, 104, "assign_button_help"),
    sjis(0x810b_3a74, 92, "system_menu_unassigned"),
    sjis(0x810b_3ad0, 40, "no_quick_save"),
    sjis(0x810b_3af8, 80, "corrupted_quick_save_prompt"),
    sjis(0x810b_3b48, 52, "saving"),
    sjis(0x810b_3b7c, 52, "loading"),
    sjis(0x810b_3bb0, 68, "saving_system_data"),
    sjis(0x810b_3bf4, 68, "loading_system_data"),
    sjis(0x810b_3c38, 52, "save_system_data_prompt"),
    sjis(0x810b_3c6c, 84, "quit_game_prompt"),
    sjis(0x810b_3cc0, 40, "system_data_not_found"),
    sjis(0x810b_3ce8, 72, "system_data_not_found_create_prompt"),
    sjis(0x810b_3d30, 72, "system_data_not_found_creating"),
    sjis(0x810b_3d78, 92, "system_data_corrupted_create_prompt"),
    sjis(0x810b_3dd4, 88, "system_data_corrupted_creating"),
    sjis(0x810b_3e2c, 64, "save_system_data_failed_prompt"),
    sjis(0x810b_3e6c, 64, "load_system_data_failed_prompt"),
    sjis(0x810b_3eac, 52, "saving_stopped_prompt"),
    sjis(0x810b_3ee0, 52, "loading_stopped_prompt"),
    sjis(0x810b_3f14, 48, "deleting_stopped_prompt"),
    sjis(0x810b_3f44, 44, "load_quick_save_prompt"),
    sjis(0x810b_3f70, 40, "save_failed"),
    sjis(0x810b_3f98, 132, "no_memory_card_use_prompt"),
    sjis(0x810b_401c, 76, "no_memory_card_save_prompt"),
    sjis(0x810b_4068, 76, "no_memory_card_load_prompt"),
    sjis(0x810b_40b4, 40, "no_memory_card"),
    sjis(0x810b_40dc, 32, "already_installed"),
    sjis(0x810b_40fc, 64, "install_stopped_prompt"),
    sjis(0x810b_413c, 84, "installed_data_unreadable"),
    sjis(0x810b_4190, 76, "installed_data_corrupted"),
    sjis(0x810b_41dc, 28, "save_complete"),
    sjis(0x810b_41fc, 68, "quick_save_failed_prompt"),
    sjis(0x810b_4240, 68, "save_failed_prompt"),
    // Used on the plate, in the save preview and at two more joins (`wrap::plate`).
    sjis(0x810b_4550, 8, SPEAKER_JOINER),
    // Save data titles for the system's save data list.
    utf8(0x810b_91fc, 24, "save_list_system_data"),
    utf8(0x810b_9228, 24, "save_list_quick_save"),
    utf8(0x810b_9240, 20, "save_list_save_data"),
    // The voice switch, and the name entry screen's table at 0x810c8940.
    sjis(0x810b_bec4, 68, "voices_on_prompt"),
    sjis(0x810b_bf08, 136, "voices_on_reset_name_prompt"),
    sjis(0x810b_bf94, 116, "reset_name_for_voices_prompt"),
    sjis(0x810b_c008, 72, "setting_only_on_title_screen"),
    sjis(0x810b_c278, 68, "name_invalid_characters"),
    sjis(0x810b_c2bc, 56, "main_character_same_surname_prompt"),
    sjis(0x810b_c2f4, 56, "main_character_same_given_name_prompt"),
    sjis(0x810b_c32c, 64, "main_character_same_name_prompt"),
    sjis(0x810b_c36c, 56, "minor_character_same_surname_prompt"),
    sjis(0x810b_c3a4, 56, "minor_character_same_given_name_prompt"),
    sjis(0x810b_c3dc, 64, "minor_character_same_name_prompt"),
    sjis(0x810b_c41c, 104, "rename_turns_voices_off_prompt"),
    sjis(0x810b_c484, 48, "restore_default_name_prompt"),
    // Fuko's titles and combos (tables at 0x810c9078 and 0x810c928c), then the quick save notice
    // and the skip dialog's button.
    sjis(0x810b_fae4, 48, "fuko_juice_mastered"),
    sjis(0x810b_fb14, 44, "fuko_leave_somewhere_mastered"),
    sjis(0x810b_fb40, 44, "fuko_swap_listener_mastered"),
    sjis(0x810b_fb6c, 44, "fuko_swap_carving_mastered"),
    sjis(0x810b_fb98, 36, "fuko_handler_title"),
    sjis(0x810b_fbbc, 44, "fuko_pinch_nose_mastered"),
    sjis(0x810b_fbe8, 44, "fuko_master_class"),
    sjis(0x810c_0bcc, 24, "combo"),
    sjis(0x810c_0be4, 28, "combo_continues"),
    sjis(0x810c_2cc0, 68, "quick_saving"),
    sjis(0x810c_2dc8, 8, "stop"),
    // The name entry keyboard's titles.
    sjis(0x810b_ce74, 8, "name_entry_surname"),
    sjis(0x810b_ce7c, 8, "name_entry_given_name"),
];

/// The honorifics Steam adds to the protagonist's names at run time ([`crate::text::english`] and
/// [`crate::payload`]).
pub const HONORIFICS: [&str; 2] = ["honorific_san", "honorific_kun"];

/// The bytes of every one of [`SYSTEM_STRINGS`], in order, without the closing zero. A string that
/// outgrows a room it can't leave is one of `problems`.
///
/// # Errors
///
/// Fails when `system` lacks a string.
pub fn encode(
    system: &Texts,
    charset: &mut Charset,
    problems: &mut Vec<Problem>,
) -> Result<Vec<Vec<u8>>, translation::Error> {
    SYSTEM_STRINGS
        .iter()
        .map(|string| {
            let text = system.get(string.id)?;
            let place = Place::json(system.name(string.id));
            let bytes = match string.encoding {
                Encoding::Utf8 => text.as_bytes().to_vec(),
                Encoding::ShiftJis => charset.encode(text, &place).as_bytes().to_vec(),
            };
            let room = string.room - 1;
            if !string.moves && bytes.len() > room {
                problems.push(too_many_bytes(place, text, bytes.len(), room));
            }
            Ok(bytes)
        })
        .collect()
}

/// The problem of a `text` that takes `bytes` where the game keeps `room`.
#[must_use]
pub fn too_many_bytes(place: Place, text: &str, bytes: usize, room: usize) -> Problem {
    let shorten = shorten(text.chars().count(), bytes, room);
    let what = format!("takes {bytes} bytes. The space is {room} bytes. {shorten}");
    Problem::of_text(place, text, &what)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use translation::Translation;

    use super::{HONORIFICS, SYSTEM_STRINGS, encode};
    use crate::charset::Charset;

    #[test]
    fn the_translation_has_every_string_and_no_other() {
        let english = Translation::english().expect("the shipped translation");
        let used: BTreeSet<&str> = SYSTEM_STRINGS.iter().map(|string| string.id).collect();
        assert_eq!(used.len(), SYSTEM_STRINGS.len(), "two strings share an ID");
        let used: BTreeSet<&str> = used
            .into_iter()
            .chain(HONORIFICS)
            .chain(crate::payload::ids())
            .collect();
        assert_eq!(used, english.system.ids().collect());
    }

    #[test]
    fn a_string_the_engine_copies_must_fit_its_room() {
        let encode = |system: &str| {
            let json = format!(r#"{{"language": "Test", "system": {{{system}}}}}"#);
            let translation = Translation::parse(&json).expect("parses");
            let mut problems = Vec::new();
            encode(&translation.system, &mut Charset::default(), &mut problems)
                .expect("has every string");
            let problems: Vec<String> = problems.iter().map(ToString::to_string).collect();
            problems
        };
        let long = "é".repeat(43);
        let fits = format!(r#""skip_progress": "{long}", "yes": "{long}""#);
        assert_eq!(encode(&fits), [""; 0]);
        for (id, bytes, room, letters) in [
            ("skip_progress", 44, 43, "1 letter"),
            ("save_list_system_data", 88, 23, "33 letters"),
        ] {
            assert_eq!(
                encode(&format!(r#""{id}": "{long}é""#)),
                [format!(
                    "system.{id}: \"{long}é\" takes {bytes} bytes. The space is {room} bytes. \
                     Shorten it by about {letters}."
                )]
            );
        }
    }
}
