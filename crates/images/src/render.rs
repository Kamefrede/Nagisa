//! Patcher-rendered English for the images Steam has no fitting art for.
//!
//! Each image of `render.tsv` starts from the original pixels. Its steps run in order: erase
//! steps rebuild the background under the Japanese, text steps draw English with the bundled
//! fonts, and fade steps build fade-in atlases. Archive images come back as `pt2` images in
//! their own format (paletted ones become RGBA, as the v1.0 patch did). The choice buttons' art
//! also grows the taller buttons of [`crate::choice`]. Manual pages come back as paletted PNGs on
//! their original palette.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use translation::{LineId, Place, Problem, Translation, line_id, line_name, plain};

use crate::Error;
use crate::choice;
use crate::erase::erase;
use crate::icon::{self, Icon};
use crate::raster::Rgba;
use crate::spec::{Fade, Operation, Spec, Style, Target, specs, styles};
use crate::text::{self, TextError, blur_mask, composite, sample, to_f32};

/// Story lines drawn into images, as `@seen:<scene>:<item>:<script>:<message>` in `render.tsv`.
const SEEN_PREFIX: &str = "@seen:";

/// A rendered image next to its original.
#[derive(Debug, Clone)]
pub struct Rendered {
    pub spec: Spec,
    pub original: Rgba,
    pub image: Rgba,
    pub output: Output,
}

/// What the patcher writes for a rendered image.
#[derive(Debug, Clone)]
pub enum Output {
    /// An image for its `.tbl` archive.
    Archive(pt2::Image),
    /// A PNG for `sce_sys/manual/NNN.png`.
    Manual(Vec<u8>),
}

/// Renders every image of `render.tsv`.
///
/// `vita_dir` is the decrypted `PCSG00415` folder and `steam_dir` the Steam `CLANNAD` folder,
/// whose `Seen.txt` supplies the Steam lines some images show, unless `translation` has its own.
/// `translation` holds the other texts.
///
/// # Errors
///
/// Fails when a file is missing or corrupt, `translation` lacks a text, or a step doesn't fit its
/// image.
pub fn render_all(
    vita_dir: &Path,
    steam_dir: &Path,
    translation: &Translation,
) -> Result<Vec<Rendered>, Error> {
    render_specs(vita_dir, steam_dir, translation, specs(translation)?)
}

/// Renders the given specs of `translation`, as [`render_all`] does for all of them.
///
/// # Errors
///
/// Fails when a file is missing or corrupt, or a step doesn't fit its image. Texts that can't be
/// drawn or don't fit are told all at once.
pub fn render_specs(
    vita_dir: &Path,
    steam_dir: &Path,
    translation: &Translation,
    specs: Vec<Spec>,
) -> Result<Vec<Rendered>, Error> {
    let styles = styles()?;
    let icons = icon::load(vita_dir)?;
    let mut archives: HashMap<&'static str, tblpak::Archive> = HashMap::new();
    let mut scripts = None;
    let mut rendered = Vec::new();
    let mut problems = Vec::new();
    for spec in specs {
        let lines = story_lines(&spec, steam_dir, translation, &mut scripts)?;
        let render = |before: &Rgba| match render(&spec, before, &styles, &icons, &lines) {
            Err(Error::Problems(found)) => Ok(Err(found)),
            image => image.map(Ok),
        };
        match spec.target {
            Target::Archive { archive, id } => {
                let original = read_archive(&mut archives, vita_dir, archive, id)?;
                let before = Rgba::from_bytes(
                    usize::from(original.width),
                    usize::from(original.height),
                    &original.to_rgba(),
                );
                let after = match render(&before)? {
                    Ok(after) => after,
                    Err(found) => {
                        problems.extend(found);
                        continue;
                    }
                };
                let image = if (archive, id) == choice::FRAME {
                    choice::with_tall_buttons(&original, &after)?
                } else {
                    to_pt2(&original, &after)
                };
                let output = Output::Archive(image);
                rendered.push(Rendered {
                    spec,
                    original: before,
                    image: after,
                    output,
                });
            }
            Target::Manual { page } => {
                let path = vita_dir
                    .join("sce_sys/manual")
                    .join(format!("{page:03}.png"));
                let bytes = std::fs::read(&path).map_err(|source| Error::Io {
                    path: path.clone(),
                    source,
                })?;
                let page_image = crate::manual::Page::decode(&bytes)
                    .map_err(|reason| Error::Manual { page, reason })?;
                let before = page_image.rgba();
                let after = match render(&before)? {
                    Ok(after) => after,
                    Err(found) => {
                        problems.extend(found);
                        continue;
                    }
                };
                let output = Output::Manual(
                    page_image
                        .encode(&after)
                        .map_err(|reason| Error::Manual { page, reason })?,
                );
                rendered.push(Rendered {
                    spec,
                    original: before,
                    image: after,
                    output,
                });
            }
        }
    }
    if problems.is_empty() {
        Ok(rendered)
    } else {
        Err(Error::Problems(problems))
    }
}

/// Reads image `id` of `archive`, opening each archive once.
pub fn read_archive(
    archives: &mut HashMap<&'static str, tblpak::Archive>,
    vita_dir: &Path,
    archive: &'static str,
    id: u32,
) -> Result<pt2::Image, Error> {
    let opened = match archives.entry(archive) {
        std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
        std::collections::hash_map::Entry::Vacant(entry) => {
            let path = vita_dir.join(format!("{archive}.tbl"));
            let opened = tblpak::Archive::open(&path)
                .map_err(|source| Error::Archive { archive, source })?;
            entry.insert(opened)
        }
    };
    let bytes = opened
        .read(id)
        .map_err(|source| Error::Archive { archive, source })?;
    pt2::Image::decode(&bytes).map_err(|source| Error::Image {
        archive,
        id,
        source,
    })
}

/// Steam's script, and its translation when there is one that reads.
struct Scripts {
    steam: reallive::Seen,
    translated: Option<reallive::Seen>,
}

impl Scripts {
    fn read(steam_dir: &Path, translation: &Translation) -> Result<Self, Error> {
        let read =
            |path: PathBuf| std::fs::read(&path).map_err(|source| Error::Io { path, source });
        let path = steam_dir.join("Seen.txt");
        let steam = reallive::Seen::new(read(path.clone())?)
            .map_err(|source| Error::Seen { path, source })?;
        let translated = translation.seen.clone().map(read).transpose()?;
        Ok(Self {
            steam,
            // The builder reports a translated script that doesn't read.
            translated: translated.and_then(|data| reallive::Seen::new(data).ok()),
        })
    }

    /// The text of a line: that of `translation.json`, then the translated script's, or else
    /// Steam's where the translated script lacks the line, which the builder reports.
    fn line(&self, reference: &Reference, translation: &Translation) -> Option<StoryLine> {
        let &Reference { scene, item, id } = reference;
        let entry = format!("lines.{}", line_name(id));
        if let Some(own) = translation.lines.get(&id) {
            return Some(StoryLine {
                place: Place::json(entry),
                text: plain(own),
            });
        }
        let line = |seen: &reallive::Seen| {
            let mut items = seen.scene(scene).ok()??.items().ok()?;
            match (item < items.len()).then(|| items.swap_remove(item))? {
                reallive::Item::Line(line) => Some(line.plain_text()),
                reallive::Item::Choice(_) => None,
            }
        };
        let translated = self.translated.as_ref().and_then(line).map(|mut text| {
            reallive::replace_characters(&mut text, &translation.characters);
            text
        });
        Some(StoryLine {
            place: Place::seen(format!("scene {scene}, line {item} ({entry})")),
            text: translated.or_else(|| line(&self.steam))?,
        })
    }
}

/// A story line that an image shows, and where the translator wrote it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoryLine {
    pub place: Place,
    pub text: String,
}

/// What `@seen:<scene>:<item>:<script>:<message>` names.
struct Reference {
    scene: u16,
    item: usize,
    id: LineId,
}

impl Reference {
    fn parse(reference: &str) -> Option<Self> {
        let mut parts = reference.strip_prefix(SEEN_PREFIX)?.splitn(3, ':');
        Some(Self {
            scene: parts.next()?.parse().ok()?,
            item: parts.next()?.parse().ok()?,
            id: line_id(parts.next()?)?,
        })
    }
}

/// The story lines the spec's fade steps name, by their `@seen:` reference.
fn story_lines(
    spec: &Spec,
    steam_dir: &Path,
    translation: &Translation,
    scripts: &mut Option<Scripts>,
) -> Result<HashMap<&'static str, StoryLine>, Error> {
    let mut lines = HashMap::new();
    for step in &spec.steps {
        let Operation::Fade(Fade { text, .. }) = step.operation else {
            continue;
        };
        let bad = |reason| Error::Step {
            line: step.line,
            reason,
        };
        let reference = Reference::parse(text)
            .ok_or_else(|| bad("a story line is @seen:<scene>:<item>:<script>:<message>"))?;
        let scripts = match scripts {
            Some(scripts) => scripts,
            None => scripts.insert(Scripts::read(steam_dir, translation)?),
        };
        let line = scripts
            .line(&reference, translation)
            .ok_or_else(|| bad("the Steam line does not exist"))?;
        lines.insert(text, line);
    }
    Ok(lines)
}

/// Runs a spec's steps on a copy of `original`.
///
/// `icons` are the button icons of `icons.tsv`, as [`icon::load`] cuts them. `lines` maps each
/// `@seen:` reference of the spec to its story line.
///
/// # Errors
///
/// Fails when a step leaves the image or names an unknown style, and with every text that can't be
/// drawn or doesn't fit.
pub fn render<S: std::hash::BuildHasher>(
    spec: &Spec,
    original: &Rgba,
    styles: &[Style],
    icons: &[Icon],
    lines: &HashMap<&'static str, StoryLine, S>,
) -> Result<Rgba, Error> {
    let mut canvas = original.clone();
    let mut problems = Vec::new();
    for step in &spec.steps {
        let bad = |reason| Error::Step {
            line: step.line,
            reason,
        };
        let rect = step.rect;
        if rect.x + rect.width > canvas.width || rect.y + rect.height > canvas.height {
            return Err(bad("the rectangle leaves the image"));
        }
        let find = |name: &str| {
            styles
                .iter()
                .find(|style| style.name == name)
                .ok_or_else(|| bad("unknown style"))
        };
        let boxed = (to_i64(rect.x), to_i64(rect.y), rect.width, rect.height);
        match &step.operation {
            Operation::Erase(method) => {
                let source = match *method {
                    crate::spec::Erase::Copy(x, y) => Some((x + rect.width, y + rect.height)),
                    crate::spec::Erase::Column(x, y) => Some((x + 1, y + rect.height)),
                    _ => None,
                };
                if source
                    .is_some_and(|(right, bottom)| right > canvas.width || bottom > canvas.height)
                {
                    return Err(bad("the copy source leaves the image"));
                }
                erase(&mut canvas, rect, *method);
            }
            Operation::Text {
                name,
                styles: names,
                options,
                text,
            } => {
                let used: Vec<&Style> = names
                    .iter()
                    .map(|name| find(name))
                    .collect::<Result<_, _>>()?;
                match text::draw(text, &used, icons, *options, boxed) {
                    Ok(layer) => composite(&mut canvas, &layer, options.rotate, boxed),
                    Err(error) => {
                        let place = Place::json(name);
                        problems.push(Problem::of_text(place, text, &error.to_string()));
                    }
                }
            }
            Operation::Fade(fade) => {
                let style = find(fade.style)?;
                let StoryLine { place, text } = lines
                    .get(fade.text)
                    .ok_or_else(|| bad("the story line was not loaded"))?;
                if rect.y + fade.pitch * (fade.frames - 1) + rect.height > canvas.height {
                    return Err(bad("the frames leave the image"));
                }
                if text.trim().is_empty() {
                    let what = "is blank, but an image shows it.";
                    problems.push(Problem::new(place.clone(), what));
                } else if let Err(error) = fade_frames(&mut canvas, rect, fade, style, text) {
                    problems.push(Problem::of_text(place.clone(), text, &error.to_string()));
                }
            }
        }
    }
    if problems.is_empty() {
        Ok(canvas)
    } else {
        Err(Error::Problems(problems))
    }
}

/// Draws a fade-in atlas: frame `k` holds the line stretched wide and flat, blurred and faint,
/// and the last frame holds it sharp. The curves approximate the original atlases.
fn fade_frames(
    canvas: &mut Rgba,
    rect: crate::spec::Rect,
    fade: &Fade,
    style: &Style,
    text: &str,
) -> Result<(), TextError> {
    let options = crate::spec::TextOptions {
        align: crate::spec::Align::Centre,
        wrap: false,
        top: false,
        rotate: 0.0,
    };
    let boxed = (to_i64(rect.x), to_i64(rect.y), rect.width, rect.height);
    let line = text::draw(text, &[style], &[], options, boxed)?;
    let alpha: Vec<f32> = line.pixels.iter().map(|pixel| pixel[3]).collect();
    let (width, height) = (line.width, line.height);
    let (centre_x, centre_y) = (to_f32(width) / 2.0, to_f32(height) / 2.0);
    let colour = [
        f32::from(style.colour[0]) / 255.0,
        f32::from(style.colour[1]) / 255.0,
        f32::from(style.colour[2]) / 255.0,
    ];
    let last = to_f32(fade.frames - 1);
    for frame in 0..fade.frames {
        let remaining = (last - to_f32(frame)) / last;
        let stretch_x = 2.2_f32.mul_add(remaining * remaining, 1.0);
        let stretch_y = 0.8_f32.mul_add(-remaining.powf(1.5), 1.0);
        let mut warped = vec![0.0; alpha.len()];
        for y in 0..height {
            for x in 0..width {
                let sx = (to_f32(x) - centre_x) / stretch_x + centre_x;
                let sy = (to_f32(y) - centre_y) / stretch_y + centre_y;
                warped[y * width + x] = sample(&alpha, width, height, sx, sy);
            }
        }
        let blurred = text::blur_axis(&warped, width, height, 24.0 * remaining * remaining, true);
        let blurred = blur_mask(&blurred, width, height, 0.0_f32.max(1.2 * remaining));
        let strength = remaining.powf(0.8).mul_add(-0.85, 1.0);
        let top = to_i64(fade.pitch * frame);
        for y in 0..height {
            for x in 0..width {
                let cx = line.left + to_i64(x);
                let cy = line.top + to_i64(y) + top;
                // Each frame stays inside its own band of the atlas.
                if cx < to_i64(rect.x)
                    || cx >= to_i64(rect.x + rect.width)
                    || cy < to_i64(rect.y + fade.pitch * frame)
                    || cy >= to_i64(rect.y + fade.pitch * frame + rect.height)
                {
                    continue;
                }
                let value = (blurred[y * width + x] * strength).min(1.0);
                if value <= 0.0 {
                    continue;
                }
                let (Ok(px), Ok(py)) = (usize::try_from(cx), usize::try_from(cy)) else {
                    continue;
                };
                let premultiplied = colour.map(|channel| channel * value);
                text::over(
                    &mut canvas.pixels[py * canvas.width + px],
                    premultiplied,
                    value,
                );
            }
        }
    }
    Ok(())
}

/// The new archive image: the original's header with the rendered pixels.
fn to_pt2(original: &pt2::Image, canvas: &Rgba) -> pt2::Image {
    let pixels = match original.pixels {
        pt2::Pixels::Rgb(_) => pt2::Pixels::Rgb(
            canvas
                .pixels
                .iter()
                .flat_map(|&[red, green, blue, _]| [red, green, blue])
                .collect(),
        ),
        pt2::Pixels::Rgba(_) | pt2::Pixels::Indexed(_) => pt2::Pixels::Rgba(canvas.to_bytes()),
    };
    let full = pt2::Rect {
        x: 0,
        y: 0,
        width: original.width,
        height: original.height,
    };
    let bounds = if original.bounds == full || matches!(pixels, pt2::Pixels::Rgb(_)) {
        original.bounds
    } else {
        canvas
            .opaque_bounds()
            .and_then(|(x, y, width, height)| {
                Some(pt2::Rect {
                    x: u16::try_from(x).ok()?,
                    y: u16::try_from(y).ok()?,
                    width: u16::try_from(width).ok()?,
                    height: u16::try_from(height).ok()?,
                })
            })
            .unwrap_or(original.bounds)
    };
    pt2::Image {
        width: original.width,
        height: original.height,
        image_width: original.image_width,
        image_height: original.image_height,
        bounds,
        tag: original.tag,
        filter: original.filter,
        palette: original.palette.clone(),
        pixels,
    }
}

fn to_i64(value: usize) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::Step;

    #[test]
    fn every_spec_parses_and_names_known_styles() {
        let specs = specs(&Translation::english().unwrap()).unwrap();
        assert_ne!(specs.len(), 0);
        for spec in &specs {
            assert!(!spec.steps.is_empty(), "{:?} has no steps", spec.target);
        }
    }

    /// Renders the one text of the music mode's header onto a blank image.
    fn render_header(completion: &str) -> Result<Rgba, Error> {
        let translation = Translation::parse(&format!(
            r#"{{"language": "Test", "images": {{
                "music_mode_header": {{"completion": "{completion}"}}
            }}}}"#
        ))?;
        let spec = specs(&translation)?
            .into_iter()
            .find(|spec| {
                spec.steps.iter().any(|step| {
                    matches!(&step.operation, Operation::Text { name, .. }
                        if name == "images.music_mode_header.completion")
                })
            })
            .unwrap();
        let blank = Rgba::new(960, 544);
        render(&spec, &blank, &styles()?, &[], &HashMap::new())
    }

    #[test]
    fn a_text_that_cannot_be_drawn_is_named_with_the_reason() {
        assert!(render_header("Completado, ¡sí!").is_ok());
        let problems = |completion| match render_header(completion) {
            Err(Error::Problems(problems)) => {
                problems.iter().map(ToString::to_string).collect::<Vec<_>>()
            }
            other => panic!("{other:?}"),
        };
        assert_eq!(
            problems("Completion 😀"),
            [
                "images.music_mode_header.completion: \"Completion 😀\" has '😀', which the image \
                 fonts lack."
            ]
        );
        let long = problems(&"Completion ".repeat(40));
        assert!(
            long[0].starts_with("images.music_mode_header.completion: \"Completion ")
                && long[0].contains(" px. Shorten it by about "),
            "{long:?}"
        );
    }

    #[test]
    fn steps_stay_in_one_step_kind_order() {
        // Text drawn before an erase of the same pixels would be wiped.
        for spec in specs(&Translation::english().unwrap()).unwrap() {
            let steps: &[Step] = &spec.steps;
            for (index, step) in steps.iter().enumerate() {
                if !matches!(step.operation, Operation::Erase(_)) {
                    continue;
                }
                for earlier in &steps[..index] {
                    if matches!(earlier.operation, Operation::Erase(_)) {
                        continue;
                    }
                    let (a, b) = (earlier.rect, step.rect);
                    let overlaps = a.x < b.x + b.width
                        && b.x < a.x + a.width
                        && a.y < b.y + b.height
                        && b.y < a.y + a.height;
                    assert!(
                        !overlaps,
                        "line {} erases text drawn on line {}",
                        step.line, earlier.line
                    );
                }
            }
        }
    }

    #[test]
    fn manual_texts_draw_button_icons_not_characters() {
        // The Japanese pages draw □ △ ○ × as PlayStation icons; plain characters read as a
        // different symbol.
        for spec in specs(&Translation::english().unwrap()).unwrap() {
            if !matches!(spec.target, Target::Manual { .. }) {
                continue;
            }
            for step in &spec.steps {
                let Operation::Text { text, .. } = &step.operation else {
                    continue;
                };
                let outside_icons: String = text
                    .split("{@")
                    .enumerate()
                    .map(|(index, piece)| {
                        if index == 0 {
                            piece
                        } else {
                            piece.split_once('}').map_or(piece, |(_, rest)| rest)
                        }
                    })
                    .collect();
                assert!(
                    !outside_icons.contains(['□', '△', '○', '×']),
                    "the text of render.tsv line {} writes a button as a character",
                    step.line
                );
            }
        }
    }
}
