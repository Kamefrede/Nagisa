//! Flow tests of the translator's pictures that replace Steam's, on generated pictures.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use images::{OverrideError, Rgba, SteamArt, cut_pictures, dango};

const BLACK: [u8; 4] = [0, 0, 0, 255];

/// A fresh folder for one test.
fn folder(test: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("overrides")
        .join(test);
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(folder.join("g00")).unwrap();
    folder
}

/// A type 2 g00 of `image` whose regions are the rectangles `regions`, as left, top, width and
/// height.
fn sheet(image: &Rgba, regions: &[(usize, usize, usize, usize)]) -> Vec<u8> {
    let u32_bytes = |value: usize| u32::try_from(value).unwrap().to_le_bytes();
    let u16_bytes = |value: usize| u16::try_from(value).unwrap().to_le_bytes();
    let mut raw = u32_bytes(regions.len()).to_vec();
    let mut blocks = Vec::new();
    for &(x, y, width, height) in regions {
        let mut block = vec![0; 0x74];
        block[2] = 1;
        let mut part = vec![0; 0x5c];
        part[6..8].copy_from_slice(&u16_bytes(width));
        part[8..10].copy_from_slice(&u16_bytes(height));
        block.extend(part);
        for row in y..y + height {
            for &[red, green, blue, alpha] in &image.pixels[row * image.width + x..][..width] {
                block.extend([blue, green, red, alpha]);
            }
        }
        raw.extend(u32_bytes(4 + 8 * regions.len() + blocks.len()));
        raw.extend(u32_bytes(block.len()));
        blocks.extend(block);
    }
    raw.extend(blocks);

    let mut bytes = vec![2];
    bytes.extend(u16_bytes(image.width));
    bytes.extend(u16_bytes(image.height));
    bytes.extend(u32_bytes(regions.len()));
    for &(x, y, width, height) in regions {
        for value in [x, y, x + width - 1, y + height - 1, 0, 0] {
            bytes.extend(u32_bytes(value));
        }
    }
    let literals: Vec<u8> = raw
        .chunks(8)
        .flat_map(|chunk| [&[0xff], chunk].concat())
        .collect();
    bytes.extend(u32_bytes(literals.len() + 8));
    bytes.extend(u32_bytes(raw.len()));
    bytes.extend(literals);
    bytes
}

fn whole(image: &Rgba) -> Vec<u8> {
    sheet(image, &[(0, 0, image.width, image.height)])
}

fn write_png(path: &Path, image: &Rgba) {
    let (width, height) = (
        image.width.try_into().unwrap(),
        image.height.try_into().unwrap(),
    );
    let mut encoder = png::Encoder::new(fs::File::create(path).unwrap(), width, height);
    encoder.set_color(png::ColorType::Rgba);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&image.to_bytes()).unwrap();
}

/// A transparent picture with ink at `ink`, each a column and row.
fn inked(width: usize, height: usize, ink: &[(usize, usize)]) -> Rgba {
    let mut image = Rgba::new(width, height);
    for &(column, row) in ink {
        image.pixels[row * width + column] = BLACK;
    }
    image
}

fn messages(art: &SteamArt, name: &'static str) -> Vec<String> {
    let errors = art.check(name).unwrap();
    errors.iter().map(ToString::to_string).collect()
}

#[test]
fn a_replacement_stands_in_for_steams_picture() {
    let steam = folder("stands-in");
    let original = inked(30, 20, &[(1, 1)]);
    for name in ["SCLA0419", "SCLA0420", "SCLA0421"] {
        fs::write(steam.join(format!("g00/{name}.g00")), whole(&original)).unwrap();
    }
    let own = inked(30, 20, &[(5, 6)]);
    let (png, g00) = (steam.join("own.png"), steam.join("own.g00"));
    write_png(&png, &own);
    fs::write(&g00, whole(&own)).unwrap();
    let art = SteamArt::new(
        &steam,
        BTreeMap::from([("SCLA0419", png), ("SCLA0420", g00)]),
    );
    assert_eq!(art.load("SCLA0419").unwrap(), own);
    assert_eq!(art.load("SCLA0420").unwrap(), own);
    assert_eq!(art.load("SCLA0421").unwrap(), original);
    for name in ["SCLA0419", "SCLA0420", "SCLA0421"] {
        assert_eq!(messages(&art, name), [""; 0], "{name}");
    }
}

#[test]
fn a_replacement_must_be_readable_and_have_steams_size_and_regions() {
    let steam = folder("shape");
    let original = inked(30, 20, &[]);
    let states = [(0, 0, 30, 10), (0, 10, 30, 10)];
    let mut overrides = BTreeMap::new();
    let mut replace = |name: &'static str, steam_file: Vec<u8>, file: &str, own: Vec<u8>| {
        fs::write(steam.join(format!("g00/{name}.g00")), steam_file).unwrap();
        fs::write(steam.join(file), own).unwrap();
        overrides.insert(name, steam.join(file));
    };
    replace("SCLA0419", whole(&original), "a.png", b"not a PNG".to_vec());
    replace(
        "SCLA0420",
        whole(&original),
        "b.g00",
        whole(&inked(31, 20, &[])),
    );
    // Only the Dangopedia page's pictures are read by region.
    replace(
        "SCLA0421",
        whole(&original),
        "c.g00",
        sheet(&original, &states),
    );
    replace(
        "MN_SLB_PAGE00",
        sheet(&original, &states),
        "d.g00",
        whole(&original),
    );
    replace(
        "MN_SLB_PAGE01",
        sheet(&original, &states),
        "e.g00",
        sheet(&original, &states),
    );
    let checkbox = sheet(&original, &[(0, 0, 30, 20), (0, 0, 30, 20)]);
    replace("MN_DANGO_NOTIF", checkbox, "f.png", Vec::new());

    let art = SteamArt::new(&steam, overrides);
    assert!(messages(&art, "SCLA0419")[0].starts_with("can't be read: "));
    assert_eq!(
        messages(&art, "SCLA0420"),
        ["is 31×20 pixels, but Steam's picture is 30×20. Export it at Steam's size"]
    );
    assert_eq!(messages(&art, "SCLA0421"), [""; 0]);
    assert!(matches!(
        art.check("MN_SLB_PAGE00").unwrap()[..],
        [OverrideError::Regions]
    ));
    assert_eq!(messages(&art, "MN_SLB_PAGE01"), [""; 0]);
    assert!(matches!(
        art.check("MN_DANGO_NOTIF").unwrap()[..],
        [OverrideError::NeedsG00]
    ));
}

#[test]
fn the_cut_pictures_are_the_five_long_suitcase_lines_and_the_poem() {
    let cuts = cut_pictures().unwrap();
    let mut names: Vec<_> = cuts.iter().map(|cut| (cut.g00, cut.pieces.len())).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            ("KTC01_02", 2),
            ("KTC01_03", 2),
            ("KTC01_05", 2),
            ("KTC03_03", 2),
            ("KTC03_04", 2),
            ("SZZD20", 9)
        ]
    );
}

#[test]
fn ink_must_keep_clear_of_the_cuts() {
    let steam = folder("cuts");
    let cut = |name: &'static str, width, height, ink: &[(usize, usize)]| {
        let blank = whole(&inked(width, height, &[]));
        fs::write(steam.join(format!("g00/{name}.g00")), blank).unwrap();
        let png = steam.join("own.png");
        write_png(&png, &inked(width, height, ink));
        let art = SteamArt::new(&steam, BTreeMap::from([(name, png)]));
        let errors = art.check(name).unwrap();
        errors
            .iter()
            .map(|error| match error {
                OverrideError::Cut { column, row } => (*column, *row),
                other => panic!("{other}"),
            })
            .collect::<Vec<_>>()
    };
    // KTC01_02 is cut at column 458.
    let suitcase = |ink: &[(usize, usize)]| cut("KTC01_02", 958, 50, ink);
    assert_eq!(suitcase(&[(456, 20), (459, 20), (0, 0), (957, 49)]), []);
    assert_eq!(suitcase(&[(457, 20)]), [(457, 20)]);
    assert_eq!(suitcase(&[(458, 7), (457, 20)]), [(458, 7)]);
    // Each line of the poem keeps only its own columns, and reports by itself.
    let poem = |ink: &[(usize, usize)]| cut("SZZD20", 700, 240, ink);
    assert_eq!(
        poem(&[(300, 4), (44, 84), (325, 100), (339, 100), (330, 210)]),
        []
    );
    assert_eq!(
        poem(&[(0, 2), (0, 3), (299, 10), (330, 90), (330, 95), (335, 130)]),
        [(0, 2), (299, 10), (330, 90), (335, 130)]
    );
}

/// Steam's own pictures pass the checks, and replacing the Dangopedia page's art with a copy
/// changes nothing. It needs the game folders, as the tests in `flow.rs` do.
#[test]
fn steams_own_pictures_pass_and_change_nothing() {
    let (Some(vita), Some(steam)) = (
        std::env::var_os("CLANNADVITA_VITA_DIR").map(PathBuf::from),
        std::env::var_os("CLANNADVITA_STEAM_DIR").map(PathBuf::from),
    ) else {
        eprintln!("skipped: CLANNADVITA_VITA_DIR or CLANNADVITA_STEAM_DIR is not set");
        return;
    };
    let own = folder("steams-own");
    let original = SteamArt::new(&steam, BTreeMap::new());
    let mut overrides = BTreeMap::new();
    let mapped = images::plans().unwrap();
    let mapped = mapped.iter().flat_map(|plan| &plan.regions);
    for name in mapped.map(|region| region.g00).chain(dango::STEAM_ART) {
        let png = own.join(format!("{name}.png"));
        if name == "MN_DANGO_HL_TERMS" || name == "MN_DANGO_NOTIF" {
            overrides.insert(name, steam.join(format!("g00/{name}.g00")));
        } else if !overrides.contains_key(name) {
            write_png(&png, &original.load(name).unwrap());
            overrides.insert(name, png);
        }
    }
    let copies = SteamArt::new(&steam, overrides.clone());
    for name in overrides.into_keys() {
        assert_eq!(messages(&copies, name), [""; 0], "{name}");
    }
    let english = translation::Translation::english().unwrap();
    let page = |art| dango::files(&vita, art, &english).unwrap();
    assert_eq!(page(&original), page(&copies));
}
