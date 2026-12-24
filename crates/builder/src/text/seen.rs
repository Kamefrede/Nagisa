//! What the patch reads of a `Seen.txt`: Steam's own, or a translated copy.

use std::collections::BTreeMap;

use reallive::{Item, Seen};

/// Steam's `title()` strings by scene.
pub type Titles = BTreeMap<u16, Vec<String>>;

#[derive(Debug, Default)]
pub struct SeenText {
    /// Every scene's lines and choices, in code order.
    pub scenes: BTreeMap<u16, Vec<Item>>,
    /// The strings of each scene's `title()` calls, in code order.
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
        let mut text = Self::default();
        for number in seen.scene_numbers() {
            text.read(seen, number)?;
        }
        Ok(text)
    }

    /// Adds scene `number` of `seen`.
    ///
    /// # Errors
    ///
    /// Fails when the scene does not decompress or walk.
    pub fn read(&mut self, seen: &Seen, number: u16) -> Result<(), reallive::Error> {
        let Some(scene) = seen.scene(number)? else {
            return Ok(());
        };
        let (items, titles) = (scene.items()?, scene.titles()?);
        let (local_names, definitions) = (scene.local_names()?, scene.definitions()?);
        self.scenes.insert(number, items);
        self.titles.insert(number, titles);
        self.local_names.insert(number, local_names);
        self.definitions.insert(number, definitions);
        Ok(())
    }

    /// Puts scene `number` of `other` in place of this one's.
    pub fn take_scene(&mut self, other: &Self, number: u16) {
        replace(&mut self.scenes, &other.scenes, number);
        replace(&mut self.titles, &other.titles, number);
        replace(&mut self.local_names, &other.local_names, number);
        replace(&mut self.definitions, &other.definitions, number);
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

fn replace<T: Clone>(scenes: &mut BTreeMap<u16, T>, others: &BTreeMap<u16, T>, number: u16) {
    if let Some(other) = others.get(&number) {
        scenes.insert(number, other.clone());
    } else {
        scenes.remove(&number);
    }
}
