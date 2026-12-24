//! Where and when the eight name cards show, measured on the opening's frames
//! (`docs/technical.md#the-opening-name-cards`). Frame numbers count from the opening's first
//! frame.
//!
//! Every card lies in the white band across the top of the frame. Its layers, bottom to top: the
//! shot behind the band, which pans sideways, the large outlined romanised name, which slides
//! left at a steady speed, the character, which holds still, and the black kanji with their
//! drop shadow, which hold still too.

use crate::names::Kanji;

/// The band rows the cards' kanji and lettering lie in, above the line closing the band. The
/// karaoke lyric line sits above them.
pub const BAND: (usize, usize) = (42, 134);

/// Horizontal motion in 1/65536 pixel per frame: positive is rightwards.
pub type Speed = i64;

/// The outlined romanised lettering slides left at the same speed on every card.
pub const LETTERING: Speed = -108_408;

/// One horizontally panning layer of a card's band.
#[derive(Debug, Clone, Copy)]
pub struct Layer {
    pub speed: Speed,
    /// Whether the layer's strength changes from frame to frame (a fade or crossfade) and has to
    /// be measured, or stays whole.
    pub fades: bool,
    /// Whether the layer is lettering over the shot, which is empty where it has no strokes.
    pub overlay: bool,
    /// Whether the layer is one even level across the row, as white is.
    pub flat: bool,
}

/// The shot behind the band, panning at `speed`.
pub const fn shot(speed: Speed) -> Layer {
    Layer {
        speed,
        fades: false,
        overlay: false,
        flat: false,
    }
}

/// A shot that fades or crossfades during the card.
pub const fn fading_shot(speed: Speed) -> Layer {
    Layer {
        speed,
        fades: true,
        overlay: false,
        flat: false,
    }
}

/// The romanised lettering, which fades in with the card.
pub const ROMAJI: Layer = Layer {
    speed: LETTERING,
    fades: true,
    overlay: true,
    flat: false,
};

/// White that the shot fades in from: one level, which the kanji can't hide.
pub const WHITE: Layer = Layer {
    speed: 0,
    fades: true,
    overlay: false,
    flat: true,
};

/// How a card leaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    /// The whole frame crossfades into the next shot, so the band behind the card stops being
    /// known when the crossfade starts.
    Shot,
    /// The card's layers fade out over the band, which stays.
    Layer,
}

/// Which edge of the kanji the English lines up with, by its column: the kanji's first one, or the
/// one after their last.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Anchor {
    Left(usize),
    Right(usize),
}

#[derive(Debug, Clone, Copy)]
pub struct Card {
    /// The name's ID in the `opening_cards` section of `translation.json`.
    pub id: &'static str,
    pub kanji: Kanji,
    /// The frames the band is modelled from, first and last.
    pub fit: (usize, usize),
    pub layers: &'static [Layer],
    /// The first frame any kanji show, and the first with all of them whole.
    pub kanji_in: (usize, usize),
    /// The first frame of the exit, and the first frame with no kanji left.
    pub exit: (usize, usize),
    pub how_it_exits: Exit,
    /// The columns the kanji and their shadow lie in.
    pub columns: (usize, usize),
    /// The columns the character covers in the band.
    pub character: (usize, usize),
    pub anchor: Anchor,
}

const FURUKAWA: Kanji = Kanji {
    family: "古河",
    given: "渚",
};

pub const CARDS: [Card; 8] = [
    Card {
        id: "nagisa_furukawa",
        kanji: FURUKAWA,
        fit: (1286, 1360),
        layers: &[shot(105_637), ROMAJI],
        kanji_in: (1289, 1317),
        exit: (1360, 1374),
        how_it_exits: Exit::Shot,
        columns: (170, 385),
        character: (560, 960),
        anchor: Anchor::Left(195),
    },
    Card {
        id: "kyou_fujibayashi",
        kanji: Kanji {
            family: "藤林",
            given: "杏",
        },
        fit: (1484, 1554),
        layers: &[shot(105_165), ROMAJI],
        kanji_in: (1488, 1532),
        exit: (1554, 1572),
        how_it_exits: Exit::Shot,
        columns: (590, 800),
        character: (130, 380),
        anchor: Anchor::Right(770),
    },
    Card {
        id: "kotomi_ichinose",
        kanji: Kanji {
            family: "一ノ瀬",
            given: "ことみ",
        },
        fit: (1682, 1759),
        layers: &[shot(105_637), ROMAJI],
        kanji_in: (1688, 1722),
        exit: (1759, 1788),
        how_it_exits: Exit::Shot,
        columns: (90, 440),
        character: (580, 960),
        anchor: Anchor::Left(115),
    },
    Card {
        id: "fuko_ibuki",
        kanji: Kanji {
            family: "伊吹",
            given: "風子",
        },
        fit: (2675, 2749),
        layers: &[shot(105_663), ROMAJI],
        kanji_in: (2681, 2709),
        exit: (2749, 2763),
        how_it_exits: Exit::Shot,
        columns: (140, 400),
        character: (540, 960),
        anchor: Anchor::Left(162),
    },
    Card {
        id: "tomoyo_sakagami",
        kanji: Kanji {
            family: "坂上",
            given: "智代",
        },
        fit: (2873, 2947),
        layers: &[shot(105_545), ROMAJI],
        kanji_in: (2879, 2907),
        exit: (2947, 2959),
        how_it_exits: Exit::Shot,
        columns: (560, 820),
        character: (90, 350),
        anchor: Anchor::Right(794),
    },
    Card {
        id: "yukine_miyazawa",
        kanji: Kanji {
            family: "宮沢",
            given: "有紀寧",
        },
        fit: (3001, 3092),
        layers: &[fading_shot(101_489), ROMAJI, WHITE],
        kanji_in: (3001, 3033),
        exit: (3068, 3092),
        how_it_exits: Exit::Layer,
        columns: (110, 410),
        character: (570, 960),
        anchor: Anchor::Left(127),
    },
    Card {
        id: "ryou_fujibayashi",
        kanji: Kanji {
            family: "藤林",
            given: "椋",
        },
        fit: (3090, 3183),
        layers: &[shot(101_463), ROMAJI],
        kanji_in: (3093, 3120),
        exit: (3160, 3184),
        how_it_exits: Exit::Layer,
        columns: (590, 800),
        character: (160, 390),
        anchor: Anchor::Right(777),
    },
    Card {
        id: "youhei_sunohara",
        kanji: Kanji {
            family: "春原",
            given: "陽平",
        },
        fit: (3184, 3294),
        layers: &[fading_shot(101_463), fading_shot(96_993), ROMAJI],
        kanji_in: (3192, 3214),
        exit: (3260, 3284),
        how_it_exits: Exit::Layer,
        columns: (130, 390),
        character: (580, 960),
        anchor: Anchor::Left(156),
    },
];
