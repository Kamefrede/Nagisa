//! Flow tests: the tables cover the inventory, every mapped image converts and every rendered
//! image renders.
//!
//! The conversion test needs `CLANNADVITA_VITA_DIR` (the decrypted `PCSG00415` folder) and
//! `CLANNADVITA_STEAM_DIR` (the Steam `CLANNAD` folder). Without them it skips.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use images::{Action, Operation, Output, Rect, SteamArt, Step, Target, plans};
use translation::Translation;

const INVENTORY: &str = include_str!("../../../research/image-inventory.tsv");

#[test]
fn the_table_covers_every_steam_image_row_of_the_inventory() {
    let plans = plans().unwrap();
    let by_image: BTreeMap<(&str, u32), &images::Plan> = plans
        .iter()
        .map(|plan| ((plan.archive, plan.id), plan))
        .collect();
    assert_eq!(by_image.len(), plans.len(), "an image appears twice");

    let mut rows = 0;
    for line in INVENTORY.lines().skip(1) {
        let fields: Vec<&str> = line.split('\t').collect();
        if fields[3] != "Steam EN image" {
            continue;
        }
        rows += 1;
        let id = u32::from_str_radix(fields[1], 16).unwrap();
        let plan = by_image
            .get(&(fields[0], id))
            .unwrap_or_else(|| panic!("{} {} is not in map.tsv", fields[0], fields[1]));
        assert_eq!(
            format!("{}x{}", plan.width, plan.height),
            fields[2],
            "{} {}: size",
            fields[0],
            fields[1]
        );
    }
    assert_eq!(
        rows,
        plans.len(),
        "map.tsv lists images outside the inventory"
    );

    let count = |action| plans.iter().filter(|plan| plan.action == action).count();
    assert_eq!(
        (
            count(Action::Scale),
            count(Action::Render),
            count(Action::Keep)
        ),
        (170, 32, 3)
    );
}

#[test]
fn every_scale_region_fits_its_image() {
    for plan in plans().unwrap() {
        assert_eq!(
            plan.regions.is_empty(),
            plan.action != Action::Scale,
            "{} {:07x}: regions",
            plan.archive,
            plan.id
        );
        for region in &plan.regions {
            let target = region.target;
            assert!(
                target.x + target.width <= plan.width && target.y + target.height <= plan.height,
                "{} {:07x}: {target:?} leaves the image",
                plan.archive,
                plan.id
            );
            assert!(region.source.width > 0 && region.source.height > 0);
        }
    }
}

fn game_dirs() -> Option<(PathBuf, PathBuf)> {
    let vita = std::env::var_os("CLANNADVITA_VITA_DIR")?;
    let steam = std::env::var_os("CLANNADVITA_STEAM_DIR")?;
    Some((PathBuf::from(vita), PathBuf::from(steam)))
}

/// Whether pixel `(x, y)` lies in one of the plan's target rectangles.
fn targeted(plan: &images::Plan, x: usize, y: usize) -> bool {
    plan.regions.iter().any(|region| {
        let target = region.target;
        let (left, top) = (usize::from(target.x), usize::from(target.y));
        (left..left + usize::from(target.width)).contains(&x)
            && (top..top + usize::from(target.height)).contains(&y)
    })
}

#[test]
fn every_mapped_image_converts_and_round_trips() {
    let Some((vita, steam)) = game_dirs() else {
        eprintln!("skipped: CLANNADVITA_VITA_DIR or CLANNADVITA_STEAM_DIR is not set");
        return;
    };
    let converted = images::convert_all(&vita, &SteamArt::new(&steam, BTreeMap::new())).unwrap();
    assert_eq!(converted.len(), 170);
    for item in &converted {
        let (plan, original, image) = (&item.plan, &item.original, &item.image);
        let name = format!("{} {:07x}", plan.archive, plan.id);
        assert_eq!(
            (
                image.width,
                image.height,
                image.image_width,
                image.image_height
            ),
            (
                original.width,
                original.height,
                original.image_width,
                original.image_height
            ),
            "{name}: size"
        );
        assert_eq!(
            (image.tag, image.filter),
            (original.tag, original.filter),
            "{name}"
        );
        assert_eq!(
            std::mem::discriminant(&image.pixels),
            std::mem::discriminant(&original.pixels),
            "{name}: pixel format"
        );
        let encoded = image.encode().unwrap();
        assert_eq!(
            &pt2::Image::decode(&encoded).unwrap(),
            image,
            "{name}: round trip"
        );

        let (before, after) = (original.to_rgba(), image.to_rgba());
        let width = usize::from(image.width);
        let mut changed = false;
        for (index, (old, new)) in before
            .as_chunks::<4>()
            .0
            .iter()
            .zip(after.as_chunks::<4>().0)
            .enumerate()
        {
            if targeted(plan, index % width, index / width) {
                changed |= old != new;
            } else {
                assert_eq!(
                    old, new,
                    "{name}: pixel {index} outside the targets changed"
                );
            }
        }
        assert!(changed, "{name}: nothing changed");
    }
}

#[test]
fn render_tsv_covers_the_system_ui_and_every_vita_only_image() {
    let specs = images::specs(&Translation::english().unwrap()).unwrap();
    let rendered: BTreeSet<(&str, u32)> = specs
        .iter()
        .filter_map(|spec| match spec.target {
            Target::Archive { archive, id } => Some((archive, id)),
            Target::Manual { .. } => None,
        })
        .collect();
    for plan in plans().unwrap() {
        if plan.action == Action::Render && plan.family == "system-ui" {
            assert!(
                rendered.contains(&(plan.archive, plan.id)),
                "{} {:07x} is a system-ui render row without a spec",
                plan.archive,
                plan.id
            );
        }
    }
    for line in INVENTORY.lines().skip(1) {
        let fields: Vec<&str> = line.split('\t').collect();
        if fields[3] != "Vita-only" && fields[3] != "Steam EN text only" {
            continue;
        }
        let id = u32::from_str_radix(fields[1], 16).unwrap();
        assert!(
            rendered.contains(&(fields[0], id)),
            "{} {} ({}) has no spec in render.tsv",
            fields[0],
            fields[1],
            fields[3]
        );
    }
    let pages: BTreeSet<u16> = specs
        .iter()
        .filter_map(|spec| match spec.target {
            Target::Manual { page } => Some(page),
            Target::Archive { .. } => None,
        })
        .collect();
    assert_eq!(pages, (1..=26).collect(), "every manual page has a spec");
}

/// The rectangle a step may change, grown by the reach of text effects and spill.
const fn reach(step: &Step) -> Rect {
    const SPILL: usize = 12;
    let rect = step.rect;
    let height = match &step.operation {
        Operation::Fade(fade) => fade.pitch * (fade.frames - 1) + rect.height,
        _ => rect.height,
    };
    Rect {
        x: rect.x.saturating_sub(SPILL),
        y: rect.y.saturating_sub(SPILL),
        width: rect.width + 2 * SPILL,
        height: height + 2 * SPILL,
    }
}

const fn choice_frame() -> Target {
    Target::Archive {
        archive: images::choice::FRAME.0,
        id: images::choice::FRAME.1,
    }
}

#[test]
fn every_rendered_image_renders_and_round_trips() {
    let Some((vita, steam)) = game_dirs() else {
        eprintln!("skipped: CLANNADVITA_VITA_DIR or CLANNADVITA_STEAM_DIR is not set");
        return;
    };
    let translation = Translation::english().unwrap();
    let rendered = images::render_all(&vita, &steam, &translation).unwrap();
    assert_eq!(rendered.len(), images::specs(&translation).unwrap().len());
    for item in &rendered {
        let name = format!("{:?}", item.spec.target);
        match &item.output {
            Output::Archive(image) => {
                let encoded = image.encode().unwrap();
                let decoded = pt2::Image::decode(&encoded).unwrap();
                assert_eq!(&decoded, image, "{name}: round trip");
                assert!(
                    !matches!(image.pixels, pt2::Pixels::Indexed(_)),
                    "{name}: rendered images are RGBA or RGB"
                );
                let size = (usize::from(image.width), usize::from(image.height));
                if item.spec.target == choice_frame() {
                    assert_eq!(size.0, item.original.width, "{name}: width");
                    assert!(size.1 > item.original.height, "{name}: tall buttons");
                } else {
                    assert_eq!(
                        size,
                        (item.original.width, item.original.height),
                        "{name}: size"
                    );
                }
            }
            Output::Manual(png_bytes) => {
                let decoder = png::Decoder::new(std::io::Cursor::new(png_bytes.as_slice()));
                let reader = decoder.read_info().unwrap();
                let info = reader.info();
                assert_eq!((info.width, info.height), (960, 544), "{name}: size");
                assert_eq!(info.color_type, png::ColorType::Indexed, "{name}: paletted");
            }
        }

        let reaches: Vec<Rect> = item.spec.steps.iter().map(reach).collect();
        let width = item.original.width;
        let mut changed = false;
        for (index, (old, new)) in item
            .original
            .pixels
            .iter()
            .zip(&item.image.pixels)
            .enumerate()
        {
            let (x, y) = (index % width, index / width);
            let inside = reaches.iter().any(|rect| {
                (rect.x..rect.x + rect.width).contains(&x)
                    && (rect.y..rect.y + rect.height).contains(&y)
            });
            if inside {
                changed |= old != new;
            } else {
                assert_eq!(
                    old, new,
                    "{name}: pixel ({x}, {y}) outside every step changed"
                );
            }
        }
        assert!(changed, "{name}: nothing changed");
    }
}

/// Two story lines are drawn into images. Those of `translation.json` go there too, without their
/// control codes.
#[test]
fn a_story_line_of_the_translation_goes_into_its_image() {
    let Some((vita, steam)) = game_dirs() else {
        eprintln!("skipped: CLANNADVITA_VITA_DIR or CLANNADVITA_STEAM_DIR is not set");
        return;
    };
    let render = |first: &str, second: &str| {
        let json = format!(
            r#"{{"language": "Test", "lines": {{"ce87696:479": "{first}", "ce87696:481": "{second}"}}}}"#
        );
        let translation = Translation::parse(&json).unwrap();
        assert_eq!(translation.problems, []);
        let mut specs = images::specs(&translation).unwrap();
        specs.retain(|spec| {
            let fades = |step: &Step| matches!(step.operation, Operation::Fade(_));
            spec.steps.iter().any(fades)
        });
        assert_eq!(specs.len(), 4);
        images::render_specs(&vita, &steam, &translation, specs)
    };
    let pixels = |first: &str, second: &str| -> Vec<_> {
        let rendered = render(first, second).unwrap();
        rendered.into_iter().map(|item| item.image.pixels).collect()
    };

    let steams = pixels("", "");
    let own = pixels("Puedo llevarte.", "Al lugar de los deseos.");
    assert!(steams.iter().zip(&own).all(|(steams, own)| steams != own));
    let coded = pixels(
        "Puedo{break}llevarte.",
        &format!("Al {{term:{}}}lugar{{/term}} de los deseos.", 1),
    );
    assert!(own == coded, "a control code shows in an image");

    let Err(images::Error::Problems(problems)) = render("Puedo.", "Do miejsca życzeń.") else {
        panic!("the image fonts lack ż and ń");
    };
    assert!(problems.iter().all(|problem| {
        let problem = problem.to_string();
        problem.starts_with("lines.ce87696:481: ") && problem.contains("'ń', 'ż'")
    }));
}

/// Every button icon cuts cleanly from the game: ink reaches full strength inside the crop and
/// never touches its edge, so the coordinates hold the whole glyph and nothing next to it.
#[test]
fn every_button_icon_cuts_whole_from_the_game() {
    let Some((vita, _)) = game_dirs() else {
        eprintln!("skipped: CLANNADVITA_VITA_DIR or CLANNADVITA_STEAM_DIR is not set");
        return;
    };
    let icons = images::icon::load(&vita).unwrap();
    assert_eq!(icons.len(), images::icon::sources().unwrap().len());
    for icon in &icons {
        let image = &icon.image;
        let alpha = |x: usize, y: usize| image.pixels[y * image.width + x][3];
        let edge = (0..image.width)
            .flat_map(|x| [(x, 0), (x, image.height - 1)])
            .chain((0..image.height).flat_map(|y| [(0, y), (image.width - 1, y)]));
        let faintest_edge = edge.map(|(x, y)| alpha(x, y)).max().unwrap();
        assert!(
            faintest_edge < 40,
            "{}: the crop cuts through ink",
            icon.name
        );
        assert!(
            image.pixels.iter().any(|pixel| pixel[3] == 255),
            "{}: the crop holds no solid ink",
            icon.name
        );
    }
}

/// The Dangopedia page's art builds from Steam's: a full-screen page with no hole in it, and
/// every part of the parts image in its own cell with nothing outside the cells.
#[test]
fn the_dangopedia_art_builds_from_steam_art() {
    use images::dango::{
        CURRENT_TAB, Cell, HIGHLIGHT_TICK, MORE_BELOW, NEW_BADGE, NOTIFY_TICK, PAGES, TAB,
        TAB_STEP, UNDERLINE,
    };
    let Some((vita, steam)) = game_dirs() else {
        eprintln!("skipped: CLANNADVITA_VITA_DIR or CLANNADVITA_STEAM_DIR is not set");
        return;
    };
    let [(page_id, page), (parts_id, parts)] = images::dango::files(
        &vita,
        &SteamArt::new(&steam, BTreeMap::new()),
        &Translation::english().unwrap(),
    )
    .unwrap();
    assert_eq!(
        page_id,
        tblpak::path_id(images::dango::PAGE_PATH.as_bytes())
    );
    assert_ne!(page_id, parts_id);
    assert_eq!((page.width, page.height), (960, 544));
    let page_pixels = pt2::Image::decode(&page.encode().unwrap())
        .unwrap()
        .to_rgba();
    assert!(
        page_pixels
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| pixel[3] == 255),
        "the page covers the whole screen"
    );

    let parts_pixels = pt2::Image::decode(&parts.encode().unwrap())
        .unwrap()
        .to_rgba();
    let width = usize::from(parts.width);
    let tab = |first: Cell, page: usize| Cell {
        x: first.x + TAB_STEP * page,
        ..first
    };
    let mut cells: Vec<Cell> = (0..PAGES)
        .flat_map(|page| [tab(TAB, page), tab(CURRENT_TAB, page)])
        .collect();
    cells.extend([
        HIGHLIGHT_TICK,
        NOTIFY_TICK,
        NEW_BADGE,
        MORE_BELOW,
        UNDERLINE,
    ]);
    let alpha = |x: usize, y: usize| parts_pixels[(y * width + x) * 4 + 3];
    for cell in &cells {
        let inked = (cell.y..cell.y + cell.height)
            .flat_map(|y| (cell.x..cell.x + cell.width).map(move |x| (x, y)))
            .filter(|&(x, y)| alpha(x, y) > 0)
            .count();
        assert!(inked > 20, "{cell:?} is empty");
    }
    let in_a_cell = |x: usize, y: usize| {
        cells.iter().any(|cell| {
            (cell.x..cell.x + cell.width).contains(&x)
                && (cell.y..cell.y + cell.height).contains(&y)
        })
    };
    for y in 0..usize::from(parts.height) {
        for x in 0..width {
            assert!(
                in_a_cell(x, y) || alpha(x, y) == 0,
                "ink outside the cells at {x}, {y}"
            );
        }
    }
}
