//! The texts the payload shows by itself: the save slots' dates, the Dangopedia's notice and the
//! names the scripts swap as the story goes on.
//!
//! The names and the notice are Steam's text unless `translation.json` has them. The data matches
//! `struct texts` in `payload/payload.h`, little-endian: an offset from the data's start for each
//! text, then the NUL-terminated texts.

use font::Pro;
use reallive::Item;
use translation::{Place, Problem, Translation, too_wide};

use crate::NAME_MAX;
use crate::charset::Charset;
use crate::strings::{HONORIFICS, too_many_bytes};
use crate::text::align::{Steam, SteamRef};
use crate::wrap::FixedNames;
use crate::wrap::plate::{LABEL_GAP, PREVIEW_SIZE, ROW_LEFT, widest_line};

/// The most values one of `％Ａ` to `％Ｄ` takes.
const NAME_VALUES: usize = 3;

/// Steam's unlock notice, which scene 9820 shows before the term's name.
const NOTICE: (&str, SteamRef) = (
    "glossary_notice",
    SteamRef {
        scene: 9820,
        item: 2,
    },
);

/// The values of `％Ａ` to `％Ｄ`, by the script variables 900 to 903: each one's ID in `system`,
/// and the scene and index among that scene's `SetLocalName` calls of the one that sets it.
const NAMES: [&[(&str, u16, usize)]; 4] = [
    &[
        ("name_girl", 414, 6),
        ("name_furukawa", 415, 0),
        ("name_nagisa", 6425, 0),
    ],
    &[("name_man", 414, 7), ("name_akio", 6416, 0)],
    &[("name_furukawa", 415, 1), ("name_nagisa", 6425, 1)],
    &[("name_ibuki_san", 6802, 1), ("name_ibuki_sensei", 6802, 0)],
];

/// The engine expands a speaker into 32 bytes at the calls of `substitute` it still has
/// (`eboot::SUBSTITUTE_CALLERS`), closing zero included.
const NAME_BYTES_MAX: usize = 31;
/// An honorific follows a name of up to [`NAME_MAX`] letters in the same buffer.
const HONORIFIC_BYTES_MAX: usize = NAME_BYTES_MAX - NAME_MAX;

/// Where the save and load screens draw a slot's time stamp (`0x810b30e0`), in the size of the
/// preview beside it.
const STAMP_LEFT: i32 = 29;
const STAMP_WIDTH: i32 = ROW_LEFT - LABEL_GAP - STAMP_LEFT;
/// The notice's text size and left edge (`NOTICE_SIZE` and `NOTICE_X` in `payload/page.c`).
const NOTICE_SIZE: i32 = 32 * 70 / 100;
const NOTICE_LEFT: i32 = 150;
const SCREEN_WIDTH: i32 = 960;
const NOTICE_WIDTH: i32 = SCREEN_WIDTH - LABEL_GAP - NOTICE_LEFT;

/// The parts of the date in [`translation::Dates::save_slot`].
const DATE_MONTH: u8 = 1;
const DATE_DAY: u8 = 2;
const DATE_YEAR: u8 = 3;

#[derive(Debug, thiserror::Error)]
pub enum PayloadError {
    #[error(transparent)]
    Translation(#[from] translation::Error),
    #[error("Seen.txt has no text where Steam's has the one for {0}")]
    Missing(String),
    #[error("the payload's texts are larger than 4 GiB")]
    TooLarge,
}

/// The payload's texts in the game's codes.
#[derive(Debug, Clone)]
pub struct PayloadTexts {
    save_date: Vec<u8>,
    short_months: Vec<Vec<u8>>,
    notice: Vec<u8>,
    notice_place: Place,
    pub names: FixedNames,
    honorifics: [Vec<u8>; 2],
}

impl PayloadTexts {
    /// Encodes the texts of `translation`, with those it leaves blank from the script `steam`
    /// shows. A name or honorific that outgrows the payload's buffers is one of `problems`.
    ///
    /// # Errors
    ///
    /// Fails when neither has a text.
    pub fn encode(
        translation: &Translation,
        steam: &Steam,
        charset: &mut Charset,
        problems: &mut Vec<Problem>,
    ) -> Result<Self, PayloadError> {
        let system = &translation.system;
        let swapped = |id: &str, steams: Option<String>, scene: u16| {
            let entry = system.name(id);
            match system.own(id) {
                Some(own) => Ok((own.to_owned(), Place::json(entry))),
                None => match steams {
                    Some(text) => Ok((text, steam.place(&format!("scene {scene}"), &entry))),
                    None => Err(PayloadError::Missing(entry)),
                },
            }
        };
        let mut fitting = |text: &str, place: Place, room: usize, charset: &mut Charset| {
            let mut bytes = charset.encode(text, &place).as_bytes().to_vec();
            if bytes.len() > room {
                problems.push(too_many_bytes(place, text, bytes.len(), room));
                bytes.truncate(room);
            }
            bytes
        };
        let (id, line) = NOTICE;
        let steams = match steam.shown(line) {
            Some(Item::Line(line)) => Some(line.plain_text()),
            _ => None,
        };
        let (notice_text, notice_place) = swapped(id, steams, line.scene)?;
        let notice = charset.encode(&notice_text, &notice_place);
        let mut names = FixedNames::default();
        for (values, table) in names.iter_mut().zip(NAMES) {
            for &(id, scene, index) in table {
                let steams = steam.local_name(scene, index).map(str::to_owned);
                let (name, place) = swapped(id, steams, scene)?;
                values.push(fitting(&name, place, NAME_BYTES_MAX, charset));
            }
        }

        let mut honorifics = [Vec::new(), Vec::new()];
        for (honorific, id) in honorifics.iter_mut().zip(HONORIFICS) {
            let place = Place::json(system.name(id));
            *honorific = fitting(system.get(id)?, place, HONORIFIC_BYTES_MAX, charset);
        }
        let dates = &translation.dates;
        let mut date = |text: &str, entry: String| {
            let encoded = charset.encode(text, &Place::json(entry));
            encoded.as_bytes().to_vec()
        };
        Ok(Self {
            save_date: date(&dates.save_slot, "dates.save_slot".to_owned()),
            short_months: (1..)
                .zip(&dates.short_months)
                .map(|(number, month)| date(month, format!("dates.short_months.{number}")))
                .collect(),
            notice: notice.as_bytes().to_vec(),
            notice_place,
            names,
            honorifics,
        })
    }

    /// The notice and each save slot's date that don't fit their place on screen. Those that do
    /// are well inside the payload's buffers. `charset` reads them back.
    #[must_use]
    pub fn check(&self, pro: &Pro, charset: &Charset) -> Vec<Problem> {
        let mut problems = Vec::new();
        let mut fits = |text: &[u8], size: i32, room: i32, place: Place| {
            let width = widest_line(text, pro, size, i32::MAX);
            if width > room {
                let text = charset.decode(text);
                let (width, room) = (width.unsigned_abs() as usize, room.unsigned_abs() as usize);
                let what = too_wide(&text, width, room);
                problems.push(Problem::of_text(place, &text, &what));
            }
        };
        let place = self.notice_place.clone();
        fits(&self.notice, NOTICE_SIZE, NOTICE_WIDTH, place);
        let digit = (b'0'..=b'9')
            .max_by_key(|&digit| widest_line(&[digit], pro, PREVIEW_SIZE, i32::MAX))
            .unwrap_or(b'0');
        for (number, month) in (1..).zip(&self.short_months) {
            let date: Vec<u8> = self
                .save_date
                .iter()
                .flat_map(|&byte| match byte {
                    DATE_MONTH => month.clone(),
                    DATE_DAY => vec![digit; 2],
                    DATE_YEAR => vec![digit; 4],
                    _ => vec![byte],
                })
                .collect();
            let entry = format!("dates.save_slot with dates.short_months.{number}");
            fits(&date, PREVIEW_SIZE, STAMP_WIDTH, Place::json(entry));
        }
        problems
    }

    /// The bytes of `struct texts` and the texts it points at.
    ///
    /// # Errors
    ///
    /// Fails when the texts are larger than 4 GiB.
    pub fn data(&self) -> Result<Vec<u8>, PayloadError> {
        let empty = Vec::new();
        let names = self
            .names
            .iter()
            .flat_map(|values| (0..NAME_VALUES).map(|value| values.get(value).unwrap_or(&empty)));
        let texts: Vec<&Vec<u8>> = std::iter::once(&self.save_date)
            .chain(&self.short_months)
            .chain([&self.notice])
            .chain(names)
            .chain(&self.honorifics)
            .collect();
        let mut data = Vec::new();
        let mut at = texts.len() * 4;
        for text in &texts {
            let offset = u32::try_from(at).map_err(|_| PayloadError::TooLarge)?;
            data.extend_from_slice(&offset.to_le_bytes());
            at += text.len() + 1;
        }
        for text in texts {
            data.extend_from_slice(text);
            data.push(0);
        }
        Ok(data)
    }
}

/// The IDs in `system` of the texts that are Steam's when blank.
#[cfg(test)]
pub(crate) fn ids() -> impl Iterator<Item = &'static str> {
    let names = NAMES.into_iter().flatten().map(|name| name.0);
    std::iter::once(NOTICE.0).chain(names)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use font::{Metrics, Pro};
    use reallive::{Item, Line, Segment};
    use translation::{Problem, Translation};

    use super::{NAMES, PayloadTexts};
    use crate::charset::Charset;
    use crate::text::align::Steam;
    use crate::text::read_steam;
    use crate::text::seen::SeenText;

    /// A script whose names are `<prefix><scene>/<index>`.
    fn script(prefix: &str) -> SeenText {
        let line = |text: &str| {
            Item::Line(Line {
                segments: vec![Segment::Text(text.to_owned())],
                ..Line::default()
            })
        };
        let mut local_names: BTreeMap<u16, Vec<String>> = BTreeMap::new();
        for &(_, scene, index) in NAMES.into_iter().flatten() {
            let calls = local_names.entry(scene).or_default();
            calls.resize(calls.len().max(index + 1), String::new());
            calls[index] = format!("{prefix}{scene}/{index}");
        }
        let notice = ["Other", "Other", &format!("{prefix}notice")].map(line);
        let mut scenes: BTreeMap<u16, Vec<Item>> = local_names
            .keys()
            .map(|&scene| (scene, Vec::new()))
            .collect();
        scenes.insert(9820, notice.to_vec());
        SeenText {
            scenes,
            local_names,
            ..SeenText::default()
        }
    }

    fn encode(steam: &Steam, sections: &str) -> (PayloadTexts, Vec<Problem>) {
        let json = format!(r#"{{"language": "Test", {sections}}}"#);
        let translation = Translation::parse(&json).expect("parses");
        let mut problems = Vec::new();
        let texts =
            PayloadTexts::encode(&translation, steam, &mut Charset::default(), &mut problems);
        (texts.expect("has every text"), problems)
    }

    /// The text the payload reads at an index of `struct texts`.
    fn read(data: &[u8], index: usize) -> &[u8] {
        let offset = data[index * 4..][..4].try_into().expect("4 bytes");
        let text = &data[u32::from_le_bytes(offset) as usize..];
        &text[..text.iter().position(|&byte| byte == 0).expect("NUL")]
    }

    #[test]
    fn the_payload_reads_each_text_from_the_file_then_the_script_shown() {
        let mut steam = Steam::new(script("en "), Vec::new());
        let sections = r#""system": {"name_furukawa": "Señora", "honorific_kun": ""},
            "dates": {"save_slot": "{day} de {month}", "short_months": ["ene", "", "", "", "",
            "", "", "", "", "", "", ""]}"#;
        let english = encode(&steam, sections).0.data().expect("fits");
        assert_eq!(read(&english, 0), b"\x02 de \x01");
        assert_eq!(read(&english, 1), b"ene");
        assert_eq!(read(&english, 12), b"Dec");
        assert_eq!(read(&english, 13), b"en notice");
        // Three values for each name, in the order of the variable's values.
        let names = |data: &[u8]| -> Vec<Vec<u8>> {
            (14..26).map(|index| read(data, index).to_vec()).collect()
        };
        let own = b"Se\xAAora";
        let expected = |prefix: &str| -> Vec<Vec<u8>> {
            let name = |place: &str| format!("{prefix}{place}").into_bytes();
            vec![
                name("414/6"),
                own.to_vec(),
                name("6425/0"),
                name("414/7"),
                name("6416/0"),
                Vec::new(),
                own.to_vec(),
                name("6425/1"),
                Vec::new(),
                name("6802/1"),
                name("6802/0"),
                Vec::new(),
            ]
        };
        assert_eq!(names(&english), expected("en "));
        assert_eq!(
            (read(&english, 26), read(&english, 27)),
            (&b"-san"[..], &b"-kun"[..])
        );

        assert_eq!(steam.translate(script("es ")), []);
        let spanish = encode(&steam, sections).0.data().expect("fits");
        assert_eq!(read(&spanish, 13), b"es notice");
        assert_eq!(names(&spanish), expected("es "));
    }

    /// Each name's ID spells Steam's English, so a wrong scene or index in [`NAMES`] shows. Needs
    /// `CLANNADVITA_STEAM_DIR`.
    #[test]
    fn every_name_is_where_steams_script_sets_it() {
        let Some(steam) = std::env::var_os("CLANNADVITA_STEAM_DIR") else {
            eprintln!("skipped: set CLANNADVITA_STEAM_DIR to run this golden test");
            return;
        };
        let translation = Translation::english().expect("the shipped translation");
        let (steam, _) =
            read_steam(steam.as_ref(), &translation, &mut Vec::new()).expect("Steam scenes");
        let texts = PayloadTexts::encode(
            &translation,
            &steam,
            &mut Charset::default(),
            &mut Vec::new(),
        )
        .expect("has every text");
        for (values, table) in texts.names.iter().zip(NAMES) {
            let spelt: Vec<String> = values
                .iter()
                .map(|value| {
                    let name = String::from_utf8_lossy(value).to_lowercase();
                    format!("name_{}", name.replace('-', "_"))
                })
                .collect();
            let ids: Vec<&str> = table.iter().map(|name| name.0).collect();
            assert_eq!(spelt, ids);
        }
        assert!(texts.notice.is_ascii() && texts.notice.ends_with(b":"));
    }

    #[test]
    fn a_text_too_long_for_its_buffer_or_place_names_its_entry() {
        let steam = Steam::new(script(""), Vec::new());
        // Every ASCII glyph is 16 px at the default size.
        let mut bytes = 8064_u32.to_le_bytes().to_vec();
        bytes.resize(16 + 8064 * 3, 0);
        let mut pro = Pro::parse(&bytes).expect("parses");
        for code in 0x20..0x7F {
            let metrics = Metrics {
                left: 0,
                top: 0,
                advance: 16,
            };
            pro.set(code, metrics).expect("has a slot");
        }
        let check = |sections: &str| {
            let (texts, mut problems) = encode(&steam, sections);
            problems.extend(texts.check(&pro, &Charset::default()));
            let problems: Vec<String> = problems.iter().map(ToString::to_string).collect();
            problems
        };
        let with = |id: &str, length: usize| {
            check(&format!(
                r#""system": {{"{id}": "{}"}}"#,
                "x".repeat(length)
            ))
        };
        for (id, room) in [("name_akio", 31), ("honorific_san", 15)] {
            assert_eq!(with(id, room), [""; 0]);
            assert_eq!(
                with(id, room + 1),
                [format!(
                    "system.{id}: \"{}\" takes {} bytes. The space is {room} bytes. Shorten it by \
                     about 1 letter.",
                    "x".repeat(room + 1),
                    room + 1
                )]
            );
        }
        // 11 px a glyph.
        assert_eq!(with("glossary_notice", 72), [""; 0]);
        assert_eq!(
            with("glossary_notice", 73),
            [format!(
                "system.glossary_notice: \"{}…\" is 803 px wide. The space is 794 px. Shorten it \
                 by about 1 letter.",
                "x".repeat(60)
            )]
        );
        // 13 px a glyph, and "16 Dec. 2026" has 12.
        assert_eq!(
            check(r#""dates": {"save_slot": "{day} {month}. {year}"}"#),
            [""; 0]
        );
        let long = check(
            r#""dates": {"short_months": ["", "", "", "", "", "", "", "", "Septem", "", "", ""]}"#,
        );
        assert_eq!(
            long,
            [
                "dates.save_slot with dates.short_months.9: \"Septem 99, 9999\" is 195 px wide. The \
                 space is 182 px. Shorten it by about 1 letter."
            ]
        );
    }
}
