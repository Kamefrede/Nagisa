//! Flow test of the movie encode against the real opening. It runs only when
//! `CLANNADVITA_VITA_DIR` (the decrypted `PCSG00415` folder) and `CLANNADVITA_STEAM_DIR` (the
//! Steam `CLANNAD` folder) are set. Game data never enters the repo.

use std::fs;
use std::path::PathBuf;

use native::{
    Frames, Recipe, StreamKind, Yuv420, decode_movie, encode_frames, encode_movie, probe,
};

/// The opening recipe of `docs/technical.md#the-opening`, cut to its first 120 frames.
const SHORT_OPENING: Recipe<'static> = Recipe {
    filters: "fps=30000/1001,trim=end_frame=120,setpts=PTS-STARTPTS,crop=1264:716:8:2,\
              scale=960:544:flags=lanczos+accurate_rnd+full_chroma_int,setsar=1,format=yuv420p,\
              setparams=color_primaries=bt709:color_trc=bt709:colorspace=bt709:range=tv",
    bitrate_kbps: 6000,
    preset: "medium",
    profile: "high",
    x264_params: "level=3.1:ref=3:bframes=3:b-pyramid=none:b-adapt=2:direct=auto:weightp=2:\
                  keyint=200:min-keyint=20:scenecut=40:me=umh:subme=7:merange=24:trellis=1:\
                  psy-rd=0.60,0.00:deblock=-2,-2:aq-mode=1:aq-strength=1.0:rc-lookahead=90:\
                  no-fast-pskip=1:vbv-maxrate=15000:vbv-bufsize=15000:nal-hrd=vbr",
};

fn inputs() -> Option<(PathBuf, PathBuf)> {
    let (Some(vita), Some(steam)) = (
        std::env::var_os("CLANNADVITA_VITA_DIR"),
        std::env::var_os("CLANNADVITA_STEAM_DIR"),
    ) else {
        eprintln!("skipped: set CLANNADVITA_VITA_DIR and CLANNADVITA_STEAM_DIR to run this test");
        return None;
    };
    Some((
        PathBuf::from(steam).join("mov").join("op00_kfx.wmv"),
        PathBuf::from(vita).join("op00.mp4"),
    ))
}

#[test]
fn encodes_the_opening_for_the_vita_player_with_its_own_audio() {
    let Some((wmv, vita_mp4)) = inputs() else {
        return;
    };
    let work = tempfile::tempdir().unwrap();
    let (first, second) = (work.path().join("a.mp4"), work.path().join("b.mp4"));

    encode_movie(&wmv, &vita_mp4, &first, &SHORT_OPENING, &|_, _| {}).unwrap();
    encode_movie(&wmv, &vita_mp4, &second, &SHORT_OPENING, &|_, _| {}).unwrap();

    let bytes = fs::read(&first).unwrap();
    assert!(bytes == fs::read(&second).unwrap(), "two encodes differ");
    assert_eq!(&bytes[4..12], b"ftypmp42");

    let streams = probe(&first).unwrap();
    let original = probe(&vita_mp4).unwrap();
    assert_eq!(streams.len(), 2);
    let (audio, video) = (&streams[0], &streams[1]);
    let original_audio = original
        .iter()
        .find(|stream| stream.kind == StreamKind::Audio)
        .unwrap();
    assert_eq!(audio.kind, StreamKind::Audio);
    assert_eq!(audio.packets, original_audio.packets);
    assert!(
        audio.payload == original_audio.payload,
        "the audio isn't copied as it is"
    );

    assert_eq!(video.kind, StreamKind::Video);
    assert_eq!(video.codec, "h264");
    assert_eq!((video.width, video.height), (960, 544));
    assert_eq!((video.profile, video.level), (100, 31));
    assert_eq!(video.color_primaries, 1, "BT.709");
    assert_eq!(video.packets, 120);
}

/// The opening's x264 shape over drawn RGB frames, as the ending uses it.
const DRAWN: Recipe<'static> = Recipe {
    filters: "scale=out_color_matrix=bt709:out_range=tv:flags=accurate_rnd+full_chroma_int,\
              format=yuv420p,\
              setparams=color_primaries=bt709:color_trc=bt709:colorspace=bt709:range=tv",
    ..SHORT_OPENING
};

#[test]
fn encodes_drawn_frames_the_same_every_time() {
    let Some((_, vita_mp4)) = inputs() else {
        return;
    };
    let draw = |index: usize, rgb: &mut [u8]| {
        for (offset, value) in rgb.iter_mut().enumerate() {
            *value = u8::try_from((offset / 3 + index * 7) % 251).unwrap();
        }
    };
    let frames = Frames {
        width: 960,
        height: 544,
        frame_duration: (1001, 30000),
        count: 90,
        draw: &draw,
    };
    let work = tempfile::tempdir().unwrap();
    let (first, second) = (work.path().join("a.mp4"), work.path().join("b.mp4"));

    encode_frames(&frames, &vita_mp4, &first, &DRAWN).unwrap();
    encode_frames(&frames, &vita_mp4, &second, &DRAWN).unwrap();

    let bytes = fs::read(&first).unwrap();
    assert!(bytes == fs::read(&second).unwrap(), "two encodes differ");
    let streams = probe(&first).unwrap();
    assert_eq!(streams[0].kind, StreamKind::Audio);
    let video = &streams[1];
    assert_eq!((video.width, video.height, video.packets), (960, 544, 90));
    assert_eq!((video.profile, video.level), (100, 31));
    assert_eq!(video.color_primaries, 1, "BT.709");
}

/// Frames edited during the encode come out edited, and decoding hands over the frames the
/// encode sees.
#[test]
fn encodes_the_edits_made_to_decoded_frames() {
    let Some((wmv, vita_mp4)) = inputs() else {
        return;
    };
    let work = tempfile::tempdir().unwrap();
    let out = work.path().join("edited.mp4");
    // A grey square in even frames.
    let square = |index: usize, picture: &mut Yuv420| {
        if index.is_multiple_of(2) {
            for row in 100..200 {
                picture.planes[0][row * picture.width + 100..row * picture.width + 200].fill(128);
            }
        }
    };
    encode_movie(&wmv, &vita_mp4, &out, &SHORT_OPENING, &square).unwrap();

    let mut seen = Vec::new();
    decode_movie(&out, "format=yuv420p", &mut |index, picture| {
        assert_eq!((picture.width, picture.height), (960, 544));
        let row = &picture.planes[0][150 * 960 + 100..150 * 960 + 200];
        let off_grey = row
            .iter()
            .map(|&value| u32::from(value.abs_diff(128)))
            .sum::<u32>()
            / 100;
        seen.push((index, off_grey));
    })
    .unwrap();
    assert_eq!(seen.len(), 120);
    for (index, off_grey) in seen {
        if index % 2 == 0 {
            assert!(off_grey < 3, "frame {index} lost its square");
        }
    }
}
