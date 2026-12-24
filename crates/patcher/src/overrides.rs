//! The translator's own pictures and movies: `translation/overrides/`.
//!
//! `g00/<name>.png` or `.g00` stands in for Steam's `g00/<name>.g00` wherever the patch reads it.
//! `op00.mp4` and `ed00.mp4` replace the picture of a whole movie.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::{fs, io};

use images::SteamArt;
use native::MovieError;

use crate::known::{STEAM_DANGOPEDIA_G00, STEAM_ENDING_G00, STEAM_G00};

const OPENING: &str = "op00.mp4";
const ENDING: &str = "ed00.mp4";
const PICTURES: &str = "g00";

/// How far a movie's length may be from the original's, in seconds.
const LENGTH_TOLERANCE: f64 = 1.0;
/// The shapes a movie may have, as width over height: the Vita's 960 × 544 and the usual 16:9,
/// with 2% to spare for sizes that are rounded to whole blocks.
const ASPECTS: std::ops::RangeInclusive<f64> = 1.73..=1.81;

/// The checked files of an `overrides` folder.
#[derive(Debug, Clone, Default)]
pub struct Overrides {
    /// The files that replace Steam's pictures, by the name of the g00.
    pub pictures: BTreeMap<&'static str, PathBuf>,
    pub opening: Option<Movie>,
    pub ending: Option<Movie>,
}

/// A movie that replaces one of the game's.
#[derive(Debug, Clone)]
pub struct Movie {
    pub path: PathBuf,
    /// Whether the file says which YUV matrix its colours use.
    pub has_matrix: bool,
    /// Whether it has sound, which the patch ignores.
    pub has_audio: bool,
}

/// Something wrong with a file of the `overrides` folder, which `file` names from there on.
#[derive(Debug, thiserror::Error)]
pub enum OverrideProblem {
    #[error("Couldn't read {}: {source}.", path.display())]
    Io { path: PathBuf, source: io::Error },
    #[error(
        "{0} is nothing Nagisa can use. The overrides folder takes op00.mp4, ed00.mp4 and a folder \
         called g00 with .png and .g00 files."
    )]
    Unknown(String),
    #[error(
        "{0} replaces no picture that Nagisa takes from Steam. Check its name against the file in \
         Steam's g00 folder. Text that Nagisa draws itself is in translation.json."
    )]
    UnknownPicture(String),
    #[error("{file} must be called {expected}, with the same capitals.")]
    Case { file: String, expected: String },
    #[error("overrides/g00 has both {0}.png and {0}.g00. Keep one of them.")]
    Both(&'static str),
    #[error("{file} {source}.")]
    Picture {
        file: String,
        source: images::OverrideError,
    },
    #[error("{file} isn't a video Nagisa can read: {source}. Export it as H.264 or HEVC.")]
    Movie { file: String, source: MovieError },
    #[error(
        "{file} lasts {found:.1} s, but the game's movie lasts {expected:.1} s. Make it as long, \
         to within a second."
    )]
    Length {
        file: String,
        found: f64,
        expected: f64,
    },
    #[error(
        "{file} is {}×{} pixels, which isn't widescreen. Export it at 16:9, such as 1280×720, or \
         at the Vita's 960×544.", size.0, size.1
    )]
    Shape { file: String, size: (i32, i32) },
    #[error(transparent)]
    Map(#[from] images::Error),
}

impl Overrides {
    /// Reads and checks the `overrides` folder at `folder`, which may be missing. Pictures are
    /// compared with those of the Steam folder `steam`. Nothing here is slow: movies are opened,
    /// but only their first frame is decoded.
    ///
    /// # Errors
    ///
    /// Returns every problem in the folder at once.
    pub fn load(folder: &Path, steam: &Path) -> Result<Self, Vec<OverrideProblem>> {
        let mut problems = Vec::new();
        let mut overrides = Self::default();
        for name in entries(folder, &mut problems) {
            let path = folder.join(&name);
            let file = format!("overrides/{name}");
            match name.as_str() {
                OPENING if path.is_file() => {
                    overrides.opening = movie(path, file, opening::FRAME_COUNT, &mut problems);
                }
                ENDING if path.is_file() => {
                    overrides.ending = movie(path, file, ending::FRAME_COUNT, &mut problems);
                }
                PICTURES if path.is_dir() => {
                    overrides.pictures = pictures(&path, steam, &mut problems);
                }
                _ => {
                    let meant = [OPENING, ENDING, PICTURES]
                        .into_iter()
                        .find(|known| *known != name && known.eq_ignore_ascii_case(&name));
                    problems.push(match meant {
                        Some(known) => OverrideProblem::Case {
                            file,
                            expected: known.to_owned(),
                        },
                        None => OverrideProblem::Unknown(file),
                    });
                }
            }
        }
        if problems.is_empty() {
            Ok(overrides)
        } else {
            Err(problems)
        }
    }

    /// The movies that replace the game's.
    pub fn movies(&self) -> impl Iterator<Item = &Movie> {
        self.opening.iter().chain(&self.ending)
    }
}

/// The names in `folder` in order, without the files that operating systems leave there. Empty
/// when there is no such folder.
fn entries(folder: &Path, problems: &mut Vec<OverrideProblem>) -> Vec<String> {
    let names = fs::read_dir(folder).and_then(|entries| {
        entries
            .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
            .collect::<io::Result<Vec<_>>>()
    });
    match names {
        Ok(mut names) => {
            names.retain(|name| !is_clutter(name));
            names.sort();
            names
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(source) => {
            problems.push(OverrideProblem::Io {
                path: folder.to_owned(),
                source,
            });
            Vec::new()
        }
    }
}

fn is_clutter(name: &str) -> bool {
    // macOS writes a `._` file beside each file on drives that aren't its own.
    name.starts_with("._")
        || [".DS_Store", "Thumbs.db", "desktop.ini"]
            .iter()
            .any(|clutter| clutter.eq_ignore_ascii_case(name))
}

fn pictures(
    folder: &Path,
    steam: &Path,
    problems: &mut Vec<OverrideProblem>,
) -> BTreeMap<&'static str, PathBuf> {
    let mut pictures = BTreeMap::new();
    let mut twice = Vec::new();
    for entry in entries(folder, problems) {
        let path = folder.join(&entry);
        let file = format!("overrides/g00/{entry}");
        let Some((name, extension)) = entry
            .rsplit_once('.')
            .and_then(|(name, extension)| Some((name, picture_extension(extension)?)))
            .filter(|_| path.is_file())
        else {
            problems.push(OverrideProblem::Unknown(file));
            continue;
        };
        let Some(known) = steam_picture(name) else {
            problems.push(OverrideProblem::UnknownPicture(file));
            continue;
        };
        let expected = format!("{known}.{extension}");
        if entry != expected {
            problems.push(OverrideProblem::Case { file, expected });
            continue;
        }
        if pictures.insert(known, path).is_some() {
            twice.push(known);
        }
    }
    for name in twice {
        pictures.remove(name);
        problems.push(OverrideProblem::Both(name));
    }

    let art = SteamArt::new(steam, pictures.clone());
    for (&name, path) in &pictures {
        let file = path.file_name().unwrap_or_default().to_string_lossy();
        match art.check(name) {
            Ok(errors) => {
                problems.extend(errors.into_iter().map(|source| OverrideProblem::Picture {
                    file: format!("overrides/g00/{file}"),
                    source,
                }));
            }
            Err(error) => problems.push(error.into()),
        }
    }
    pictures
}

fn picture_extension(extension: &str) -> Option<&'static str> {
    ["png", "g00"]
        .into_iter()
        .find(|known| known.eq_ignore_ascii_case(extension))
}

/// The g00 the patch reads whose name is `name` in any case.
fn steam_picture(name: &str) -> Option<&'static str> {
    STEAM_G00
        .iter()
        .chain(&STEAM_ENDING_G00)
        .chain(&STEAM_DANGOPEDIA_G00)
        .map(|&(known, _)| known)
        .find(|known| known.eq_ignore_ascii_case(name))
}

/// Checks the movie at `path`, which replaces one of `frames` frames.
fn movie(
    path: PathBuf,
    file: String,
    frames: usize,
    problems: &mut Vec<OverrideProblem>,
) -> Option<Movie> {
    let info = match native::inspect(&path) {
        Ok(info) => info,
        Err(source) => {
            problems.push(OverrideProblem::Movie { file, source });
            return None;
        }
    };
    let found = info.duration.as_secs_f64();
    let (numerator, denominator) = ending::FRAME_DURATION;
    let expected = images::to_f64(frames) * f64::from(numerator) / f64::from(denominator);
    if (found - expected).abs() > LENGTH_TOLERANCE {
        problems.push(OverrideProblem::Length {
            file: file.clone(),
            found,
            expected,
        });
    }
    if !ASPECTS.contains(&info.aspect) {
        problems.push(OverrideProblem::Shape {
            file,
            size: info.size,
        });
    }
    Some(Movie {
        path,
        has_matrix: info.has_matrix,
        has_audio: info.has_audio,
    })
}

impl Movie {
    /// The libavfilter chain from this movie to `frames` frames of the Vita's movie. Whatever its
    /// frame rate, it starts at time 0. A short movie holds its last frame.
    ///
    /// Only the YUV matrix and range are converted. Transfer curves and primaries are relabelled,
    /// as players that don't manage colour show them. A file that doesn't name its matrix is taken
    /// for BT.709, like both games' movies, where ffmpeg would assume BT.601.
    #[must_use]
    pub fn filters(&self, frames: usize) -> String {
        let matrix = if self.has_matrix { "auto" } else { "bt709" };
        format!(
            "fps=30000/1001:start_time=0,tpad=stop=-1:stop_mode=clone,trim=end_frame={frames},\
             setpts=PTS-STARTPTS,\
             scale=960:544:in_color_matrix={matrix}:out_color_matrix=bt709:out_range=tv:\
             flags=lanczos+accurate_rnd+full_chroma_int,setsar=1,\
             format=yuv420p,\
             setparams=color_primaries=bt709:color_trc=bt709:colorspace=bt709:range=tv"
        )
    }
}
