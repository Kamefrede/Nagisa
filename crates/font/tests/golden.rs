//! Golden tests over every font of the game, and a flow test that draws English into one.
//!
//! `CLANNADVITA_VITA_DIR` names the decrypted `PCSG00415` folder, and `CLANNADVITA_STEAM_DIR` the
//! Steam CLANNAD folder, whose bundled `dat/migmix-1m-regular.ttf` stands in for the TrueType
//! font. Without them these tests skip. Game data never enters the repo.

use std::path::{Path, PathBuf};

use font::{BASELINE, Fnt, Metrics, Pro, Rasteriser, Shadow, charmap};
use tblpak::Archive;

const VITA_DIR: &str = "CLANNADVITA_VITA_DIR";
const STEAM_DIR: &str = "CLANNADVITA_STEAM_DIR";
const FONTS: [&str; 4] = ["gothp32", "mgothp32", "minp32", "mdnp32"];
/// imgsys IDs of each font's `.fnt` and `.pro` copies, matched by content.
const IMGSYS_COPIES: [(u32, u32); 4] = [
    (0x3e3_a382, 0x75a_e8f1),
    (0x10d_f753, 0x5b4_bc20),
    (0x8f9_97cc, 0xc40_dcbf),
    (0x9b6_709b, 0xd0f_3be8),
];
/// The imgsys `.pro` whose advances are the widest of the four fonts, with zero bearings.
const WIDEST_PRO: u32 = 0x8f0_523c;
/// The 16 px two-layer font and the `.pro` that covers exactly its 3109 codes.
const SMALL_PAIR: (u32, u32) = (0xbab_a449, 0xf12_ef3a);
/// The em size the flow test draws at.
const EM: f32 = 27.0;

fn env_dir(test: &str, name: &str) -> Option<PathBuf> {
    let dir = std::env::var_os(name).map(PathBuf::from);
    if dir.is_none() {
        eprintln!("{test}: skipped, {name} is not set");
    }
    dir
}

fn read(path: &Path) -> Vec<u8> {
    std::fs::read(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn assert_round_trip(name: &str, fnt_bytes: &[u8], pro_bytes: &[u8]) -> (Fnt, Pro) {
    let fnt = Fnt::parse(fnt_bytes).unwrap_or_else(|error| panic!("{name}.fnt: {error}"));
    let pro = Pro::parse(pro_bytes).unwrap_or_else(|error| panic!("{name}.pro: {error}"));
    assert!(
        fnt.to_bytes() == fnt_bytes,
        "{name}.fnt re-encodes differently"
    );
    assert!(
        pro.to_bytes() == pro_bytes,
        "{name}.pro re-encodes differently"
    );
    let blank = Metrics::default();
    for &code in fnt.codes() {
        assert_ne!(
            pro.get(code),
            Some(blank),
            "{name}: {code:#06x} has no metrics"
        );
    }
    (fnt, pro)
}

#[test]
fn every_font_round_trips() {
    let Some(vita) = env_dir("every_font_round_trips", VITA_DIR) else {
        return;
    };
    let mut imgsys = Archive::open(&vita.join("imgsys.tbl")).unwrap();
    for (name, (fnt_id, pro_id)) in FONTS.into_iter().zip(IMGSYS_COPIES) {
        let fnt_bytes = read(&vita.join(format!("{name}.fnt")));
        let pro_bytes = read(&vita.join(format!("{name}.pro")));
        let (fnt, _) = assert_round_trip(name, &fnt_bytes, &pro_bytes);
        assert_eq!(fnt.cell(), (32, 32), "{name}");
        assert_eq!(fnt.codes().len(), 7120, "{name}");
        assert!(imgsys.read(fnt_id).unwrap() == fnt_bytes, "{name}.fnt copy");
        assert!(imgsys.read(pro_id).unwrap() == pro_bytes, "{name}.pro copy");
    }

    let widest = imgsys.read(WIDEST_PRO).unwrap();
    let widest_pro = Pro::parse(&widest).unwrap();
    assert!(widest_pro.to_bytes() == widest);

    let small_fnt = imgsys.read(SMALL_PAIR.0).unwrap();
    let small_pro = imgsys.read(SMALL_PAIR.1).unwrap();
    let (small, _) = assert_round_trip("16px", &small_fnt, &small_pro);
    assert_eq!(small.cell(), (16, 16));
}

#[test]
fn widest_pro_takes_the_widest_advance_of_the_four_fonts() {
    let Some(vita) = env_dir("widest_pro_takes_the_widest_advance", VITA_DIR) else {
        return;
    };
    let mut imgsys = Archive::open(&vita.join("imgsys.tbl")).unwrap();
    let widest = Pro::parse(&imgsys.read(WIDEST_PRO).unwrap()).unwrap();
    let fonts: Vec<(Fnt, Pro)> = FONTS
        .iter()
        .map(|name| {
            let fnt = Fnt::parse(&read(&vita.join(format!("{name}.fnt")))).unwrap();
            let pro = Pro::parse(&read(&vita.join(format!("{name}.pro")))).unwrap();
            (fnt, pro)
        })
        .collect();
    for &code in fonts[0].0.codes() {
        let advance = fonts
            .iter()
            .map(|(_, pro)| pro.get(code).unwrap().advance)
            .max()
            .unwrap();
        let expected = Metrics {
            left: 0,
            top: 0,
            advance,
        };
        assert_eq!(widest.get(code), Some(expected), "{code:#06x}");
    }
}

#[test]
fn english_glyphs_replace_only_their_codes() {
    let Some(vita) = env_dir("english_glyphs_replace_only_their_codes", VITA_DIR) else {
        return;
    };
    let Some(steam) = env_dir("english_glyphs_replace_only_their_codes", STEAM_DIR) else {
        return;
    };
    let original_fnt = Fnt::parse(&read(&vita.join("gothp32.fnt"))).unwrap();
    let original_pro = Pro::parse(&read(&vita.join("gothp32.pro"))).unwrap();
    let ttf = read(&steam.join("dat/migmix-1m-regular.ttf"));
    let rasteriser = Rasteriser::new(ttf, EM, Shadow::ORIGINAL).unwrap();

    let mut fnt = original_fnt.clone();
    let mut pro = original_pro.clone();
    font::build(&mut fnt, &mut pro, &rasteriser, charmap::CHARS).unwrap();
    let fnt = Fnt::parse(&fnt.to_bytes()).unwrap();
    let pro = Pro::parse(&pro.to_bytes()).unwrap();

    assert_eq!(fnt.codes(), original_fnt.codes());
    for &code in fnt.codes() {
        let drawn = charmap::CHARS.iter().any(|&(_, english)| english == code);
        let same_glyph = fnt.glyph(code) == original_fnt.glyph(code);
        let same_metrics = pro.get(code) == original_pro.get(code);
        if !drawn {
            assert!(same_glyph && same_metrics, "{code:#06x} changed");
        }
    }

    let a = charmap::code('A').unwrap();
    let glyph = fnt.glyph(a).unwrap();
    assert_ne!(Some(&glyph), original_fnt.glyph(a).as_ref());
    assert!(glyph.fill.contains(&15), "A has no solid ink");
    assert!(
        glyph.shadow.iter().any(|&level| level > 0),
        "A has no shadow"
    );
    for &(ch, code) in charmap::CHARS {
        let metrics = pro.get(code).unwrap();
        let step = i32::from(metrics.left) + i32::from(metrics.advance);
        assert_eq!(
            f64::from(step),
            f64::from(rasteriser.advance(ch).unwrap()).round(),
            "{ch:?}: the engine steps left + advance, which must be the font's advance"
        );
    }
    let space = pro.get(charmap::code(' ').unwrap()).unwrap();
    assert!(space.advance > 0);

    let lowest_row = |ch: char| {
        let code = charmap::code(ch).unwrap();
        let ink = fnt.glyph(code).unwrap().fill;
        let row = ink.chunks(32).rposition(|row| row.iter().any(|&v| v > 0));
        usize::from(pro.get(code).unwrap().top) + row.unwrap()
    };
    let below_baseline = |ch: char| f32::from(u16::try_from(lowest_row(ch)).unwrap()) >= BASELINE;
    assert!(below_baseline('g'), "g's descender is cut off");
    assert!(!below_baseline('h'), "h sits on the baseline");
}
