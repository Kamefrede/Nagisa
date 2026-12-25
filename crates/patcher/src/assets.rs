use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::thread::ScopedJoinHandle;

use builder::BuildError;
use builder::archive::{RepackError, repack};
use images::{Output, Target};
use native::{MovieError, Recipe};
use translation::{Filled, Problem, StoryLine, Translation};

use crate::{Movie, Steam};

/// The opening of `docs/technical.md#the-opening`: Steam's karaoke `op00_kfx.wmv` on the Vita's
/// timeline and framing ([`opening::FILTERS`]), in the Vita original's x264 shape at 6,000 kbit/s.
pub const OPENING: Recipe<'static> = Recipe {
    filters: opening::FILTERS,
    bitrate_kbps: 6000,
    preset: "medium",
    profile: "high",
    x264_params: "level=3.1:ref=3:bframes=3:b-pyramid=none:b-adapt=2:direct=auto:weightp=2:\
                  keyint=200:min-keyint=20:scenecut=40:me=umh:subme=7:merange=24:trellis=1:\
                  psy-rd=0.60,0.00:deblock=-2,-2:aq-mode=1:aq-strength=1.0:rc-lookahead=90:\
                  no-fast-pskip=1:vbv-maxrate=15000:vbv-bufsize=15000:nal-hrd=vbr",
};

/// The manual pages' folder inside `rePatch/PCSG00415`.
const MANUAL: &str = "sce_sys/manual";

/// The ending of `docs/technical.md#the-ending`: frames the `ending` crate composes from Steam's
/// CGs and lyrics, in the opening's x264 shape. The frames are RGB, converted to BT.709 limited
/// range.
pub const ENDING: Recipe<'static> = Recipe {
    filters: "scale=out_color_matrix=bt709:out_range=tv:flags=accurate_rnd+full_chroma_int,\
              format=yuv420p,\
              setparams=color_primaries=bt709:color_trc=bt709:colorspace=bt709:range=tv",
    ..OPENING
};

#[derive(Debug, thiserror::Error)]
pub enum AssetError {
    #[error("the translation has {} problems", .0.len())]
    Translation(Vec<Problem>),
    #[error("text and game code: {0}")]
    Builder(#[from] builder::BuildError),
    #[error("images: {0}")]
    Images(#[from] images::Error),
    #[error("image {archive} {id:07x}: {source}")]
    Encode {
        archive: &'static str,
        id: u32,
        source: pt2::Error,
    },
    #[error("image {archive} {id:07x} is replaced twice")]
    Duplicate { archive: &'static str, id: u32 },
    #[error(transparent)]
    Repack(#[from] RepackError),
    #[error("opening movie: {0}")]
    Opening(#[source] MovieError),
    #[error("opening name cards: {0}")]
    OpeningCards(#[from] opening::Error),
    #[error("ending: {0}")]
    Ending(#[from] ending::Error),
    #[error("ending movie: {0}")]
    EndingMovie(#[source] MovieError),
    #[error("couldn't write {}: {source}", path.display())]
    Write { path: PathBuf, source: io::Error },
}

/// Builds every patched file of `rePatch/PCSG00415` into `out`, an empty folder. `vita` is the
/// verified game folder, `steam` the verified Steam folder with the translator's pictures and movies,
/// and `license` the player's `NoNpDrm` license file.
/// `translation` holds the text that isn't the Steam release's.
///
/// Everything the translation's texts go into is drawn first, which finds all that is wrong with
/// them. Only then do the opening and ending movies encode, on their own threads while the rest
/// builds. `on_step` gets a short description of each step as it starts.
///
/// # Errors
///
/// When any part fails to build or write, or with every problem of the translation.
pub fn build(
    vita: &Path,
    steam: &Steam,
    license: &Path,
    translation: &Translation,
    out: &Path,
    on_step: &(impl Fn(&str) + Sync),
) -> Result<(), AssetError> {
    on_step("Text, game code and credits");
    let drawn = draw(vita, steam, license, translation, out, on_step)?;
    std::thread::scope(|scope| {
        let opening = scope.spawn(|| {
            on_step("Opening movie. This is one of the two longest steps.");
            match &steam.overrides().opening {
                Some(movie) => replace_movie(movie, opening::FRAME_COUNT, vita, "op00.mp4", out)
                    .map_err(AssetError::Opening)?,
                None => build_opening(vita, steam.dir(), &drawn.names, out)?,
            }
            on_step("Opening movie done");
            Ok::<(), AssetError>(())
        });
        let ending = scope.spawn(|| {
            on_step("Ending movie. This is one of the two longest steps.");
            match &steam.overrides().ending {
                Some(movie) => replace_movie(movie, ending::FRAME_COUNT, vita, "ed00.mp4", out)
                    .map_err(AssetError::EndingMovie)?,
                None => build_ending(vita, steam, &drawn.credits, out)?,
            }
            on_step("Ending movie done");
            Ok::<(), AssetError>(())
        });
        let rest = build_archives(vita, steam, &drawn, out, on_step);
        let (opening, ending) = (joined(opening), joined(ending));
        rest.and(opening).and(ending)
    })
}

/// Encodes the translator's `movie` as the game's `name`, `frames` frames long, with the game's
/// own sound.
fn replace_movie(
    movie: &Movie,
    frames: usize,
    vita: &Path,
    name: &str,
    out: &Path,
) -> Result<(), MovieError> {
    let recipe = Recipe {
        filters: &movie.filters(frames),
        ..OPENING
    };
    native::encode_movie(
        &movie.path,
        &vita.join(name),
        &out.join(name),
        &recipe,
        &|_, _| {},
    )
}

/// Encodes `ed00.mp4` from the frames the `ending` crate draws.
fn build_ending(
    vita: &Path,
    steam: &Steam,
    credits: &ending::Credits,
    out: &Path,
) -> Result<(), AssetError> {
    let movie = ending::Movie::new(&steam.art(), credits)?;
    let frames = native::Frames {
        width: ending::FRAME_SIZE.0,
        height: ending::FRAME_SIZE.1,
        frame_duration: ending::FRAME_DURATION,
        count: ending::FRAME_COUNT,
        draw: &|index, rgb| movie.draw(index, rgb),
    };
    native::encode_frames(
        &frames,
        &vita.join("ed00.mp4"),
        &out.join("ed00.mp4"),
        &ENDING,
    )
    .map_err(AssetError::EndingMovie)
}

/// Encodes `op00.mp4` with new name cards: one pass over the movie rebuilds the band
/// behind each card's kanji, then the encode draws the names over every frame with a card.
fn build_opening(
    vita: &Path,
    steam: &Path,
    names: &[String],
    out: &Path,
) -> Result<(), AssetError> {
    let video = steam.join("mov").join("op00_kfx.wmv");
    let mut capture = opening::Capture::new();
    let mut failed = None;
    native::decode_movie(&video, OPENING.filters, &mut |index, picture| {
        let [luma, blue, red] = &picture.planes;
        if let Err(error) = capture.add(index, [luma, blue, red]) {
            failed.get_or_insert(error);
        }
    })
    .map_err(AssetError::Opening)?;
    if let Some(error) = failed {
        return Err(error.into());
    }
    let cards = capture.finish(names)?;
    let failed = std::sync::Mutex::new(None);
    native::encode_movie(
        &video,
        &vita.join("op00.mp4"),
        &out.join("op00.mp4"),
        &OPENING,
        &|index, picture| {
            let [luma, blue, red] = &mut picture.planes;
            if let Err(error) = cards.draw(index, [luma, blue, red])
                && let Ok(mut failed) = failed.lock()
            {
                failed.get_or_insert(error);
            }
        },
    )
    .map_err(AssetError::Opening)?;
    match failed.into_inner() {
        Ok(Some(error)) => Err(error.into()),
        _ => Ok(()),
    }
}

// The choice art has a tall button for every line count the build-time choice check allows.
const _: () = assert!(builder::wrap::choice::CHOICE_LINES_MAX == images::choice::LINES_MAX);

/// Everything that shows the translation's own texts.
struct Drawn {
    credits: ending::Credits,
    /// The names on the opening's cards. Empty when the translation has its own opening.
    names: Vec<String>,
    built: builder::Built,
    rendered: Vec<images::Rendered>,
    dangopedia: [(u32, pt2::Image); 2],
}

/// Writes the lines of a translated `Seen.txt` into `translation.json`. The patch doesn't need them
/// there, so it is built even when that fails.
fn fill(translation: &Translation, story: &[StoryLine], on_step: &impl Fn(&str)) {
    match translation.fill(story) {
        Ok(Filled { written, left_out }) => {
            if written > 0 {
                on_step(&format!(
                    "Wrote {written} story lines of Seen.txt into translation.json"
                ));
            }
            if left_out > 0 {
                on_step(&format!(
                    "{left_out} story lines of Seen.txt are blank or can't be written into \
                     translation.json. The patch still takes them from Seen.txt."
                ));
            }
        }
        Err(error) => on_step(&format!(
            "The story lines aren't in translation.json. {error} The patch doesn't need them there."
        )),
    }
}

/// Writes and draws every text of the translation, and `eboot.bin` into `out`.
///
/// # Errors
///
/// With every problem of the translation, those already found when it was read included, or when
/// any part fails to build.
fn draw(
    vita: &Path,
    steam: &Steam,
    license: &Path,
    translation: &Translation,
    out: &Path,
    on_step: &impl Fn(&str),
) -> Result<Drawn, AssetError> {
    let (credits, names, built, rendered, dangopedia) = std::thread::scope(|scope| {
        let credits = scope.spawn(|| ending::render_credits(vita, &translation.credits));
        let names = scope.spawn(|| match &steam.overrides().opening {
            Some(_) => Ok(Vec::new()),
            None => opening::names(steam.dir(), &translation.opening_cards),
        });
        let rendered = scope.spawn(|| images::render_all(vita, steam.dir(), translation));
        let dangopedia = scope.spawn(|| images::dango::files(vita, &steam.art(), translation));
        let built = builder::write_text(vita, steam.dir(), translation).and_then(|written| {
            fill(translation, written.story(), on_step);
            written.build(vita, steam.dir(), license, translation, out)
        });
        (
            joined(credits),
            joined(names),
            built,
            joined(rendered),
            joined(dangopedia),
        )
    });
    let mut problems = translation.problems.clone();
    problems.extend_from_slice(&steam.overrides().problems);
    let built = without_problems(built, &mut problems)?;
    let credits = without_problems(credits, &mut problems)?;
    let names = without_problems(names, &mut problems)?;
    let rendered = without_problems(rendered, &mut problems)?;
    let dangopedia = without_problems(dangopedia, &mut problems)?;
    match (credits, names, built, rendered, dangopedia) {
        (Some(credits), Some(names), Some(built), Some(rendered), Some(dangopedia))
            if problems.is_empty() =>
        {
            Ok(Drawn {
                credits,
                names,
                built,
                rendered,
                dangopedia,
            })
        }
        _ => Err(AssetError::Translation(problems)),
    }
}

fn joined<T>(thread: ScopedJoinHandle<'_, T>) -> T {
    thread
        .join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

/// What a part built, or `None` when the translation's problems kept it from building, which go to
/// `problems`.
fn without_problems<T>(
    part: Result<T, impl Into<AssetError>>,
    problems: &mut Vec<Problem>,
) -> Result<Option<T>, AssetError> {
    match part.map_err(Into::into) {
        Ok(part) => Ok(Some(part)),
        Err(
            AssetError::Builder(BuildError::Problems(found))
            | AssetError::Images(images::Error::Problems(found))
            | AssetError::OpeningCards(opening::Error::Problems(found))
            | AssetError::Ending(ending::Error::Problems(found)),
        ) => {
            problems.extend(found);
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

fn build_archives(
    vita: &Path,
    steam: &Steam,
    drawn: &Drawn,
    out: &Path,
    on_step: &impl Fn(&str),
) -> Result<(), AssetError> {
    on_step("Images");
    let mut archives = drawn.built.archives.clone();
    for converted in images::convert_all(vita, &steam.art())? {
        let plan = &converted.plan;
        replace(&mut archives, plan.archive, plan.id, &converted.image)?;
    }
    let manual = out.join(MANUAL);
    fs::create_dir_all(&manual).map_err(write_error(&manual))?;
    for rendered in &drawn.rendered {
        match (rendered.spec.target, &rendered.output) {
            (Target::Archive { archive, id }, Output::Archive(image)) => {
                replace(&mut archives, archive, id, image)?;
            }
            (Target::Manual { page }, Output::Manual(png)) => {
                let path = manual.join(format!("{page:03}.png"));
                fs::write(&path, png).map_err(write_error(&path))?;
            }
            _ => unreachable!("render_all outputs each target in its own kind"),
        }
    }
    for (id, image) in &drawn.dangopedia {
        replace(&mut archives, "imgsys", *id, image)?;
    }
    for item in &drawn.credits.images {
        replace(&mut archives, ending::IMGCG, item.id, &item.image)?;
    }

    on_step("Archives");
    for (&archive, files) in &archives {
        repack(vita, archive, files, out)?;
    }
    Ok(())
}

/// Adds `image` to the new contents of `archive`. Two images for one ID would silently drop
/// one, so that fails the build.
fn replace(
    archives: &mut BTreeMap<&'static str, BTreeMap<u32, Vec<u8>>>,
    archive: &'static str,
    id: u32,
    image: &pt2::Image,
) -> Result<(), AssetError> {
    let bytes = image.encode().map_err(|source| AssetError::Encode {
        archive,
        id,
        source,
    })?;
    match archives.entry(archive).or_default().entry(id) {
        Entry::Occupied(_) => Err(AssetError::Duplicate { archive, id }),
        Entry::Vacant(slot) => {
            slot.insert(bytes);
            Ok(())
        }
    }
}

fn write_error(path: &Path) -> impl FnOnce(io::Error) -> AssetError {
    let path = path.to_owned();
    move |source| AssetError::Write { path, source }
}
