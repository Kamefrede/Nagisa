//! Flow tests of the `overrides` folder on generated pictures and movies.

use std::fs;
use std::path::Path;

use native::{Frames, Recipe};
use patcher::{Movie, Overrides};
use tempfile::TempDir;

/// A plain grey 24-bit g00.
fn g00(width: u16, height: u16) -> Vec<u8> {
    let count = usize::from(width) * usize::from(height);
    let raw_len = u32::try_from(count * 3).unwrap();
    let literals: Vec<u8> = vec![0x80; count * 3]
        .chunks(24)
        .flat_map(|chunk| [&[0xff], chunk].concat())
        .collect();
    let mut bytes = vec![0];
    bytes.extend(width.to_le_bytes());
    bytes.extend(height.to_le_bytes());
    bytes.extend(u32::try_from(literals.len() + 8).unwrap().to_le_bytes());
    bytes.extend(raw_len.to_le_bytes());
    bytes.extend(literals);
    bytes
}

/// A second of silence, which gives a generated movie its sound.
fn silence(path: &Path) {
    let samples = [0; 16_000];
    let mut wav = b"RIFF".to_vec();
    wav.extend(16_036_u32.to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16_u32.to_le_bytes());
    for value in [1_u16, 1] {
        wav.extend(value.to_le_bytes());
    }
    for value in [8_000_u32, 16_000] {
        wav.extend(value.to_le_bytes());
    }
    for value in [2_u16, 16] {
        wav.extend(value.to_le_bytes());
    }
    wav.extend(b"data");
    wav.extend(16_000_u32.to_le_bytes());
    wav.extend(samples);
    fs::write(path, wav).unwrap();
}

struct Clip {
    size: (u16, u16),
    frame_duration: (i32, i32),
    count: usize,
    /// The chain from RGB to the encoder, which sets the matrix, range and tags.
    filters: &'static str,
}

const TAGGED: &str = "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p,\
                      setparams=color_primaries=bt709:color_trc=bt709:colorspace=bt709:range=tv";

/// Encodes `clip` to `out`, with frame `n` filled with the colour `colour(n)`.
fn encode(clip: &Clip, colour: impl Fn(usize) -> [u8; 3] + Sync, out: &Path) {
    let wav = out.with_extension("wav");
    silence(&wav);
    let frames = Frames {
        width: clip.size.0,
        height: clip.size.1,
        frame_duration: clip.frame_duration,
        count: clip.count,
        draw: &|index, rgb| rgb.as_chunks_mut::<3>().0.fill(colour(index)),
    };
    let recipe = Recipe {
        filters: clip.filters,
        bitrate_kbps: 2000,
        preset: "ultrafast",
        profile: "high",
        x264_params: "keyint=50",
    };
    native::encode_frames(&frames, &wav, out, &recipe).unwrap();
    fs::remove_file(wav).unwrap();
}

/// The middle pixel of each frame, as luma and both chromas, after the replacement's filters.
fn converted(path: &Path, frames: usize) -> Vec<[u8; 3]> {
    let info = native::inspect(path).unwrap();
    let movie = Movie {
        path: path.to_owned(),
        has_matrix: info.has_matrix,
        has_audio: info.has_audio,
    };
    let mut middles = Vec::new();
    native::decode_movie(path, &movie.filters(frames), &mut |_, picture| {
        assert_eq!((picture.width, picture.height), (960, 544));
        middles.push([0, 1, 2].map(|plane| {
            let (width, height) = picture.plane_size(plane);
            picture.planes[plane][height / 2 * width + width / 2]
        }));
    })
    .unwrap();
    middles
}

fn problems(translation: &Path, steam: &Path) -> Vec<String> {
    let overrides = Overrides::load(translation, steam);
    overrides.problems.iter().map(ToString::to_string).collect()
}

#[test]
fn every_misplaced_file_is_reported_at_once() {
    let temp = TempDir::new().unwrap();
    let (steam, translation) = (temp.path().join("steam"), temp.path().join("translation"));
    let folder = translation.join("overrides");
    let pictures = folder.join("g00");
    fs::create_dir_all(steam.join("g00")).unwrap();
    assert!(
        problems(&translation, &steam).is_empty(),
        "no folder is fine"
    );

    fs::create_dir_all(&pictures).unwrap();
    for name in ["SCLA0419", "SCLA0420", "ED2_JA1"] {
        fs::write(steam.join(format!("g00/{name}.g00")), g00(8, 4)).unwrap();
    }
    fs::write(pictures.join("SCLA0419.g00"), g00(8, 4)).unwrap();
    for name in ["translation.json", "Seen.txt", "README.md", "Readme.txt"] {
        fs::write(translation.join(name), "").unwrap();
    }
    for clutter in [".DS_Store", "Thumbs.db", "desktop.ini", "._SCLA0419.g00"] {
        fs::write(translation.join(clutter), "").unwrap();
        fs::write(folder.join(clutter), "").unwrap();
        fs::write(pictures.join(clutter), "").unwrap();
    }
    let overrides = Overrides::load(&translation, &steam);
    assert_eq!(overrides.problems, []);
    assert_eq!(
        overrides.pictures.into_iter().collect::<Vec<_>>(),
        [("SCLA0419", pictures.join("SCLA0419.g00"))]
    );

    fs::write(folder.join("OP00.mp4"), "").unwrap();
    fs::write(folder.join("ed00.mp4"), "not a movie").unwrap();
    fs::write(folder.join("notes.txt"), "").unwrap();
    fs::write(pictures.join("SCLA0420.png"), "").unwrap();
    fs::write(pictures.join("SCLA0420.g00"), "").unwrap();
    fs::write(pictures.join("SCLA9999.png"), "").unwrap();
    fs::write(pictures.join("ed2_ja1.PNG"), "").unwrap();
    fs::write(pictures.join("ED2_JA1.g00"), g00(9, 4)).unwrap();
    fs::write(pictures.join("SCLA0419.psd"), "").unwrap();
    fs::create_dir(pictures.join("old")).unwrap();
    fs::rename(translation.join("Seen.txt"), translation.join("SEEN.TXT")).unwrap();
    fs::write(translation.join("translation.json.bak"), "").unwrap();
    let found = problems(&translation, &steam);
    let expected = [
        "SEEN.TXT: must be called Seen.txt, with the same capitals.",
        "translation.json.bak: is nothing Nagisa can use. The translation folder takes",
        "overrides/OP00.mp4: must be called op00.mp4, with the same capitals.",
        "overrides/ed00.mp4: isn't a video Nagisa can read: ",
        "overrides/g00/SCLA0419.psd: is nothing Nagisa can use.",
        "overrides/g00/SCLA9999.png: replaces no picture that Nagisa takes from Steam.",
        "overrides/g00/ed2_ja1.PNG: must be called ED2_JA1.png, with the same capitals.",
        "overrides/g00/old: is nothing Nagisa can use.",
        "overrides/g00: has both SCLA0420.png and SCLA0420.g00. Keep one of them.",
        "overrides/g00/ED2_JA1.g00: is 9×4 pixels, but Steam's picture is 8×4.",
        "overrides/notes.txt: is nothing Nagisa can use.",
    ];
    assert_eq!(found.len(), expected.len(), "{found:#?}");
    for (message, start) in found.iter().zip(expected) {
        assert!(message.starts_with(start), "{message}");
    }
}

#[test]
fn a_movie_must_be_as_long_as_the_games_and_widescreen() {
    let temp = TempDir::new().unwrap();
    // The game's opening lasts 152.35 s.
    let folder = temp.path().join("overrides");
    fs::create_dir(&folder).unwrap();
    let half_seconds = |size, count, name| {
        let clip = Clip {
            size,
            frame_duration: (1, 2),
            count,
            filters: TAGGED,
        };
        encode(&clip, |_| [90; 3], &folder.join(name));
    };
    half_seconds((320, 180), 306, "op00.mp4");
    let overrides = Overrides::load(temp.path(), temp.path());
    assert_eq!(overrides.problems, []);
    let opening = overrides.opening.unwrap();
    assert!(opening.has_audio && opening.has_matrix);
    assert!(overrides.ending.is_none());

    half_seconds((320, 240), 301, "op00.mp4");
    assert_eq!(
        problems(temp.path(), temp.path()),
        [
            "overrides/op00.mp4: lasts 150.0 s, but the game's movie lasts 152.4 s. Make it as \
             long, to within a second.",
            "overrides/op00.mp4: is 320×240 pixels, which isn't widescreen. Export it at 16:9, \
             such as 1280×720, or at the Vita's 960×544."
        ]
    );
}

#[test]
fn a_movie_of_any_frame_rate_becomes_the_vitas_frames() {
    const FRAMES: usize = 90;
    let temp = TempDir::new().unwrap();
    let path = temp.path().join("clip.mp4");
    // Three seconds are wanted. The shorter clips hold their last frame.
    for (frame_duration, count) in [
        ((1, 24), 72),
        ((1, 25), 50),
        ((1, 30), 120),
        ((1, 60), 180),
        ((1001, 30000), 90),
    ] {
        let clip = Clip {
            size: (640, 360),
            frame_duration,
            count,
            filters: TAGGED,
        };
        let grey = |index: usize| [u8::try_from(20 + index).unwrap_or(u8::MAX); 3];
        encode(&clip, grey, &path);
        let shown = converted(&path, FRAMES);
        assert_eq!(shown.len(), FRAMES, "{frame_duration:?}");
        for (index, [luma, _, _]) in shown.into_iter().enumerate() {
            let seconds = images::to_f64(index) * 1.001 / 30.0;
            let source = seconds * f64::from(frame_duration.1) / f64::from(frame_duration.0);
            let held = source.min(images::to_f64(count - 1));
            let expected = 16.0 + (20.0 + held).min(255.0) * 219.0 / 255.0;
            assert!(
                (f64::from(luma) - expected).abs() < 3.0,
                "{frame_duration:?}, frame {index}: {luma} instead of {expected}"
            );
        }
    }
}

#[test]
fn colours_survive_whatever_the_movie_says_of_them() {
    // BT.709 limited range for the colour below.
    const EXPECTED: [u8; 3] = [92, 105, 190];
    let temp = TempDir::new().unwrap();
    let path = temp.path().join("clip.mp4");
    for (name, filters) in [
        ("BT.709", TAGGED),
        (
            "sRGB",
            "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p,\
             setparams=color_primaries=bt709:color_trc=iec61966-2-1:colorspace=bt709:range=tv",
        ),
        (
            "BT.601",
            "scale=out_color_matrix=smpte170m:out_range=tv,format=yuv420p,\
             setparams=color_primaries=smpte170m:color_trc=smpte170m:colorspace=smpte170m:\
             range=tv",
        ),
        (
            "full range",
            "scale=out_color_matrix=bt709:out_range=pc,format=yuv420p,\
             setparams=color_primaries=bt709:color_trc=bt709:colorspace=bt709:range=pc",
        ),
        (
            "untagged",
            "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p,\
             setparams=color_primaries=unknown:color_trc=unknown:colorspace=unknown:range=unknown",
        ),
    ] {
        let clip = Clip {
            size: (1280, 720),
            frame_duration: (1, 25),
            count: 5,
            filters,
        };
        encode(&clip, |_| [200, 60, 40], &path);
        assert_eq!(
            native::inspect(&path).unwrap().has_matrix,
            name != "untagged",
            "{name}"
        );
        for shown in converted(&path, 5) {
            for (value, expected) in shown.into_iter().zip(EXPECTED) {
                assert!(value.abs_diff(expected) <= 2, "{name}: {shown:?}");
            }
        }
    }
}
