//! What the patch reads of a `Seen.txt`: Steam's own, or a translated copy.

use std::collections::BTreeMap;

use reallive::{Item, Seen};

use super::labels::Titles;

#[derive(Debug, Default)]
pub struct SeenText {
    /// Every scene's lines and choices, in code order.
    pub scenes: BTreeMap<u16, Vec<Item>>,
    pub titles: Titles,
    /// The names each scene gives to characters as the story goes on
    /// ([`reallive::Scene::local_names`]).
    pub local_names: BTreeMap<u16, Vec<String>>,
    /// The Dangopedia's terms and descriptions, which scene 9820 defines
    /// ([`reallive::Scene::definitions`]).
    pub definitions: BTreeMap<u16, Vec<(String, String)>>,
}

impl SeenText {
    /// Reads every scene of `seen`.
    ///
    /// # Errors
    ///
    /// Fails when a scene does not decompress or walk.
    pub fn new(seen: &Seen) -> Result<Self, reallive::Error> {
        let mut text = Self {
            titles: Titles::new(seen)?,
            ..Self::default()
        };
        for number in seen.scene_numbers() {
            if let Some(scene) = seen.scene(number)? {
                text.scenes.insert(number, scene.items()?);
                text.local_names.insert(number, scene.local_names()?);
                text.definitions.insert(number, scene.definitions()?);
            }
        }
        Ok(text)
    }

    /// Replaces each character that stands for another in `characters`. Titles have none, since
    /// they are not Shift-JIS.
    pub fn replace_characters(&mut self, characters: &BTreeMap<char, char>) {
        for item in self.scenes.values_mut().flatten() {
            item.replace_characters(characters);
        }
        let definitions = self.definitions.values_mut().flatten();
        let texts = definitions.flat_map(|(term, text)| [term, text]);
        for text in texts.chain(self.local_names.values_mut().flatten()) {
            reallive::replace_characters(text, characters);
        }
    }
}
