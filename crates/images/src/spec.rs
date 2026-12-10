//! The rendered images as data: `styles.tsv` names text styles, `render.tsv` lists the images
//! and what happens to each.
//!
//! `render.tsv` has one row per operation: image, operation, x, y, width, height, argument,
//! text. An `image` row starts an image. Its argument is `ui` or `story`, and its text is a
//! note. `erase` rows clear a rectangle with the method in the argument (see [`Erase`]). `text`
//! rows draw text in a rectangle: the argument is a style name followed by options (see
//! [`TextOptions`]). In a text, `{style}` switches style, `{}` switches back and `{@name}` draws
//! the button icon `name` of `icons.tsv`. `fade` rows build the frames of a fade-in atlas from a
//! text line. The image is `archive/id` for an image of a `.tbl` archive, or `manual/NNN` for a
//! manual page.

use crate::Error;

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
    pub text: &'static str,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Operation {
    Erase(Erase),
    Text {
        styles: Vec<&'static str>,
        options: TextOptions,
        text: &'static str,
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

/// Every image of `render.tsv`, in table order.
///
/// # Errors
///
/// Fails when a row is malformed, names an unknown style, or comes before any `image` row.
pub fn specs() -> Result<Vec<Spec>, Error> {
    let styles = styles()?;
    let icons = crate::icon::sources()?;
    let mut specs: Vec<Spec> = Vec::new();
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
            let story = match argument {
                "ui" => false,
                "story" => true,
                _ => return Err(bad("an image is ui or story")),
            };
            if specs.iter().any(|spec| spec.target == target) {
                return Err(bad("the image appears twice"));
            }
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
                let mut used = vec![base];
                used.extend(inline_styles(text));
                if !used.iter().all(|name| known(name)) {
                    return Err(bad("unknown style"));
                }
                if !inline_icons(text).all(|name| icons.iter().any(|icon| icon.name == name)) {
                    return Err(bad("unknown icon"));
                }
                Operation::Text {
                    styles: used,
                    options,
                    text,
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

fn inline_styles(text: &'static str) -> Vec<&'static str> {
    let mut names = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        let Some(length) = rest[start..].find('}') else {
            break;
        };
        let name = &rest[start + 1..start + length];
        if !name.is_empty() && !name.starts_with(ICON_PREFIX) && !names.contains(&name) {
            names.push(name);
        }
        rest = &rest[start + length + 1..];
    }
    names
}

/// The icons a text names, as `{@name}`.
fn inline_icons(text: &'static str) -> impl Iterator<Item = &'static str> {
    text.split('{')
        .skip(1)
        .filter_map(|piece| piece.split_once('}'))
        .filter_map(|(name, _)| name.strip_prefix(ICON_PREFIX))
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
