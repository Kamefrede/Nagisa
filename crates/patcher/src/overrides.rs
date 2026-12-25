//! The files of the `translation` folder, and the translator's own pictures and movies in its
//! `overrides` folder.
//!
//! `g00/<name>.png` or `.g00` stands in for Steam's `g00/<name>.g00` wherever the patch reads it.
//! `op00.mp4` and `ed00.mp4` replace the picture of a whole movie.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::{fs, io};

use images::SteamArt;
use translation::{File, Place, Problem};

use crate::known::{STEAM_DANGOPEDIA_G00, STEAM_ENDING_G00, STEAM_G00};

const TRANSLATION: [&str; 3] = ["translation.json", "Seen.txt", OVERRIDES];
const OVERRIDES: &str = "overrides";
const OPENING: &str = "op00.mp4";
const ENDING: &str = "ed00.mp4";
const PICTURES: &str = "g00";

const ONLY_TRANSLATION: &str =
    "The translation folder takes translation.json, Seen.txt and a folder called overrides.";
const ONLY_OVERRIDES: &str = "The overrides folder takes op00.mp4, ed00.mp4 and a folder called \
                              g00 with .png and .g00 files.";

/// How far a movie's length may be from the original's, in seconds.
const LENGTH_TOLERANCE: f64 = 1.0;
/// The shapes a movie may have, as width over height: the Vita's 960 × 544 and the usual 16:9,
/// with 2% to spare for sizes that are rounded to whole blocks.
const ASPECTS: std::ops::RangeInclusive<f64> = 1.73..=1.81;

/// The files of an `overrides` folder that can be used.
#[derive(Debug, Clone, Default)]
pub struct Overrides {
    /// The files that replace Steam's pictures, by the name of the g00.
    pub pictures: BTreeMap<&'static str, PathBuf>,
    pub opening: Option<Movie>,
    pub ending: Option<Movie>,
    /// Everything wrong with the files of the `translation` folder, apart from what its texts say.
    pub problems: Vec<Problem>,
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

impl Overrides {
    /// Reads and checks the `overrides` folder of the folder `translation`, both of which may be
    /// missing. Pictures are compared with those of the Steam folder `steam`. Nothing here is slow:
    /// movies are opened, but only their first frame is decoded.
    #[must_use]
    pub fn load(translation: &Path, steam: &Path) -> Self {
        let mut overrides = Self::default();
        overrides.check_names(translation);
        let folder = translation.join(OVERRIDES);
        for name in overrides.entries(&folder) {
            let path = folder.join(&name);
            let file = format!("overrides/{name}");
            match name.as_str() {
                OPENING if path.is_file() => {
                    overrides.opening = overrides.movie(path, &file, opening::FRAME_COUNT);
                }
                ENDING if path.is_file() => {
                    overrides.ending = overrides.movie(path, &file, ending::FRAME_COUNT);
                }
                PICTURES if path.is_dir() => overrides.load_pictures(&path, steam),
                _ => {
                    let what = misplaced(&name, &[OPENING, ENDING, PICTURES], ONLY_OVERRIDES);
                    overrides.problem(&file, what);
                }
            }
        }
        overrides
    }

    fn problem(&mut self, file: &str, message: impl Into<String>) {
        let place = Place {
            file: File::Overrides,
            entry: file.to_owned(),
        };
        self.problems.push(Problem::new(place, message));
    }

    /// Checks that the folder `translation` holds nothing but its own files and notes to its reader.
    fn check_names(&mut self, translation: &Path) {
        for name in self.entries(translation) {
            let path = translation.join(&name);
            let is_readme = name.to_ascii_lowercase().starts_with("readme") && path.is_file();
            let fits = TRANSLATION.contains(&name.as_str()) && path.is_dir() == (name == OVERRIDES);
            if fits || is_readme {
                continue;
            }
            let place = Place {
                file: File::Folder,
                entry: name.clone(),
            };
            let what = misplaced(&name, &TRANSLATION, ONLY_TRANSLATION);
            self.problems.push(Problem::new(place, what));
        }
    }

    /// The movies that replace the game's.
    pub fn movies(&self) -> impl Iterator<Item = &Movie> {
        self.opening.iter().chain(&self.ending)
    }

    /// The names in `folder` in order, without the files that operating systems leave there. Empty
    /// when there is no such folder.
    fn entries(&mut self, folder: &Path) -> Vec<String> {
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
            Err(error) => {
                let folder = folder.display().to_string();
                self.problem(&folder, format!("can't be read: {error}."));
                Vec::new()
            }
        }
    }

    /// Takes the pictures in `folder` that can stand in for one of the Steam folder `steam`.
    fn load_pictures(&mut self, folder: &Path, steam: &Path) {
        let mut twice = Vec::new();
        for entry in self.entries(folder) {
            let path = folder.join(&entry);
            let file = format!("overrides/g00/{entry}");
            let Some((name, extension)) = entry
                .rsplit_once('.')
                .and_then(|(name, extension)| Some((name, picture_extension(extension)?)))
                .filter(|_| path.is_file())
            else {
                self.problem(&file, misplaced(&entry, &[], ONLY_OVERRIDES));
                continue;
            };
            let Some(known) = steam_picture(name) else {
                let what = "replaces no picture that Nagisa takes from Steam. The translators' \
                            guide lists those it does. Text that Nagisa draws itself is in \
                            translation.json.";
                self.problem(&file, what);
                continue;
            };
            let expected = format!("{known}.{extension}");
            if entry != expected {
                self.problem(&file, misplaced(&entry, &[&expected], ONLY_OVERRIDES));
                continue;
            }
            if self.pictures.insert(known, path).is_some() {
                twice.push(known);
            }
        }
        for name in twice {
            self.pictures.remove(name);
            let what = format!("has both {name}.png and {name}.g00. Keep one of them.");
            self.problem("overrides/g00", what);
        }

        let art = SteamArt::new(steam, self.pictures.clone());
        for (name, path) in self.pictures.clone() {
            let errors: Vec<String> = match art.check(name) {
                Ok(errors) => errors.iter().map(ToString::to_string).collect(),
                Err(error) => vec![format!("can't be checked: {error}")],
            };
            if errors.is_empty() {
                continue;
            }
            self.pictures.remove(name);
            let file = path.file_name().unwrap_or_default().to_string_lossy();
            for error in errors {
                self.problem(&format!("overrides/g00/{file}"), format!("{error}."));
            }
        }
    }

    /// Checks the movie at `path`, which replaces one of `frames` frames.
    fn movie(&mut self, path: PathBuf, file: &str, frames: usize) -> Option<Movie> {
        let info = match native::inspect(&path) {
            Ok(info) => info,
            Err(error) => {
                let what =
                    format!("isn't a video Nagisa can read: {error}. Export it as H.264 or HEVC.");
                self.problem(file, what);
                return None;
            }
        };
        let found = info.duration.as_secs_f64();
        let (numerator, denominator) = ending::FRAME_DURATION;
        let expected = images::to_f64(frames) * f64::from(numerator) / f64::from(denominator);
        if (found - expected).abs() > LENGTH_TOLERANCE {
            let what = format!(
                "lasts {found:.1} s, but the game's movie lasts {expected:.1} s. Make it as long, \
                 to within a second."
            );
            self.problem(file, what);
        }
        if !ASPECTS.contains(&info.aspect) {
            let (width, height) = info.size;
            let what = format!(
                "is {width}×{height} pixels, which isn't widescreen. Export it at 16:9, such as \
                 1280×720, or at the Vita's 960×544."
            );
            self.problem(file, what);
        }
        Some(Movie {
            path,
            has_matrix: info.has_matrix,
            has_audio: info.has_audio,
        })
    }
}

/// What is wrong with a file that is none of `known`: its capitals, or that the folder takes `only`
/// other files.
fn misplaced(name: &str, known: &[&str], only: &str) -> String {
    known
        .iter()
        .find(|known| **known != name && known.eq_ignore_ascii_case(name))
        .map_or_else(
            || format!("is nothing Nagisa can use. {only}"),
            |known| format!("must be called {known}, with the same capitals."),
        )
}

fn is_clutter(name: &str) -> bool {
    // macOS writes a `._` file beside each file on drives that aren't its own.
    name.starts_with("._")
        || [".DS_Store", "Thumbs.db", "desktop.ini"]
            .iter()
            .any(|clutter| clutter.eq_ignore_ascii_case(name))
}

fn picture_extension(extension: &str) -> Option<&'static str> {
    ["png", "g00"]
        .into_iter()
        .find(|known| known.eq_ignore_ascii_case(extension))
}

/// The g00 the patch reads whose name is `name` in any case.
fn steam_picture(name: &str) -> Option<&'static str> {
    steam_pictures().find(|known| known.eq_ignore_ascii_case(name))
}

/// Every g00 the patch reads.
fn steam_pictures() -> impl Iterator<Item = &'static str> {
    STEAM_G00
        .iter()
        .chain(&STEAM_ENDING_G00)
        .chain(&STEAM_DANGOPEDIA_G00)
        .map(|&(known, _)| known)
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

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::steam_pictures;

    #[test]
    fn the_translators_guide_lists_every_picture_once_and_no_other() {
        let guide = include_str!("../../../docs/translating.md");
        let (_, rest) = guide
            .split_once("These pictures can be replaced:")
            .expect("the list's introduction");
        let (list, _) = rest
            .split_once("### Visible parts of a picture")
            .expect("the section after the list");
        let listed: Vec<&str> = list
            .lines()
            .filter_map(|line| line.strip_prefix("- "))
            .flat_map(|line| line.split('`').skip(1).step_by(2))
            .collect();
        let once: BTreeSet<&str> = listed.iter().copied().collect();
        assert_eq!(once.len(), listed.len(), "a picture is listed twice");
        assert_eq!(once, steam_pictures().collect());
    }
}
