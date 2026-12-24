//! The rendered images as data: `styles.tsv` names text styles, `render.tsv` lists the images
//! and what happens to each.
//!
//! `render.tsv` has one row per operation: image, operation, x, y, width, height, argument,
//! text. An `image` row starts an image. Its argument is `ui` or `story`, and its text is a
//! note. `erase` rows clear a rectangle with the method in the argument (see [`Erase`]). `text`
//! rows draw text in a rectangle: the argument is a style name followed by options (see
//! [`TextOptions`]). `fade` rows build the frames of a fade-in atlas from a Steam line. The image
//! is `archive/id` for an image of a `.tbl` archive, or `manual/NNN` for a manual page.
//!
//! The text of a `text` row is an ID in `translation.json`. A manual page's texts are under
//! `manual.page_NNN`. An archive image's are under the name in `images` that its `image` row gives
//! after a comma, as `ui,config_text`. In a text, `{style}` switches style, `{}` switches back and
//! `{@name}` draws the button icon `name` of `icons.tsv`.

use translation::{Texts, Translation};

use crate::Error;
use crate::icon;

const STYLES: &str = include_str!("styles.tsv");
const TABLE: &str = include_str!("render.tsv");
/// Marks an icon in a text: `{@name}` draws the icon `name` of `icons.tsv`.
pub const ICON_PREFIX: &str = "@";

/// A text effect drawn under the fill.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Effect {
    /// The glyphs moved by `(dx, dy)` and blurred.
    Shadow {
        dx: f32,
        dy: f32,
        blur: f32,
        colour: [u8; 4],
    },
    /// The glyphs grown by `radius` and blurred.
    Outline {
        radius: f32,
        blur: f32,
        colour: [u8; 4],
    },
}

/// A named text style.
#[derive(Debug, Clone, PartialEq)]
pub struct Style {
    pub name: &'static str,
    pub font: &'static str,
    /// Pixels per em.
    pub size: f32,
    pub colour: [u8; 4],
    pub effects: Vec<Effect>,
    /// Line pitch as a multiple of the size.
    pub line: f32,
    /// Extra pixels after each character.
    pub tracking: f32,
}

/// Horizontal alignment of each line in its box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Centre,
    Right,
}

/// How a text box is filled.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextOptions {
    pub align: Align,
    /// Lines wrap at the box width. Otherwise the text shrinks to fit.
    pub wrap: bool,
    /// The block starts at the top of the box instead of its middle.
    pub top: bool,
    /// Turn around the box centre, clockwise, in degrees.
    pub rotate: f32,
}

/// How a rectangle is cleared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Erase {
    /// Fully transparent.
    Clear,
    /// One colour.
    Fill([u8; 4]),
    /// Each row blends from the pixel left of the rectangle to the pixel right of it.
    Rows,
    /// Each column blends from the pixel above to the pixel below.
    Columns,
    /// A smooth membrane spanned by the pixels around the rectangle.
    Smooth,
    /// Only ink is replaced: pixels whose brightness differs from their neighbourhood's median
    /// by more than the tolerance (0–255), grown by two pixels. They are filled smoothly from
    /// the pixels around them, so texture away from the ink survives.
    Ink(u8),
    /// A copy of the same-sized rectangle at `(x, y)`.
    Copy(usize, usize),
    /// The one-pixel column starting at `(x, y)`, repeated across the rectangle where the
    /// original is at least as opaque as the column. Rebuilds horizontally uniform plates from
    /// a clean column, even one of another plate, without squaring their rounded ends.
    Column(usize, usize),
}

/// Which image an entry changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Target {
    Archive { archive: &'static str, id: u32 },
    Manual { page: u16 },
}

/// A rectangle in image pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

/// The frames of a fade-in atlas: the line is stretched and blurred less each frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fade {
    pub style: &'static str,
    pub frames: usize,
    /// Rows from one frame's top to the next.
    pub pitch: usize,
    /// The Steam line, as `@seen:<scene>:<item>`.
    pub text: &'static str,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Operation {
    Erase(Erase),
    Text {
        /// The text's place in `translation.json`, for error messages.
        name: String,
        styles: Vec<&'static str>,
        options: TextOptions,
        text: String,
    },
    Fade(Fade),
}

/// One row of `render.tsv`.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    /// The row's line in `render.tsv`, for error messages.
    pub line: usize,
    pub rect: Rect,
    pub operation: Operation,
}

/// Everything `render.tsv` says about one image.
#[derive(Debug, Clone, PartialEq)]
pub struct Spec {
    pub target: Target,
    /// Whether the image may show story content. UI, menu and manual images don't.
    pub story: bool,
    pub note: &'static str,
    pub steps: Vec<Step>,
}

/// Every style of `styles.tsv`.
///
/// # Errors
///
/// Fails when a row is malformed.
pub fn styles() -> Result<Vec<Style>, Error> {
    let mut styles = Vec::new();
    for (index, line) in rows(STYLES) {
        let bad = |reason| Error::Spec {
            table: "styles.tsv",
            line: index,
            reason,
        };
        let fields: Vec<&'static str> = line.split('\t').collect();
        let [name, font, size, colour, effects, pitch, tracking] = fields[..] else {
            return Err(bad("wrong column count"));
        };
        let number = |text: &str| text.parse::<f32>().map_err(|_| bad("bad number"));
        let effects = if effects == "-" {
            Vec::new()
        } else {
            effects
                .split(' ')
                .map(|effect| parse_effect(effect).ok_or_else(|| bad("bad effect")))
                .collect::<Result<_, _>>()?
        };
        if crate::text::face(font).is_none() {
            return Err(bad("unknown font"));
        }
        styles.push(Style {
            name,
            font,
            size: number(size)?,
            colour: parse_colour(colour).ok_or_else(|| bad("bad colour"))?,
            effects,
            line: number(pitch)?,
            tracking: number(tracking)?,
        });
    }
    Ok(styles)
}

/// Every image of `render.tsv`, in table order, with the texts of `translation`.
///
/// # Errors
///
/// Fails when a row is malformed, names an unknown style, or comes before any `image` row, or
/// when `translation` lacks a text or uses an unknown style or icon in one.
pub fn specs(translation: &Translation) -> Result<Vec<Spec>, Error> {
    let styles = styles()?;
    let mut specs: Vec<Spec> = Vec::new();
    let mut texts: Option<&Texts> = None;
    for (index, line) in rows(TABLE) {
        let bad = |reason| Error::Spec {
            table: "render.tsv",
            line: index,
            reason,
        };
        let fields: Vec<&'static str> = line.split('\t').collect();
        let [image, operation, x, y, width, height, argument, text] = fields[..] else {
            return Err(bad("wrong column count"));
        };
        let target = parse_target(image).ok_or_else(|| bad("bad image"))?;
        if operation == "image" {
            let (kind, name) = match argument.split_once(',') {
                Some((kind, name)) => (kind, Some(name)),
                None => (argument, None),
            };
            let story = match kind {
                "ui" => false,
                "story" => true,
                _ => return Err(bad("an image is ui or story")),
            };
            if specs.iter().any(|spec| spec.target == target) {
                return Err(bad("the image appears twice"));
            }
            texts = match (target, name) {
                (Target::Manual { page }, _) => Some(translation.manual_page(page)?),
                (Target::Archive { .. }, Some(name)) => Some(translation.image(name)?),
                (Target::Archive { .. }, None) => None,
            };
            specs.push(Spec {
                target,
                story,
                note: text,
                steps: Vec::new(),
            });
            continue;
        }
        let spec = specs
            .last_mut()
            .filter(|spec| spec.target == target)
            .ok_or_else(|| bad("a step must follow its image row"))?;
        let number = |text: &str| text.parse::<usize>().map_err(|_| bad("bad number"));
        let rect = Rect {
            x: number(x)?,
            y: number(y)?,
            width: number(width)?,
            height: number(height)?,
        };
        let known = |name: &str| styles.iter().any(|style| style.name == name);
        let operation = match operation {
            "erase" => Operation::Erase(parse_erase(argument).ok_or_else(|| bad("bad erase"))?),
            "text" => {
                let (base, options) =
                    parse_text_options(argument).ok_or_else(|| bad("bad text option"))?;
                if !known(base) {
                    return Err(bad("unknown style"));
                }
                let texts = texts.ok_or_else(|| bad("the image row names no texts"))?;
                Operation::Text {
                    name: texts.name(text),
                    styles: used_styles(base, texts, text, &styles)?,
                    options,
                    text: texts.get(text)?.to_owned(),
                }
            }
            "fade" => {
                let parts: Vec<&'static str> = argument.split(',').collect();
                let [style, frames, pitch] = parts[..] else {
                    return Err(bad("a fade is style,frames,pitch"));
                };
                if !known(style) {
                    return Err(bad("unknown style"));
                }
                Operation::Fade(Fade {
                    style,
                    frames: number(frames)?,
                    pitch: number(pitch)?,
                    text,
                })
            }
            _ => return Err(bad("unknown operation")),
        };
        spec.steps.push(Step {
            line: index,
            rect,
            operation,
        });
    }
    Ok(specs)
}

/// Non-empty, non-comment lines after the header, with 1-based line numbers.
pub fn rows(table: &'static str) -> impl Iterator<Item = (usize, &'static str)> {
    table
        .lines()
        .enumerate()
        .skip(1)
        .map(|(index, line)| (index + 1, line))
        .filter(|(_, line)| !line.is_empty() && !line.starts_with('#'))
}

/// `base` and then each style the text `id` of `texts` switches to.
///
/// # Errors
///
/// Fails when the text names a style or an icon that doesn't exist.
pub fn used_styles(
    base: &'static str,
    texts: &Texts,
    id: &str,
    styles: &[Style],
) -> Result<Vec<&'static str>, Error> {
    let icons = icon::sources()?;
    let mut used = vec![base];
    for name in markup(texts.get(id)?) {
        if let Some(icon) = name.strip_prefix(ICON_PREFIX) {
            if !icons.iter().any(|known| known.name == icon) {
                return Err(unknown_markup(texts, id, name));
            }
            continue;
        }
        let style = styles
            .iter()
            .find(|style| style.name == name)
            .ok_or_else(|| unknown_markup(texts, id, name))?;
        if !used[1..].contains(&style.name) {
            used.push(style.name);
        }
    }
    Ok(used)
}

/// The style and icon names in a text's braces, without the empty ones that switch back.
fn markup(text: &str) -> impl Iterator<Item = &str> {
    text.split('{')
        .skip(1)
        .filter_map(|piece| piece.split_once('}'))
        .map(|(name, _)| name)
        .filter(|name| !name.is_empty())
}

fn unknown_markup(texts: &Texts, id: &str, name: &str) -> Error {
    Error::Markup {
        text: texts.name(id),
        name: name.to_owned(),
    }
}

/// `style,option,...`: alignment `l`, `c` or `r`, `wrap`, `top` and `rot=<degrees>`.
fn parse_text_options(argument: &'static str) -> Option<(&'static str, TextOptions)> {
    let mut parts = argument.split(',');
    let base = parts.next()?;
    let mut options = TextOptions {
        align: Align::Centre,
        wrap: false,
        top: false,
        rotate: 0.0,
    };
    for option in parts {
        match option {
            "l" => options.align = Align::Left,
            "c" => options.align = Align::Centre,
            "r" => options.align = Align::Right,
            "wrap" => options.wrap = true,
            "top" => options.top = true,
            _ => options.rotate = option.strip_prefix("rot=")?.parse().ok()?,
        }
    }
    Some((base, options))
}

pub fn parse_target(text: &'static str) -> Option<Target> {
    let (kind, id) = text.split_once('/')?;
    if kind == "manual" {
        return Some(Target::Manual {
            page: id.parse().ok()?,
        });
    }
    let archive = match kind {
        "imgcg" => "imgcg",
        "imgsys" => "imgsys",
        "imgscr" => "imgscr",
        _ => return None,
    };
    Some(Target::Archive {
        archive,
        id: u32::from_str_radix(id, 16).ok()?,
    })
}

fn parse_colour(text: &str) -> Option<[u8; 4]> {
    let hex = text.strip_prefix('#')?;
    let byte = |index: usize| u8::from_str_radix(hex.get(index..index + 2)?, 16).ok();
    match hex.len() {
        6 => Some([byte(0)?, byte(2)?, byte(4)?, 255]),
        8 => Some([byte(0)?, byte(2)?, byte(4)?, byte(6)?]),
        _ => None,
    }
}

fn parse_effect(text: &str) -> Option<Effect> {
    let (kind, values) = text.split_once(':')?;
    let values: Vec<&str> = values.split(',').collect();
    let number = |index: usize| values.get(index)?.parse::<f32>().ok();
    match (kind, values.len()) {
        ("shadow", 4) => Some(Effect::Shadow {
            dx: number(0)?,
            dy: number(1)?,
            blur: number(2)?,
            colour: parse_colour(values[3])?,
        }),
        ("outline", 3) => Some(Effect::Outline {
            radius: number(0)?,
            blur: number(1)?,
            colour: parse_colour(values[2])?,
        }),
        _ => None,
    }
}

fn parse_erase(text: &str) -> Option<Erase> {
    Some(match text {
        "clear" => Erase::Clear,
        "rows" => Erase::Rows,
        "cols" => Erase::Columns,
        "smooth" => Erase::Smooth,
        _ => {
            if let Some(colour) = text.strip_prefix("fill:") {
                Erase::Fill(parse_colour(colour)?)
            } else if let Some(tolerance) = text.strip_prefix("ink:") {
                Erase::Ink(tolerance.parse().ok()?)
            } else if let Some(position) = text.strip_prefix("column:") {
                let (x, y) = position.split_once(',')?;
                Erase::Column(x.parse().ok()?, y.parse().ok()?)
            } else {
                let (x, y) = text.strip_prefix("copy:")?.split_once(',')?;
                Erase::Copy(x.parse().ok()?, y.parse().ok()?)
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn the_translation_has_every_text_and_no_other() {
        let mut used = BTreeSet::from([format!(
            "images.{}.{}",
            crate::dango::TEXTS,
            crate::dango::HINTS_TEXT
        )]);
        let mut image = String::new();
        for (_, line) in rows(TABLE) {
            let fields: Vec<&str> = line.split('\t').collect();
            match (fields[1], fields[0].split_once('/')) {
                ("image", Some(("manual", page))) => image = format!("manual.page_{page}"),
                ("image", _) => {
                    let name = fields[6].split_once(',').map(|(_, name)| name);
                    image = name.map_or_else(String::new, |name| format!("images.{name}"));
                }
                ("text", _) => {
                    used.insert(format!("{image}.{}", fields[7]));
                }
                _ => {}
            }
        }
        let english = Translation::english().unwrap();
        assert_eq!(used, english.drawn_texts().collect());
    }

    #[test]
    fn unknown_markup_names_the_text() {
        let shipped = include_str!("../../../translation/translation.json");
        let broken = shipped.replace("{note-mark}", "{note-mork}");
        let translation = Translation::parse(&broken).unwrap();
        assert_eq!(
            specs(&translation).unwrap_err().to_string(),
            "translation.json: images.violin_note.message names {note-mork}, which is no style or \
             icon"
        );
    }
}
