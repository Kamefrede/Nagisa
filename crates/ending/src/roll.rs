//! The staff-roll sheets and title cards, drawn from the credits list.
//!
//! A roll is three textures stacked on 800-pixel-wide sheets of 2048, 2048 and 1024 rows. The eboot
//! scrolls the stack at a fixed speed and fades it at a fixed time, so the English must end where
//! the Vita's content ended (`docs/technical.md#staff-rolls`). It is longer than the Japanese,
//! because it adds the localisation staff, so it is set denser: the line pitch shrinks until every
//! roll fits.
//!
//! The three route rolls share their first sheet's content, and which of three identical Vita
//! first sheets belongs to which roll is unknown. So each roll breaks to its second sheet at the
//! same entry (the `---` in the list), and the first sheet holds only the shared part, aligned
//! to its bottom.

use std::path::Path;

use images::{Rgba, to_f32};
use translation::Texts;

use crate::credits::{self, Entry, Name};
use crate::text::Face;
use crate::{Error, IMGCG};

const SHEET_WIDTH: usize = 800;
const SHEET_HEIGHT: usize = 2048;
const TAIL_HEIGHT: usize = 1024;
const STACK_HEIGHT: usize = 2 * SHEET_HEIGHT + TAIL_HEIGHT;

/// The Vita's line pitch and block gap. The English uses the largest pitch at most this that
/// fits, with the gap scaled alike.
const VITA_PITCH: usize = 28;
const VITA_GAP: usize = 20;
const MIN_PITCH: usize = 14;
/// Glyph size per line pitch, as the Vita sets 22 px kanji on a 28 px pitch.
const EM_PER_PITCH: f32 = 0.8;
/// The role column ends here and the name column starts here, as on the Vita sheets.
const ROLE_RIGHT: f32 = 380.0;
const NAME_LEFT: u16 = 420;
const CENTRE: f32 = 400.0;
const MARGIN: f32 = 8.0;

/// The Key logo on the Vita tail sheet `imgcg` 2547: x, y, width, height.
const LOGO: (u32, usize, usize, usize, usize) = (0xcd9_d219, 420, 40, 86, 68);

/// The `imgcg` sheets of a roll. The route rolls share one first sheet, drawn into the three
/// identical Vita first sheets 0071, 0301 and 1235. Second and tail sheets pair by content.
struct SheetRoll {
    name: &'static str,
    firsts: &'static [u32],
    second: u32,
    tail: u32,
}

const SHEET_ROLLS: [SheetRoll; 4] = [
    SheetRoll {
        name: "sr_als_name",
        firsts: &[0x017_6af2],
        second: 0x7b7_1022,
        tail: 0xad7_3992,
    },
    SheetRoll {
        name: "sr_name1",
        firsts: &[0x06e_8acd, 0x186_9050, 0x619_8179],
        second: 0x626_ea80,
        tail: 0xb46_c330,
    },
    SheetRoll {
        name: "sr_name2",
        firsts: &[],
        second: 0x7ce_f01d,
        tail: 0xaae_d9ad,
    },
    SheetRoll {
        name: "sr_name3",
        firsts: &[],
        second: 0x1b9_fba9,
        tail: 0xcd9_d219,
    },
];

/// The title cards `sr_als_1` to `sr_als_5`, by `imgcg` ID, in the order the movie shows them.
pub const CARDS: [(&str, u32); 5] = [
    ("sr_als_1", 0x71a_3e6f),
    ("sr_als_2", 0x0ba_44bf),
    ("sr_als_3", 0xdda_6d0f),
    ("sr_als_4", 0xffa_b11f),
    ("sr_als_5", 0x29a_98af),
];
/// Title cards' largest glyph size, the Vita's 22 px kanji.
const CARD_MAX_EM: f32 = 22.0;
const CARD_PAD: f32 = 2.0;

/// A new `imgcg` image next to the original it replaces.
#[derive(Debug, Clone)]
pub struct CreditImage {
    pub id: u32,
    pub original: pt2::Image,
    pub image: pt2::Image,
}

/// Everything drawn from the credits list.
#[derive(Debug, Clone)]
pub struct Credits {
    /// The 12 sheets and 5 cards.
    pub images: Vec<CreditImage>,
    /// The ending movie's roll: `sr_als_name`'s three sheets stacked, 800 × 5120.
    pub roll: Rgba,
    /// The title cards, in [`CARDS`] order.
    pub cards: Vec<Rgba>,
    /// The line pitch the rolls are set at.
    pub pitch: usize,
}

/// Draws the sheets and cards. `vita_dir` is the decrypted `PCSG00415` folder, whose `imgcg`
/// holds the originals and the Key logo. `texts` is the `credits` section of `translation.json`.
///
/// # Errors
///
/// When `imgcg` doesn't read, `texts` lacks a text of the credits list or has a letter the font
/// lacks, an original isn't the RGBA image expected, or the credits don't fit the sheets.
pub fn render(vita_dir: &Path, texts: &Texts) -> Result<Credits, Error> {
    let path = vita_dir.join("imgcg.tbl");
    let mut archive = tblpak::Archive::open(&path).map_err(|source| Error::Archive {
        archive: IMGCG,
        source,
    })?;
    let mut original = |id: u32| -> Result<pt2::Image, Error> {
        let bytes = archive.read(id).map_err(|source| Error::Archive {
            archive: IMGCG,
            source,
        })?;
        pt2::Image::decode(&bytes).map_err(|source| Error::Image { id, source })
    };
    let face = Face::literata()?;
    for id in texts.ids() {
        if let Some(ch) = face.missing(texts.get(id)?) {
            let text = texts.name(id);
            return Err(Error::MissingGlyph { text, ch });
        }
    }
    let logo = {
        let (id, x, y, width, height) = LOGO;
        let tail = original(id)?;
        let canvas = Rgba::from_bytes(
            usize::from(tail.width),
            usize::from(tail.height),
            &tail.to_rgba(),
        );
        canvas.crop_padded(as_i64(x), as_i64(y), width, height)
    };

    let mut rolls = Vec::with_capacity(SHEET_ROLLS.len());
    for sheets in &SHEET_ROLLS {
        let tail = original(sheets.tail)?;
        let content_end = 2 * SHEET_HEIGHT + content_bottom(&tail, sheets.tail)?;
        let entries = credits::entries(sheets.name, texts)?;
        let (first, rest) = split(&entries);
        rolls.push((sheets, first, rest, content_end));
    }
    let metrics = (MIN_PITCH..=VITA_PITCH)
        .rev()
        .map(|pitch| Metrics::new(&face, pitch, &rolls, logo.height))
        .find(|metrics| {
            rolls.iter().all(|(_, first, rest, end)| {
                metrics.height(first) + metrics.gap <= SHEET_HEIGHT
                    && SHEET_HEIGHT + metrics.height(rest) <= *end
            })
        })
        .ok_or(Error::TooLong)?;

    let mut images = Vec::new();
    let mut movie_roll = None;
    for (sheets, first, rest, _) in &rolls {
        let mut stack = Rgba::new(SHEET_WIDTH, STACK_HEIGHT);
        let first_top = SHEET_HEIGHT - metrics.gap - metrics.height(first);
        metrics.draw(&face, &mut stack, first, first_top, &logo, sheets.name)?;
        metrics.draw(&face, &mut stack, rest, SHEET_HEIGHT, &logo, sheets.name)?;

        let cut =
            |top: usize, height: usize| stack.crop_padded(0, as_i64(top), SHEET_WIDTH, height);
        for &id in sheets.firsts {
            images.push(credit_image(id, original(id)?, &cut(0, SHEET_HEIGHT))?);
        }
        images.push(credit_image(
            sheets.second,
            original(sheets.second)?,
            &cut(SHEET_HEIGHT, SHEET_HEIGHT),
        )?);
        images.push(credit_image(
            sheets.tail,
            original(sheets.tail)?,
            &cut(2 * SHEET_HEIGHT, TAIL_HEIGHT),
        )?);
        if sheets.name == "sr_als_name" {
            movie_roll = Some(stack);
        }
    }

    let mut cards = Vec::with_capacity(CARDS.len());
    for (name, id) in CARDS {
        let card_original = original(id)?;
        let card = draw_card(
            &face,
            &credits::entries(name, texts)?,
            usize::from(card_original.width),
            usize::from(card_original.height),
            name,
        )?;
        images.push(credit_image(id, card_original, &card)?);
        cards.push(card);
    }
    Ok(Credits {
        images,
        roll: movie_roll.ok_or(Error::TooLong)?,
        cards,
        pitch: metrics.pitch,
    })
}

/// The entries before and after the break, with gaps only between blocks.
fn split<'a>(entries: &[Entry<'a>]) -> (Vec<Entry<'a>>, Vec<Entry<'a>>) {
    let end = entries
        .iter()
        .position(|entry| *entry == Entry::Break)
        .unwrap_or(entries.len());
    let rest = entries.get(end + 1..).unwrap_or_default();
    (tidy(&entries[..end]), tidy(rest))
}

fn tidy<'a>(entries: &[Entry<'a>]) -> Vec<Entry<'a>> {
    let mut tidied: Vec<Entry<'_>> = Vec::with_capacity(entries.len());
    for &entry in entries {
        let after_gap = tidied.last().is_none_or(|last| *last == Entry::Gap);
        if entry == Entry::Gap && after_gap {
            continue;
        }
        tidied.push(entry);
    }
    if tidied.last() == Some(&Entry::Gap) {
        tidied.pop();
    }
    tidied
}

/// One past the last row of `image` with ink.
fn content_bottom(image: &pt2::Image, id: u32) -> Result<usize, Error> {
    let canvas = Rgba::from_bytes(
        usize::from(image.width),
        usize::from(image.height),
        &image.to_rgba(),
    );
    let (_, y, _, height) = canvas.opaque_bounds().ok_or(Error::Layout {
        id,
        reason: "the original sheet is empty",
    })?;
    Ok(y + height)
}

/// Sizes of the roll layout at one line pitch.
struct Metrics {
    pitch: usize,
    gap: usize,
    em: f32,
    /// From a line's top to its baseline.
    baseline: f32,
    /// Where song credits' names start.
    split_left: f32,
    /// Where each of the three name columns starts.
    columns: [f32; 3],
    logo_height: usize,
}

impl Metrics {
    fn new(
        face: &Face,
        pitch: usize,
        rolls: &[(&SheetRoll, Vec<Entry<'_>>, Vec<Entry<'_>>, usize)],
        logo_height: usize,
    ) -> Self {
        let pitch_px = to_f32(pitch);
        let em = pitch_px * EM_PER_PITCH;
        let all = || {
            rolls
                .iter()
                .flat_map(|(_, first, rest, _)| first.iter().chain(rest))
        };
        let widest_sub = all()
            .filter_map(|entry| match entry {
                Entry::Pair {
                    name: Name::Split(sub, _),
                    ..
                } => Some(face.width(sub, em)),
                _ => None,
            })
            .fold(0.0, f32::max);
        let widest_column = all()
            .filter_map(|entry| match entry {
                Entry::Row(names) => Some(names.iter().map(|name| face.width(name, em))),
                _ => None,
            })
            .flatten()
            .fold(0.0, f32::max);
        let column = widest_column + em;
        let left = CENTRE - 3.0f32.mul_add(column, -em) / 2.0;
        Self {
            pitch,
            gap: (pitch * VITA_GAP).div_ceil(VITA_PITCH),
            em,
            baseline: f32::midpoint(pitch_px, face.cap_height(em)).round(),
            split_left: em.mul_add(0.8, f32::from(NAME_LEFT) + widest_sub),
            columns: [left, left + column, 2.0f32.mul_add(column, left)],
            logo_height,
        }
    }

    fn advance(&self, entry: &Entry<'_>) -> usize {
        match entry {
            Entry::Gap => self.gap,
            Entry::Break => 0,
            Entry::Pair {
                name: Name::Logo, ..
            } => self.logo_height.max(self.pitch) + self.gap / 2,
            Entry::Heading(_) | Entry::Pair { .. } | Entry::Row(_) => self.pitch,
        }
    }

    fn height(&self, entries: &[Entry<'_>]) -> usize {
        entries.iter().map(|entry| self.advance(entry)).sum()
    }

    /// Draws `entries` from row `top` down, checking that every text fits the sheet.
    fn draw(
        &self,
        face: &Face,
        canvas: &mut Rgba,
        entries: &[Entry<'_>],
        top: usize,
        logo: &Rgba,
        roll: &'static str,
    ) -> Result<(), Error> {
        let mut y = top;
        for entry in entries {
            let baseline = to_f32(y) + self.baseline;
            let mut text = |text: &str, x: f32| -> Result<(), Error> {
                let width = face.width(text, self.em);
                if x < MARGIN || x + width > to_f32(SHEET_WIDTH) - MARGIN {
                    return Err(Error::Overflow {
                        roll,
                        text: text.to_owned(),
                    });
                }
                face.draw(canvas, text, x, baseline, self.em);
                Ok(())
            };
            match *entry {
                Entry::Heading(heading) => {
                    text(heading, CENTRE - face.width(heading, self.em) / 2.0)?;
                }
                Entry::Pair { role, name } => {
                    if !role.is_empty() {
                        text(role, ROLE_RIGHT - face.width(role, self.em))?;
                    }
                    match name {
                        Name::Text("") => {}
                        Name::Text(name) => text(name, f32::from(NAME_LEFT))?,
                        Name::Split(sub, name) => {
                            text(sub, f32::from(NAME_LEFT))?;
                            text(name, self.split_left)?;
                        }
                        Name::Logo => over(canvas, logo, usize::from(NAME_LEFT), y),
                    }
                }
                Entry::Row(names) => {
                    for (name, x) in names.into_iter().zip(self.columns) {
                        text(name, x)?;
                    }
                }
                Entry::Gap | Entry::Break => {}
            }
            y += self.advance(entry);
        }
        Ok(())
    }
}

/// A title card: the role, then one name per line in a second column, as large as fits.
fn draw_card(
    face: &Face,
    entries: &[Entry<'_>],
    width: usize,
    height: usize,
    card: &'static str,
) -> Result<Rgba, Error> {
    let lines: Vec<(&str, &str)> = entries
        .iter()
        .filter_map(|entry| match entry {
            Entry::Pair {
                role,
                name: Name::Text(name),
            } => Some((*role, *name)),
            _ => None,
        })
        .collect();
    let Some(&(role, _)) = lines.first() else {
        return Err(Error::Overflow {
            roll: card,
            text: String::new(),
        });
    };
    // Widths grow linearly with the glyph size, so measure at 1 px per em and scale.
    let unit_role = face.width(role, 1.0);
    let unit_names = lines
        .iter()
        .map(|(_, name)| face.width(name, 1.0))
        .fold(0.0, f32::max);
    let room = 2.0f32.mul_add(-CARD_PAD, to_f32(width));
    let em = CARD_MAX_EM
        .min(room / (unit_role + 0.8 + unit_names))
        .floor();
    let pitch = to_f32(height / lines.len());
    if em < 8.0 || pitch < em {
        return Err(Error::Overflow {
            roll: card,
            text: role.to_owned(),
        });
    }
    let baseline = f32::midpoint(pitch, face.cap_height(em)).round();
    let names_left = (unit_role + 0.8).mul_add(em, CARD_PAD).round();
    let mut canvas = Rgba::new(width, height);
    for (line, (role, name)) in lines.iter().enumerate() {
        let y = to_f32(line).mul_add(pitch, baseline);
        face.draw(&mut canvas, role, CARD_PAD, y, em);
        face.draw(&mut canvas, name, names_left, y, em);
    }
    Ok(canvas)
}

/// Lays `piece` over `canvas` with its top-left corner at (`x`, `y`), clipped to the canvas.
fn over(canvas: &mut Rgba, piece: &Rgba, x: usize, y: usize) {
    for row in 0..piece.height {
        let Some(target_row) = (y + row < canvas.height).then_some(y + row) else {
            break;
        };
        for column in 0..piece.width.min(canvas.width.saturating_sub(x)) {
            let source = piece.pixels[row * piece.width + column];
            let target = &mut canvas.pixels[target_row * canvas.width + x + column];
            let top = f32::from(source[3]) / 255.0;
            let below = f32::from(target[3]) / 255.0;
            let alpha = below.mul_add(1.0 - top, top);
            if alpha <= 0.0 {
                continue;
            }
            for channel in 0..3 {
                let value = f32::from(source[channel])
                    .mul_add(top, f32::from(target[channel]) * below * (1.0 - top))
                    / alpha;
                target[channel] = crate::text::to_byte(value);
            }
            target[3] = crate::text::to_byte(alpha * 255.0);
        }
    }
}

/// The original's header with `canvas` as its pixels, as the image pipeline writes them: whole-
/// image bounds stay whole, and tight bounds are recomputed.
fn credit_image(id: u32, original: pt2::Image, canvas: &Rgba) -> Result<CreditImage, Error> {
    let layout = |reason| Error::Layout { id, reason };
    if !matches!(original.pixels, pt2::Pixels::Rgba(_)) {
        return Err(layout("the original isn't an RGBA image"));
    }
    let size = (usize::from(original.width), usize::from(original.height));
    if size != (canvas.width, canvas.height)
        || (original.image_width, original.image_height) != (original.width, original.height)
    {
        return Err(layout("the original's size differs from the drawn image"));
    }
    let full = pt2::Rect {
        x: 0,
        y: 0,
        width: original.width,
        height: original.height,
    };
    let bounds = if original.bounds == full {
        full
    } else {
        let (x, y, width, height) = canvas
            .opaque_bounds()
            .ok_or_else(|| layout("the drawn image is empty"))?;
        let narrow = |value: usize| u16::try_from(value).map_err(|_| layout("bounds overflow"));
        pt2::Rect {
            x: narrow(x)?,
            y: narrow(y)?,
            width: narrow(width)?,
            height: narrow(height)?,
        }
    };
    let image = pt2::Image {
        bounds,
        pixels: pt2::Pixels::Rgba(canvas.to_bytes()),
        ..original.clone()
    };
    Ok(CreditImage {
        id,
        original,
        image,
    })
}

fn as_i64(value: usize) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}
