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

use images::{Rgba, to_f32, to_usize};
use translation::{Place, Problem, Texts, too_wide};

use crate::credits::{self, Entry, Name, Text};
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
/// The smallest glyph size that is still easy to read. The shipped English goes down to 14 px, on a
/// card that its role and name fill.
const CARD_MIN_EM: f32 = 12.0;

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
/// When `imgcg` doesn't read, `texts` lacks a text of the credits list or an original isn't the RGBA
/// image expected. Texts with a letter the font lacks, or too wide for their place, are told all at
/// once.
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
    let mut problems = Vec::new();
    for id in texts.ids() {
        let text = texts.get(id)?;
        if let Some(letters) = face.missing(text) {
            let what = format!("has {letters}, which the credits' font lacks.");
            problems.push(Problem::of_text(Place::json(texts.name(id)), text, &what));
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
    let widths = metrics.too_wide(&face, &rolls);
    problems.extend(widths.into_iter().map(|wide| wide.problem(texts)));

    let mut images = Vec::new();
    let mut movie_roll = None;
    for (sheets, first, rest, _) in &rolls {
        let mut stack = Rgba::new(SHEET_WIDTH, STACK_HEIGHT);
        let first_top = SHEET_HEIGHT - metrics.gap - metrics.height(first);
        metrics.draw(&face, &mut stack, first, first_top, &logo);
        metrics.draw(&face, &mut stack, rest, SHEET_HEIGHT, &logo);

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
        let entries = credits::entries(name, texts)?;
        let size = (
            usize::from(card_original.width),
            usize::from(card_original.height),
        );
        let layout = CardLayout::new(&face, &entries, size).ok_or(Error::NoName(name))?;
        problems.extend(layout.too_wide().map(|wide| wide.problem(texts)));
        let card = layout.draw(&face);
        images.push(credit_image(id, card_original, &card)?);
        cards.push(card);
    }
    if !problems.is_empty() {
        return Err(Error::Problems(problems));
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
                } => Some(face.width(sub.text, em)),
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

    /// The texts of `rolls` that run past their place on the sheet. The names people and companies
    /// go by are the list's own and fit.
    fn too_wide<'a>(
        &self,
        face: &Face,
        rolls: &[(&SheetRoll, Vec<Entry<'a>>, Vec<Entry<'a>>, usize)],
    ) -> Vec<TooWide<'a>> {
        let entries = || {
            rolls
                .iter()
                .flat_map(|(_, first, rest, _)| first.iter().chain(rest))
        };
        let right = to_f32(SHEET_WIDTH) - MARGIN;
        let name_room = right - f32::from(NAME_LEFT);
        let widest_split_name = entries()
            .filter_map(|entry| match entry {
                Entry::Pair {
                    name: Name::Split(_, name),
                    ..
                } => Some(face.width(name.text, self.em)),
                _ => None,
            })
            .fold(0.0, f32::max);
        let sub_room = self.em.mul_add(-0.8, name_room - widest_split_name);
        entries()
            .flat_map(|entry| match *entry {
                Entry::Heading(heading) => vec![(heading, right - MARGIN)],
                Entry::Pair { role, name } => {
                    let mut texts = vec![(role, ROLE_RIGHT - MARGIN)];
                    match name {
                        Name::Text(name) => texts.push((name, name_room)),
                        Name::Split(sub, _) => texts.push((sub, sub_room)),
                        Name::Logo => {}
                    }
                    texts
                }
                Entry::Row(_) | Entry::Gap | Entry::Break => Vec::new(),
            })
            .filter_map(|(text, room)| {
                TooWide::new(
                    text,
                    "in the staff roll",
                    face.width(text.text, self.em),
                    room,
                )
            })
            .collect()
    }

    /// Draws `entries` from row `top` down.
    fn draw(&self, face: &Face, canvas: &mut Rgba, entries: &[Entry<'_>], top: usize, logo: &Rgba) {
        let mut y = top;
        for entry in entries {
            let baseline = to_f32(y) + self.baseline;
            let mut text = |text: &str, x: f32| face.draw(canvas, text, x, baseline, self.em);
            match *entry {
                Entry::Heading(Text { text: heading, .. }) => {
                    text(heading, CENTRE - face.width(heading, self.em) / 2.0);
                }
                Entry::Pair { role, name } => {
                    text(role.text, ROLE_RIGHT - face.width(role.text, self.em));
                    match name {
                        Name::Text(name) => text(name.text, f32::from(NAME_LEFT)),
                        Name::Split(sub, name) => {
                            text(sub.text, f32::from(NAME_LEFT));
                            text(name.text, self.split_left);
                        }
                        Name::Logo => over(canvas, logo, usize::from(NAME_LEFT), y),
                    }
                }
                Entry::Row(names) => {
                    for (name, x) in names.into_iter().zip(self.columns) {
                        text(name, x);
                    }
                }
                Entry::Gap | Entry::Break => {}
            }
            y += self.advance(entry);
        }
    }
}

/// A text that is wider than its place.
struct TooWide<'a> {
    text: Text<'a>,
    /// Where it shows, to follow the quoted text.
    shown: &'static str,
    width: usize,
    room: usize,
}

impl<'a> TooWide<'a> {
    /// `None` when the text fits, or is one the translator can't change.
    fn new(text: Text<'a>, shown: &'static str, width: f32, room: f32) -> Option<Self> {
        (width > room && text.id.is_some()).then(|| Self {
            text,
            shown,
            width: to_usize(width.ceil()),
            room: to_usize(room),
        })
    }

    fn problem(&self, texts: &Texts) -> Problem {
        let Text { text, id } = self.text;
        let place = Place::json(texts.name(id.unwrap_or_default()));
        let too_wide = too_wide(text, self.width, self.room);
        Problem::of_text(place, text, &format!("{} {too_wide}", self.shown))
    }
}

/// A title card: the role, then one name per line in a second column, as large as fits.
struct CardLayout<'a> {
    role: Text<'a>,
    names: Vec<&'a str>,
    size: (usize, usize),
    /// Widths at 1 px per em, which grow linearly with the glyph size.
    unit_role: f32,
    unit_names: f32,
    em: f32,
}

impl<'a> CardLayout<'a> {
    /// `None` when `entries` hold no name.
    fn new(face: &Face, entries: &[Entry<'a>], size: (usize, usize)) -> Option<Self> {
        let mut role = None;
        let mut names = Vec::new();
        for entry in entries {
            if let Entry::Pair {
                role: text,
                name: Name::Text(name),
            } = entry
            {
                role.get_or_insert(*text);
                names.push(name.text);
            }
        }
        let role = role?;
        let unit_role = face.width(role.text, 1.0);
        let unit_names = names
            .iter()
            .map(|name| face.width(name, 1.0))
            .fold(0.0, f32::max);
        let em = CARD_MAX_EM
            .min(card_room(size) / (unit_role + 0.8 + unit_names))
            .floor();
        Some(Self {
            role,
            names,
            size,
            unit_role,
            unit_names,
            em,
        })
    }

    /// The role, when the card would be drawn smaller than [`CARD_MIN_EM`] for it.
    fn too_wide(&self) -> Option<TooWide<'a>> {
        if self.em >= CARD_MIN_EM {
            return None;
        }
        let room = (self.unit_names + 0.8).mul_add(-CARD_MIN_EM, card_room(self.size));
        TooWide::new(
            self.role,
            "on its title card",
            self.unit_role * CARD_MIN_EM,
            room,
        )
    }

    fn draw(&self, face: &Face) -> Rgba {
        let (width, height) = self.size;
        let pitch = to_f32(height / self.names.len());
        let baseline = f32::midpoint(pitch, face.cap_height(self.em)).round();
        let names_left = (self.unit_role + 0.8).mul_add(self.em, CARD_PAD).round();
        let mut canvas = Rgba::new(width, height);
        face.draw(&mut canvas, self.role.text, CARD_PAD, baseline, self.em);
        for (line, name) in self.names.iter().enumerate() {
            let y = to_f32(line).mul_add(pitch, baseline);
            face.draw(&mut canvas, name, names_left, y, self.em);
        }
        canvas
    }
}

/// The width a card's texts may take.
fn card_room((width, _): (usize, usize)) -> f32 {
    2.0f32.mul_add(-CARD_PAD, to_f32(width))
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
