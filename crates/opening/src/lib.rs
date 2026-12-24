//! The English name cards of the CLANNAD Vita opening movie.
//!
//! The opening, `op00.mp4`, is built from Steam's karaoke `op00_kfx.wmv`. Eight times it shows a
//! character's name in black kanji over a white band, with the name romanised in large outlined
//! letters behind them. This crate replaces each name's kanji with the translation's name, or
//! else Steam's English for it, and keeps the romanised letters.
//!
//! The band behind the kanji is rebuilt, not painted over: its layers pan at steady speeds while
//! the kanji hold still, so what the kanji cover in one frame shows in others (`solve`). The
//! patcher scans the movie once into a [`Capture`], then hands every frame of the encode to
//! [`Cards::draw`]. `docs/technical.md#the-opening-name-cards` explains the method.

mod card;
mod cards;
mod names;
mod solve;
mod text;

use std::path::{Path, PathBuf};

pub use names::Kanji;
use translation::{Place, Problem, Texts};

/// The Vita movie's frame count, 152.352 s at 29.97 fps.
pub const FRAME_COUNT: usize = 4566;

/// The libavfilter chain from Steam's `op00_kfx.wmv` to the Vita opening's frames.
///
/// From `docs/technical.md#the-opening`: `fps` before `trim`, so frame n is the Vita's frame n, and
/// the crop that keeps the Vita's framing of the 1280 × 720 master. Both sides are BT.709 limited
/// range.
pub const FILTERS: &str = "fps=30000/1001,trim=end_frame=4566,setpts=PTS-STARTPTS,\
                           crop=1264:716:8:2,\
                           scale=960:544:flags=lanczos+accurate_rnd+full_chroma_int,setsar=1,\
                           format=yuv420p,\
                           setparams=color_primaries=bt709:color_trc=bt709:colorspace=bt709:\
                           range=tv";

/// The movie frame's width and height.
pub const WIDTH: usize = 960;
pub const HEIGHT: usize = 544;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{}: {source}", path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("Seen.txt: {0}")]
    Script(#[from] reallive::Error),
    #[error("Steam's script has no English for {family} {given}")]
    Name {
        family: &'static str,
        given: &'static str,
    },
    #[error("the bundled font doesn't load")]
    Font,
    /// What the translator has to fix, all of it.
    #[error("the name cards have {} problems", .0.len())]
    Problems(Vec<Problem>),
    #[error("the movie frame isn't 960 × 544 YUV 4:2:0")]
    FrameSize,
}

/// The cards' Japanese names, in the order they show.
#[must_use]
pub fn kanji() -> Vec<Kanji> {
    cards::CARDS.iter().map(|card| card.kanji).collect()
}

/// The name on each card, in the order they show: the one `own` gives it, or else Steam's
/// English from the player's Steam folder. `own` is the `opening_cards` section of
/// `translation.json`.
///
/// # Errors
///
/// When `Gameexe.ini` or `Seen.txt` can't be read or lacks a name, and with every name that has a
/// letter the font lacks or doesn't fit the frame.
pub fn names(steam: &Path, own: &Texts) -> Result<Vec<String>, Error> {
    let steam = names::english(steam, &kanji())?;
    let mut names = Vec::new();
    let mut problems = Vec::new();
    for (card, steam) in cards::CARDS.iter().zip(steam) {
        let name = own.own(card.id).map_or(steam, str::to_owned);
        for what in text::check(&name, card.anchor)? {
            let place = Place::json(own.name(card.id));
            problems.push(Problem::of_text(place, &name, &what));
        }
        names.push(name);
    }
    if problems.is_empty() {
        Ok(names)
    } else {
        Err(Error::Problems(problems))
    }
}

/// The cards' bands, gathered while the movie is scanned frame by frame.
pub struct Capture {
    cards: Vec<card::Capture>,
}

impl Default for Capture {
    fn default() -> Self {
        Self::new()
    }
}

impl Capture {
    #[must_use]
    pub fn new() -> Self {
        Self {
            cards: cards::CARDS
                .iter()
                .copied()
                .map(card::Capture::new)
                .collect(),
        }
    }

    /// Keeps what the cards need of movie frame `index`: its Y, Cb and Cr planes, each packed
    /// row after row.
    ///
    /// # Errors
    ///
    /// When the planes aren't a 960 × 544 frame's.
    pub fn add(&mut self, index: usize, planes: [&[u8]; 3]) -> Result<(), Error> {
        check_size(planes.map(<[u8]>::len))?;
        for card in &mut self.cards {
            card.add(index, planes);
        }
        Ok(())
    }

    /// Rebuilds each card's band and lays out its English name from `names`, in card order.
    ///
    /// # Errors
    ///
    /// When the font doesn't load.
    pub fn finish(self, names: &[String]) -> Result<Cards, Error> {
        let cards = self
            .cards
            .iter()
            .zip(names)
            .map(|(capture, name)| card::Drawn::new(capture, name))
            .collect::<Result<_, _>>()?;
        Ok(Cards { cards })
    }
}

/// The cards, ready to draw over the movie's frames.
pub struct Cards {
    cards: Vec<card::Drawn>,
}

impl Cards {
    /// For each card, how strongly each kanji shows in each frame from its first kanji to its
    /// exit, and how strongly the whole card shows in each exit frame. The English follows both.
    #[must_use]
    pub fn strengths(&self) -> Vec<(&[Vec<f64>], &[f64])> {
        self.cards.iter().map(card::Drawn::strengths).collect()
    }

    /// Replaces the kanji of any card in movie frame `index` with the English. Frames without a
    /// card stay as they are.
    ///
    /// # Errors
    ///
    /// When the planes aren't a 960 × 544 frame's.
    pub fn draw(&self, index: usize, planes: [&mut [u8]; 3]) -> Result<(), Error> {
        check_size(std::array::from_fn(|plane| planes[plane].len()))?;
        let [luma, blue, red] = planes;
        for card in self.cards.iter().filter(|card| card.covers(index)) {
            card.draw(index, [&mut *luma, &mut *blue, &mut *red]);
        }
        Ok(())
    }
}

fn check_size(lengths: [usize; 3]) -> Result<(), Error> {
    let chroma = (WIDTH / 2) * (HEIGHT / 2);
    if lengths == [WIDTH * HEIGHT, chroma, chroma] {
        Ok(())
    } else {
        Err(Error::FrameSize)
    }
}
