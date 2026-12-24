//! Flow tests of the staff rolls and the ending movie against the real game. They run only when
//! `CLANNADVITA_VITA_DIR` (the decrypted `PCSG00415` folder) and `CLANNADVITA_STEAM_DIR` (the
//! Steam `CLANNAD` folder) are set. Game data never enters the repo.

use std::collections::BTreeMap;
use std::path::PathBuf;

use ending::{CARDS, Movie, Rgba, render_credits};
use images::SteamArt;
use translation::Translation;

fn inputs() -> Option<(PathBuf, PathBuf)> {
    let (Some(vita), Some(steam)) = (
        std::env::var_os("CLANNADVITA_VITA_DIR"),
        std::env::var_os("CLANNADVITA_STEAM_DIR"),
    ) else {
        eprintln!("skipped: set CLANNADVITA_VITA_DIR and CLANNADVITA_STEAM_DIR to run this test");
        return None;
    };
    Some((vita.into(), steam.into()))
}

fn canvas(image: &pt2::Image) -> Rgba {
    Rgba::from_bytes(
        usize::from(image.width),
        usize::from(image.height),
        &image.to_rgba(),
    )
}

/// One past the last inked row.
fn bottom(image: &pt2::Image) -> usize {
    let (_, y, _, height) = canvas(image).opaque_bounds().unwrap();
    y + height
}

#[test]
fn every_staff_roll_image_is_redrawn_in_its_original_format() {
    let Some((vita, _)) = inputs() else {
        return;
    };
    let credits = render_credits(&vita, &Translation::english().unwrap().credits).unwrap();
    assert_eq!(credits.images.len(), 12 + CARDS.len());
    for item in &credits.images {
        let (original, image) = (&item.original, &item.image);
        assert_eq!(
            (image.width, image.height, image.tag, image.filter),
            (
                original.width,
                original.height,
                original.tag,
                original.filter
            ),
            "{:07x}",
            item.id
        );
        assert_ne!(image.pixels, original.pixels, "{:07x}", item.id);
        let encoded = image.encode().unwrap();
        assert_eq!(&pt2::Image::decode(&encoded).unwrap(), image);
    }
}

#[test]
fn the_route_rolls_share_one_first_sheet() {
    let Some((vita, _)) = inputs() else {
        return;
    };
    let credits = render_credits(&vita, &Translation::english().unwrap().credits).unwrap();
    let firsts: Vec<&pt2::Image> = [0x06e_8acd, 0x186_9050, 0x619_8179]
        .iter()
        .map(|id| {
            &credits
                .images
                .iter()
                .find(|item| item.id == *id)
                .unwrap()
                .image
        })
        .collect();
    assert_eq!(firsts[0].pixels, firsts[1].pixels);
    assert_eq!(firsts[0].pixels, firsts[2].pixels);
}

#[test]
fn the_english_rolls_end_no_lower_than_the_japanese() {
    let Some((vita, _)) = inputs() else {
        return;
    };
    let credits = render_credits(&vita, &Translation::english().unwrap().credits).unwrap();
    for tail in [0xad7_3992, 0xb46_c330, 0xaae_d9ad, 0xcd9_d219] {
        let item = credits.images.iter().find(|item| item.id == tail).unwrap();
        assert!(
            bottom(&item.image) <= bottom(&item.original),
            "{tail:07x}: the English runs past where the eboot fades the roll"
        );
    }
}

#[test]
fn the_movie_draws_every_frame_the_same_way_twice() {
    let Some((vita, steam)) = inputs() else {
        return;
    };
    let credits = render_credits(&vita, &Translation::english().unwrap().credits).unwrap();
    let movie = Movie::new(&SteamArt::new(&steam, BTreeMap::new()), &credits).unwrap();
    let (width, height) = ending::FRAME_SIZE;
    let len = usize::from(width) * usize::from(height) * 3;
    let (mut first, mut second) = (vec![0; len], vec![0; len]);
    // The opening CG, a title card, the roll with border and lyrics, and the final white.
    for index in [0, 1_700, 5_500, ending::FRAME_COUNT - 1] {
        movie.draw(index, &mut first);
        movie.draw(index, &mut second);
        assert_eq!(first, second, "frame {index}");
    }
    assert!(
        first.iter().all(|&value| value == u8::MAX),
        "the movie ends on white"
    );
}
