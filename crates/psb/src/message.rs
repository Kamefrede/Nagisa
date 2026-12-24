//! Text lines: reading and rewriting their text and speaker.

use crate::script::{Instruction, Script};
use crate::sjis::SjisString;

/// Shows the message pushed before it.
const SHOW: u8 = 0x10;
/// Plays the voice pushed before it.
const VOICE: u8 = 0x38;
const VOICE_PREFIX: &str = "v/";

const TEXT: usize = 1;
const SPEAKER: usize = 2;

/// A text line: `F1[id] 'text' 'speaker' #id #n 10`, optionally preceded by its voice,
/// `#0 'v/<voice>' #0 38`.
///
/// Choices also start with `F1` but have another shape, so they are not messages. Their strings
/// are plain [`Instruction::Str`] instructions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    /// Index of the `F1` instruction in [`Script::instructions`].
    pub at: usize,
    pub id: u32,
    pub text: String,
    /// Empty for narration. `＊Ａ` and `＊Ｂ` stand for the protagonist's surname and given name.
    pub speaker: String,
    /// The voice ID without its `v/` prefix.
    pub voice: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum EditError {
    #[error("instruction {at} does not start a message")]
    NotAMessage { at: usize },
}

impl Script {
    /// Every text line, in code order.
    #[must_use]
    pub fn messages(&self) -> Vec<Message> {
        (0..self.instructions.len())
            .filter_map(|at| self.message_at(at))
            .collect()
    }

    /// The text line whose `F1` instruction is at index `at`.
    #[must_use]
    pub fn message_at(&self, at: usize) -> Option<Message> {
        let [
            Instruction::Message(id) | Instruction::Continuation(id),
            Instruction::Str(text),
            Instruction::Str(speaker),
            Instruction::Int(_),
            Instruction::Int(_),
            Instruction::Op(SHOW),
        ] = self.instructions.get(at..at + 6)?
        else {
            return None;
        };
        let voice = match at.checked_sub(4).map(|start| &self.instructions[start..at]) {
            Some(
                [
                    Instruction::Int(_),
                    Instruction::Str(voice),
                    Instruction::Int(_),
                    Instruction::Op(VOICE),
                ],
            ) => voice.decode().strip_prefix(VOICE_PREFIX).map(str::to_owned),
            _ => None,
        };
        Some(Message {
            at,
            id: *id,
            text: text.decode(),
            speaker: speaker.decode(),
            voice,
        })
    }

    /// The text of the message whose `F1` instruction is at index `at`, as its bytes.
    #[must_use]
    pub fn text_at(&self, at: usize) -> Option<&SjisString> {
        self.message_at(at)?;
        match &self.instructions[at + TEXT] {
            Instruction::Str(text) => Some(text),
            _ => None,
        }
    }

    /// Replaces the text of the message at instruction `at`.
    ///
    /// # Errors
    ///
    /// Fails when no message starts at `at`.
    pub fn set_text(&mut self, at: usize, text: SjisString) -> Result<(), EditError> {
        self.set_message_string(at, TEXT, text)
    }

    /// Replaces the speaker of the message at instruction `at`.
    ///
    /// # Errors
    ///
    /// Fails when no message starts at `at`.
    pub fn set_speaker(&mut self, at: usize, speaker: SjisString) -> Result<(), EditError> {
        self.set_message_string(at, SPEAKER, speaker)
    }

    fn set_message_string(
        &mut self,
        at: usize,
        field: usize,
        text: SjisString,
    ) -> Result<(), EditError> {
        if self.message_at(at).is_none() {
            return Err(EditError::NotAMessage { at });
        }
        self.instructions[at + field] = Instruction::Str(text);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::script::tests::sample;

    use super::*;

    const MESSAGE_AT: usize = 5;

    #[test]
    fn reads_messages() {
        let script = Script::parse(&sample()).unwrap();
        assert_eq!(
            script.messages(),
            [Message {
                at: MESSAGE_AT,
                id: 1,
                text: "Hi".to_owned(),
                speaker: String::new(),
                voice: None,
            }]
        );
    }

    #[test]
    fn a_continuation_round_trips_as_a_message() {
        let mut script = Script::parse(&sample()).unwrap();
        script.instructions[MESSAGE_AT] = Instruction::Continuation(1);
        let bytes = script.to_bytes().unwrap();
        let marker = [0xF1, 0, 5, 0, 0, 0, 1, 0xA4];
        assert!(bytes.windows(marker.len()).any(|window| window == marker));
        let reparsed = Script::parse(&bytes).unwrap();
        assert_eq!(reparsed, script);
        assert_eq!(reparsed.messages()[0].id, 1);
    }

    #[test]
    fn reads_the_voice_before_a_message() {
        let mut script = Script::parse(&sample()).unwrap();
        let voice = [
            Instruction::Int(0),
            Instruction::Str(SjisString::encode("v/ZK0000046").unwrap()),
            Instruction::Int(0),
            Instruction::Op(VOICE),
        ];
        script.instructions.splice(MESSAGE_AT..MESSAGE_AT, voice);
        let messages = script.messages();
        assert_eq!(messages[0].voice.as_deref(), Some("ZK0000046"));
    }

    #[test]
    fn rewrites_text_and_speaker() {
        let mut script = Script::parse(&sample()).unwrap();
        let sjis = |text| SjisString::encode(text).unwrap();
        script
            .set_text(MESSAGE_AT, sjis(r"Wait for me,\fplease."))
            .unwrap();
        script.set_speaker(MESSAGE_AT, sjis("＊Ｂ")).unwrap();
        let reparsed = Script::parse(&script.to_bytes().unwrap()).unwrap();
        let message = &reparsed.messages()[0];
        assert_eq!(message.text, r"Wait for me,\fplease.");
        assert_eq!(message.speaker, "＊Ｂ");
        assert!(matches!(
            script.set_text(0, sjis("x")),
            Err(EditError::NotAMessage { at: 0 })
        ));
    }
}
