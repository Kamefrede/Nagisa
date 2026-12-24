//! The Dangopedia page's art, built from Steam's own page art at patch time.
//!
//! Steam's page is 1280×960. The Vita's is 960×544, so the art is scaled by Steam's 0.75 and the
//! band holding the list and entry panels is squashed to fit between the header and the bottom
//! bar. Two images go into `imgsys` under paths of our own:
//!
//! - [`PAGE_PATH`]: the page with every part that never changes: the logo, the panels, both
//!   checkboxes unticked, EXIT and the button hints, with the in-game button icons.
//! - [`PARTS_PATH`]: the parts the payload draws over it as the page changes, each in a cell of
//!   its own: the page tabs, plain and current, the two ticks, the "new!" badge, the row
//!   underline and the ▼ that marks more text below. Steam's tab states sit at different places
//!   in their cells, so a current tab can't be drawn over a plain one.
//!
//! `payload/page.c` places the parts with the same numbers: [`Cell`] for where they sit in the
//! parts image, and the `*_X`/`*_Y` constants for where the page shows them.

use std::collections::HashMap;
use std::path::Path;

use translation::Translation;

use crate::icon::{self, Icon};
use crate::raster::{Rgba, downscale, to_f64};
use crate::spec::{Align, Style, TextOptions, styles, used_styles};
use crate::text::{self, composite};
use crate::{Error, load_g00};

pub const PAGE_PATH: &str = "SYSCGVITA/dango_page.pt2";
pub const PARTS_PATH: &str = "SYSCGVITA/dango_parts.pt2";

const PAGE_WIDTH: usize = 960;
const PAGE_HEIGHT: usize = 544;
const PARTS_WIDTH: usize = 256;
const PARTS_HEIGHT: usize = 128;

/// Steam's art at the Vita's scale, as a fraction: 1280×960 becomes 960×720.
const STEAM_SCALE: (usize, usize) = (3, 4);
/// The bottom bar's parts are smaller still, so the button hints fit.
const BAR_SCALE: (usize, usize) = (13, 20);

/// Rows of the scaled background and where they go. The header keeps the logo whole, the band
/// holds the panels, and the bottom bar takes the rest.
const HEADER: Band = Band {
    from: 0,
    to: 104,
    at: 0,
    height: 104,
};
const PANELS: Band = Band {
    from: 146,
    to: 642,
    at: 104,
    height: 394,
};
const FOOTER: Band = Band {
    from: 674,
    to: 720,
    at: 498,
    height: 46,
};

/// Source rows `from..to` of the scaled background, drawn `height` tall from row `at`.
struct Band {
    from: usize,
    to: usize,
    at: usize,
    height: usize,
}

/// Where the page shows its parts, in page pixels.
pub const TABS_X: usize = 659;
pub const TABS_Y: usize = 57;
pub const TAB_PITCH: usize = 48;
pub const PAGES: usize = 5;
pub const HIGHLIGHT_X: usize = 14;
pub const NOTIFY_X: usize = 256;
pub const CHECKBOX_Y: usize = 506;
pub const EXIT_X: usize = 870;
pub const EXIT_Y: usize = 506;
const HINTS: (i64, i64, usize, usize) = (532, 498, 332, 46);
/// The page's texts in `images`, and its button hints. Their icons are the in-game button sprites,
/// as the Vita's own button hints show them.
pub const TEXTS: &str = "dangopedia_page";
pub const HINTS_TEXT: &str = "button_hints";
const HINT_STYLE: &str = "dango-hint";

/// A part's rectangle in the parts image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

const fn cell(x: usize, y: usize, width: usize, height: usize) -> Cell {
    Cell {
        x,
        y,
        width,
        height,
    }
}

/// The page tabs, plain and current: page `n`'s cells sit `n` × [`TAB_STEP`] to the right.
pub const TAB: Cell = cell(0, 0, 32, 23);
pub const CURRENT_TAB: Cell = cell(0, 25, 32, 23);
pub const TAB_STEP: usize = 34;
/// The ticked box of each checkbox: the left end of the checkbox in its ticked state.
pub const HIGHLIGHT_TICK: Cell = cell(0, 50, 28, 30);
pub const NOTIFY_TICK: Cell = cell(30, 50, 28, 30);
pub const NEW_BADGE: Cell = cell(60, 50, 36, 14);
pub const MORE_BELOW: Cell = cell(98, 50, 14, 9);
pub const UNDERLINE: Cell = cell(0, 82, 281, 19);

/// Steam's art for the page, by g00 name, with the region of each state it uses.
const BACKGROUND: &str = "MN_DANGO_BG";
const HIGHLIGHT: &str = "MN_DANGO_HL_TERMS";
const NOTIFY: &str = "MN_DANGO_NOTIF";
const UNDERLINE_ART: &str = "MN_DANGO_SELFRAME";
const NEW_ART: &str = "MN_SLB_NEW00";
const EXIT_ART: &str = "MN_SLB_BTN01";
const TAB_ART: [&str; PAGES] = [
    "MN_SLB_PAGE00",
    "MN_SLB_PAGE01",
    "MN_SLB_PAGE02",
    "MN_SLB_PAGE03",
    "MN_SLB_PAGE04",
];
const UNTICKED: usize = 0;
const TICKED: usize = 9;
const TAB_PLAIN: usize = 0;
const TAB_CURRENT: usize = 2;

/// Every Steam g00 the page is built from, for the patcher's checksums.
pub const STEAM_ART: [&str; 11] = [
    BACKGROUND,
    HIGHLIGHT,
    NOTIFY,
    UNDERLINE_ART,
    NEW_ART,
    EXIT_ART,
    TAB_ART[0],
    TAB_ART[1],
    TAB_ART[2],
    TAB_ART[3],
    TAB_ART[4],
];

/// The page's two images.
#[derive(Debug, Clone)]
pub struct Art {
    pub page: Rgba,
    pub parts: Rgba,
}

/// Builds the page's art from the Steam `CLANNAD` folder `steam_dir`, with the button icons of
/// the decrypted `PCSG00415` folder `vita_dir`.
///
/// # Errors
///
/// Fails when a g00 or icon image is missing or corrupt, or the button hints don't fit.
pub fn art(vita_dir: &Path, steam_dir: &Path, translation: &Translation) -> Result<Art, Error> {
    Ok(Art {
        page: page(vita_dir, steam_dir, translation)?,
        parts: parts(steam_dir)?,
    })
}

/// The `imgsys` image whose header the page's images copy: the name screen's background, a
/// 960×544 image the engine already draws.
const TEMPLATE: u32 = 0x02e5_1eff;

/// Builds the page's two images as `imgsys` files, by archive ID, from the decrypted
/// `PCSG00415` folder `vita_dir` and the Steam `CLANNAD` folder `steam_dir`.
///
/// # Errors
///
/// Fails when a file is missing or corrupt, or the button hints don't fit.
pub fn files(
    vita_dir: &Path,
    steam_dir: &Path,
    translation: &Translation,
) -> Result<[(u32, pt2::Image); 2], Error> {
    let art = art(vita_dir, steam_dir, translation)?;
    let template = crate::render::read_archive(&mut HashMap::new(), vita_dir, "imgsys", TEMPLATE)?;
    Ok([
        (
            tblpak::path_id(PAGE_PATH.as_bytes()),
            image(&art.page, &template),
        ),
        (
            tblpak::path_id(PARTS_PATH.as_bytes()),
            image(&art.parts, &template),
        ),
    ])
}

fn image(canvas: &Rgba, template: &pt2::Image) -> pt2::Image {
    let narrow = |value: usize| u16::try_from(value).unwrap_or(u16::MAX);
    let (width, height) = (narrow(canvas.width), narrow(canvas.height));
    pt2::Image {
        width,
        height,
        image_width: width,
        image_height: height,
        bounds: pt2::Rect {
            x: 0,
            y: 0,
            width,
            height,
        },
        tag: template.tag,
        filter: template.filter,
        palette: template.palette.clone(),
        pixels: pt2::Pixels::Rgba(canvas.to_bytes()),
    }
}

fn page(vita_dir: &Path, steam_dir: &Path, translation: &Translation) -> Result<Rgba, Error> {
    let background = load_g00(steam_dir, BACKGROUND)?;
    let scaled = scale(&background, STEAM_SCALE);
    let mut page = Rgba::new(PAGE_WIDTH, PAGE_HEIGHT);
    for band in [HEADER, PANELS, FOOTER] {
        let rows = scaled.crop_padded(0, to_i64(band.from), PAGE_WIDTH, band.to - band.from);
        page.paste(&downscale(&rows, PAGE_WIDTH, band.height), 0, band.at);
    }
    for (name, x) in [(HIGHLIGHT, HIGHLIGHT_X), (NOTIFY, NOTIFY_X)] {
        let checkbox = scale(&region(steam_dir, name, UNTICKED)?, BAR_SCALE);
        over(&mut page, &checkbox, x, CHECKBOX_Y);
    }
    let exit = scale(&region(steam_dir, EXIT_ART, 0)?, BAR_SCALE);
    over(&mut page, &exit, EXIT_X, EXIT_Y);
    hints(&mut page, &icon::load(vita_dir)?, translation)?;
    Ok(page)
}

fn parts(steam_dir: &Path) -> Result<Rgba, Error> {
    let mut parts = Rgba::new(PARTS_WIDTH, PARTS_HEIGHT);
    for (index, name) in TAB_ART.into_iter().enumerate() {
        for (state, first) in [(TAB_PLAIN, TAB), (TAB_CURRENT, CURRENT_TAB)] {
            let cell = Cell {
                x: first.x + TAB_STEP * index,
                ..first
            };
            let tab = region(steam_dir, name, state)?;
            put(&mut parts, &downscale(&tab, cell.width, cell.height), cell);
        }
    }
    for (name, cell) in [(HIGHLIGHT, HIGHLIGHT_TICK), (NOTIFY, NOTIFY_TICK)] {
        let ticked = scale(&region(steam_dir, name, TICKED)?, BAR_SCALE);
        put(
            &mut parts,
            &ticked.crop_padded(0, 0, cell.width, cell.height),
            cell,
        );
    }
    let badge = region(steam_dir, NEW_ART, 0)?;
    put(
        &mut parts,
        &downscale(&badge, NEW_BADGE.width, NEW_BADGE.height),
        NEW_BADGE,
    );
    let underline = region(steam_dir, UNDERLINE_ART, 0)?;
    put(
        &mut parts,
        &downscale(&underline, UNDERLINE.width, UNDERLINE.height),
        UNDERLINE,
    );
    put(&mut parts, &more_below(), MORE_BELOW);
    Ok(parts)
}

/// A downward triangle in the hints' cream, anti-aliased by sampling each pixel 4×4.
fn more_below() -> Rgba {
    const SAMPLES: usize = 4;
    const CREAM: [u8; 3] = [0xff, 0xf5, 0xe1];
    let (width, height) = (MORE_BELOW.width, MORE_BELOW.height);
    let mut arrow = Rgba::new(width, height);
    let (w, h) = (to_f64(width), to_f64(height));
    for (index, pixel) in arrow.pixels.iter_mut().enumerate() {
        let (x, y) = (index % width, index / width);
        let mut inside = 0;
        for sample in 0..SAMPLES * SAMPLES {
            let sx = to_f64(x) + (to_f64(sample % SAMPLES) + 0.5) / to_f64(SAMPLES);
            let sy = to_f64(y) + (to_f64(sample / SAMPLES) + 0.5) / to_f64(SAMPLES);
            let half = (w / 2.0) * (1.0 - sy / h);
            if (sx - w / 2.0).abs() <= half {
                inside += 1;
            }
        }
        let alpha = u8::try_from(inside * 255 / (SAMPLES * SAMPLES)).unwrap_or(u8::MAX);
        *pixel = [CREAM[0], CREAM[1], CREAM[2], alpha];
    }
    arrow
}

fn hints(page: &mut Rgba, icons: &[Icon], translation: &Translation) -> Result<(), Error> {
    let styles = styles()?;
    let layout = |reason| Error::Layout {
        archive: "imgsys",
        id: tblpak::path_id(PAGE_PATH.as_bytes()),
        reason,
    };
    let find = |name: &str| {
        styles
            .iter()
            .find(|style| style.name == name)
            .ok_or_else(|| layout("styles.tsv has no dango-hint style"))
    };
    let texts = translation.image(TEXTS)?;
    let used: Vec<&Style> = used_styles(HINT_STYLE, texts, HINTS_TEXT, &styles)?
        .into_iter()
        .map(find)
        .collect::<Result<_, _>>()?;
    let options = TextOptions {
        align: Align::Centre,
        wrap: false,
        top: false,
        rotate: 0.0,
    };
    let layer =
        text::draw(texts.get(HINTS_TEXT)?, &used, icons, options, HINTS).map_err(|source| {
            Error::Text {
                text: texts.name(HINTS_TEXT),
                source,
            }
        })?;
    composite(page, &layer, 0.0, HINTS);
    Ok(())
}

/// Region `index` of the sheet `name`, alone.
fn region(steam_dir: &Path, name: &'static str, index: usize) -> Result<Rgba, Error> {
    let path = steam_dir.join("g00").join(format!("{name}.g00"));
    let bytes = std::fs::read(&path).map_err(|source| Error::Io { path, source })?;
    let image =
        g00::G00::decode_region(&bytes, index).map_err(|source| Error::G00 { name, source })?;
    Ok(Rgba::from_bytes(
        usize::from(image.width),
        usize::from(image.height),
        &image.rgba,
    ))
}

fn scale(image: &Rgba, factor: (usize, usize)) -> Rgba {
    downscale(
        image,
        scaled_len(image.width, factor),
        scaled_len(image.height, factor),
    )
}

/// `len` times the fraction `factor`, rounded.
const fn scaled_len(len: usize, (numerator, denominator): (usize, usize)) -> usize {
    (len * numerator + denominator / 2) / denominator
}

/// Draws `piece` over `canvas` with its top-left corner at `(x, y)`, blending by alpha.
fn over(canvas: &mut Rgba, piece: &Rgba, x: usize, y: usize) {
    for row in 0..piece.height {
        for col in 0..piece.width {
            let [red, green, blue, alpha] = piece.pixels[row * piece.width + col];
            let alpha = f32::from(alpha) / 255.0;
            let colour = [red, green, blue].map(|channel| f32::from(channel) / 255.0 * alpha);
            text::over(
                &mut canvas.pixels[(y + row) * canvas.width + x + col],
                colour,
                alpha,
            );
        }
    }
}

/// Copies `piece` into its cell. `piece` is the cell's size.
fn put(canvas: &mut Rgba, piece: &Rgba, cell: Cell) {
    debug_assert_eq!((piece.width, piece.height), (cell.width, cell.height));
    canvas.paste(piece, cell.x, cell.y);
}

fn to_i64(value: usize) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}
