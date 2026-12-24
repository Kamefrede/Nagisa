//! Encoding a movie for the Vita: take its picture from a decoded file or from frames the caller
//! draws, run it through a filter chain, encode it two-pass with libx264, and mux it into an MP4
//! next to an audio track copied from another file.
//!
//! The recipe is the opening check's (`docs/technical.md#the-opening`), done in one process instead
//! of the ffmpeg CLI: no lossless master in between, the source is decoded or drawn once per pass.

use std::ffi::{CStr, CString, c_int};
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::ptr;
use std::time::Duration;

use ffmpeg_sys_next as ff;

use crate::ffi::{
    CStringError, CodecContext, Dictionary, FfmpegError, FilterGraph, Frame, InputFormat,
    OutputFormat, Packet, check, path_to_cstring,
};

/// How [`encode_movie`] turns the source picture into the Vita stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Recipe<'a> {
    /// A libavfilter chain from the decoded picture to the encoder's input, such as
    /// `fps=30000/1001,crop=1264:716:8:2,scale=960:544`. Its output sets the stream's size,
    /// frame rate and colour tags.
    pub filters: &'a str,
    pub bitrate_kbps: u32,
    /// An x264 preset name, such as `medium`.
    pub preset: &'a str,
    /// An H.264 profile name, such as `high`.
    pub profile: &'a str,
    /// `:`-separated x264 options, such as `level=3.1:ref=3`.
    pub x264_params: &'a str,
}

#[derive(Debug)]
pub enum MovieError {
    Ffmpeg(FfmpegError),
    Path(CStringError),
    /// The folder for x264's two-pass statistics couldn't be made.
    Io(io::Error),
    /// A recipe string contains a NUL byte.
    Setting(String),
    /// The file has no stream of the kind needed.
    NoStream {
        path: PathBuf,
        kind: StreamKind,
    },
    /// The filter chain passed no frames.
    Empty,
    /// The filter chain doesn't end in YUV 4:2:0, which frame edits need.
    PixelFormat,
    /// The encoder emitted a different number of frames than the filter chain produced.
    FrameCount {
        filtered: usize,
        encoded: usize,
    },
}

impl fmt::Display for MovieError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ffmpeg(error) => error.fmt(f),
            Self::Path(error) => error.fmt(f),
            Self::Io(error) => write!(f, "preparing the encode failed: {error}"),
            Self::Setting(setting) => write!(f, "movie setting {setting:?} contains a NUL byte"),
            Self::NoStream { path, kind } => {
                write!(f, "{} has no {kind} stream", path.display())
            }
            Self::Empty => write!(f, "the filter chain produced no frames"),
            Self::PixelFormat => write!(f, "the filter chain doesn't end in yuv420p"),
            Self::FrameCount { filtered, encoded } => {
                write!(f, "filtered {filtered} frames but encoded {encoded}")
            }
        }
    }
}

impl std::error::Error for MovieError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Ffmpeg(error) => Some(error),
            Self::Path(error) => Some(error),
            Self::Io(error) => Some(error),
            _ => None,
        }
    }
}

impl From<FfmpegError> for MovieError {
    fn from(error: FfmpegError) -> Self {
        Self::Ffmpeg(error)
    }
}

impl From<CStringError> for MovieError {
    fn from(error: CStringError) -> Self {
        Self::Path(error)
    }
}

impl From<io::Error> for MovieError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Encodes the picture of `video` with `recipe` and writes an MP4 to `out`: the first audio
/// stream of `audio` copied packet for packet as track 1, then the H.264 stream as track 2.
///
/// `edit` gets each frame after the filter chain, with its index, and may change it before it
/// is encoded. Each pass calls it once per frame in order, so it must make the same change every
/// time. The chain must end in YUV 4:2:0.
///
/// The output is byte-identical across runs and machines with the same ffmpeg and x264 build,
/// as long as `edit` is deterministic.
///
/// # Errors
///
/// Fails when a path or setting can't be passed to ffmpeg, an input lacks the stream it is read
/// for, ffmpeg rejects the input or the recipe, or the frame count would change in the encoder.
pub fn encode_movie(
    video: &Path,
    audio: &Path,
    out: &Path,
    recipe: &Recipe<'_>,
    edit: &(dyn Fn(usize, &mut Yuv420) + Sync),
) -> Result<(), MovieError> {
    // x264 and the muxers report at the info level, which would drown the patcher's progress.
    // SAFETY: sets a global integer that ffmpeg reads before each message.
    unsafe { ff::av_log_set_level(ff::AV_LOG_ERROR) };
    let work = tempfile::tempdir()?;
    let options = EncoderOptions::new(recipe, &path_to_cstring(&work.path().join("x264.stats"))?)?;
    let filters =
        CString::new(recipe.filters).map_err(|_| MovieError::Setting(recipe.filters.to_owned()))?;

    let mut edit = |index: usize, picture: &mut Yuv420| edit(index, picture);
    encode_pass(video, &filters, Some(&options), None, &mut edit)?;
    let mut muxer = Muxer::new(audio, out)?;
    encode_pass(video, &filters, Some(&options), Some(&mut muxer), &mut edit)?;
    muxer.finish()
}

/// A frame in planar YUV 4:2:0: the luma plane, then the two chroma planes at half the width
/// and height, each packed row after row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Yuv420 {
    pub width: usize,
    pub height: usize,
    pub planes: [Vec<u8>; 3],
}

impl Yuv420 {
    /// The width and height of plane `index`.
    #[must_use]
    pub const fn plane_size(&self, index: usize) -> (usize, usize) {
        if index == 0 {
            (self.width, self.height)
        } else {
            (self.width.div_ceil(2), self.height.div_ceil(2))
        }
    }
}

/// Decodes the picture of `video` through the filter chain `filters`, which must end in YUV
/// 4:2:0, and hands each frame to `on_frame` with its index, as [`encode_movie`] would encode
/// them.
///
/// # Errors
///
/// Fails when the path or chain can't be passed to ffmpeg, the file has no video stream,
/// ffmpeg rejects it or the chain, or the chain ends in another pixel format.
pub fn decode_movie(
    video: &Path,
    filters: &str,
    on_frame: &mut dyn FnMut(usize, &Yuv420),
) -> Result<(), MovieError> {
    // SAFETY: sets a global integer that ffmpeg reads before each message.
    unsafe { ff::av_log_set_level(ff::AV_LOG_ERROR) };
    let filters = CString::new(filters).map_err(|_| MovieError::Setting(filters.to_owned()))?;
    let mut visit = |index: usize, picture: &mut Yuv420| on_frame(index, picture);
    encode_pass(video, &filters, None, None, &mut visit)
}

/// A picture the caller draws frame by frame, for [`encode_frames`].
pub struct Frames<'a> {
    pub width: u16,
    pub height: u16,
    /// How long each frame lasts, as a fraction of a second: `(1001, 30000)` for 29.97 fps.
    pub frame_duration: (i32, i32),
    pub count: usize,
    /// Fills frame `index` as packed RGB24, rows top to bottom, `width × height × 3` bytes. Each
    /// pass calls it once per frame in order, so it must draw the same frame every time.
    pub draw: &'a (dyn Fn(usize, &mut [u8]) + Sync),
}

/// Encodes the frames `frames` draws with `recipe` and writes an MP4 to `out`.
///
/// The file is laid out as [`encode_movie`] does: the first audio stream of `audio` copied packet
/// for packet as track 1, then the H.264 stream as track 2. The recipe's filter chain starts from
/// RGB24.
///
/// The output is byte-identical across runs and machines with the same ffmpeg and x264 build,
/// as long as `draw` is deterministic.
///
/// # Errors
///
/// Fails when a path or setting can't be passed to ffmpeg, `audio` has no audio stream, ffmpeg
/// rejects the recipe, or the frame count would change in the encoder.
pub fn encode_frames(
    frames: &Frames<'_>,
    audio: &Path,
    out: &Path,
    recipe: &Recipe<'_>,
) -> Result<(), MovieError> {
    // SAFETY: sets a global integer that ffmpeg reads before each message.
    unsafe { ff::av_log_set_level(ff::AV_LOG_ERROR) };
    let work = tempfile::tempdir()?;
    let options = EncoderOptions::new(recipe, &path_to_cstring(&work.path().join("x264.stats"))?)?;
    let filters =
        CString::new(recipe.filters).map_err(|_| MovieError::Setting(recipe.filters.to_owned()))?;

    draw_pass(frames, &filters, &options, None)?;
    let mut muxer = Muxer::new(audio, out)?;
    draw_pass(frames, &filters, &options, Some(&mut muxer))?;
    muxer.finish()
}

/// One draw → filter → encode pass over `frames`, as [`encode_pass`] does for a file.
fn draw_pass(
    frames: &Frames<'_>,
    filters: &CStr,
    options: &EncoderOptions,
    muxer: Option<&mut Muxer>,
) -> Result<(), MovieError> {
    let (num, den) = frames.frame_duration;
    let time_base = ff::AVRational { num, den };
    let mut keep = |_: usize, _: &mut Yuv420| {};
    let mut pipeline = Pipeline::new(filters, Some(options), time_base, muxer, &mut keep)?;
    let row_len = usize::from(frames.width) * 3;
    let mut picture = vec![0; row_len * usize::from(frames.height)];
    let mut frame = Frame::new()?;
    for index in 0..frames.count {
        if pipeline.closed {
            break;
        }
        (frames.draw)(index, &mut picture);
        // SAFETY: the frame is owned and blank: new, or emptied by the buffer source, which takes
        // its references. These fields describe the buffer `av_frame_get_buffer` allocates.
        unsafe {
            let raw = frame.as_ptr();
            (*raw).width = i32::from(frames.width);
            (*raw).height = i32::from(frames.height);
            (*raw).format = ff::AVPixelFormat::AV_PIX_FMT_RGB24 as c_int;
            (*raw).sample_aspect_ratio = ff::AVRational { num: 1, den: 1 };
            (*raw).pts = i64::try_from(index).unwrap_or(i64::MAX);
        }
        // SAFETY: the frame's size and format are set, and it holds no buffer yet.
        check(
            unsafe { ff::av_frame_get_buffer(frame.as_ptr(), 0) },
            "av_frame_get_buffer",
        )?;
        // SAFETY: `av_frame_get_buffer` allocated `height` rows of at least `row_len` bytes,
        // `linesize[0]` apart, at `data[0]`.
        unsafe {
            let raw = frame.as_ptr();
            let stride = usize::try_from((*raw).linesize[0]).unwrap_or_default();
            let data = (*raw).data[0];
            for (row, pixels) in picture.chunks_exact(row_len).enumerate() {
                ptr::copy_nonoverlapping(pixels.as_ptr(), data.add(row * stride), row_len);
            }
        }
        pipeline.push(&frame)?;
        frame.unref();
    }
    pipeline.finish()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamKind {
    Video,
    Audio,
    Other,
}

impl fmt::Display for StreamKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Video => "video",
            Self::Audio => "audio",
            Self::Other => "other",
        })
    }
}

/// What a container says about one of its streams, plus its packets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamInfo {
    pub kind: StreamKind,
    /// ffmpeg's codec name, such as `h264` or `aac`.
    pub codec: String,
    pub width: i32,
    pub height: i32,
    /// ffmpeg's `AV_PROFILE_*` value.
    pub profile: i32,
    /// `level_idc` for H.264, such as 31 for level 3.1.
    pub level: i32,
    /// ffmpeg's `AVColorPrimaries` value, 1 for BT.709.
    pub color_primaries: u32,
    /// The stream's packets in file order, concatenated.
    pub payload: Vec<u8>,
    pub packets: usize,
}

/// Lists the streams of the container at `path` in order, reading every packet.
///
/// # Errors
///
/// Fails when the path can't be passed to ffmpeg or the file doesn't demux.
pub fn probe(path: &Path) -> Result<Vec<StreamInfo>, MovieError> {
    let input = InputFormat::open(&path_to_cstring(path)?)?;
    // SAFETY: the format context is open.
    check(
        unsafe { ff::avformat_find_stream_info(input.as_ptr(), ptr::null_mut()) },
        "avformat_find_stream_info",
    )?;
    let mut streams = Vec::new();
    for index in 0..stream_count(&input) {
        // SAFETY: `index` is below the stream count, and the parameters are plain data.
        let info = unsafe {
            let parameters = (*stream(&input, index)).codecpar;
            let kind = match (*parameters).codec_type {
                ff::AVMediaType::AVMEDIA_TYPE_VIDEO => StreamKind::Video,
                ff::AVMediaType::AVMEDIA_TYPE_AUDIO => StreamKind::Audio,
                _ => StreamKind::Other,
            };
            let codec = CStr::from_ptr(ff::avcodec_get_name((*parameters).codec_id))
                .to_string_lossy()
                .into_owned();
            StreamInfo {
                kind,
                codec,
                width: (*parameters).width,
                height: (*parameters).height,
                profile: (*parameters).profile,
                level: (*parameters).level,
                color_primaries: (*parameters).color_primaries as u32,
                payload: Vec::new(),
                packets: 0,
            }
        };
        streams.push(info);
    }
    let mut packet = Packet::new()?;
    while read_packet(&input, &mut packet)? {
        // SAFETY: `av_read_frame` filled the packet with `size` bytes at `data`.
        let (index, data) = unsafe {
            let raw = packet.as_ptr();
            let len = usize::try_from((*raw).size).unwrap_or_default();
            let data = if len == 0 {
                &[][..]
            } else {
                std::slice::from_raw_parts((*raw).data, len)
            };
            (
                usize::try_from((*raw).stream_index).unwrap_or_default(),
                data,
            )
        };
        if let Some(info) = streams.get_mut(index) {
            info.payload.extend_from_slice(data);
            info.packets += 1;
        }
        packet.unref();
    }
    Ok(streams)
}

/// What [`inspect`] finds in a movie file.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MovieInfo {
    /// The picture's width and height in pixels.
    pub size: (i32, i32),
    /// The width over the height the picture shows at, which differs from the pixels' when they
    /// aren't square.
    pub aspect: f64,
    pub duration: Duration,
    /// Whether the file says which YUV matrix, such as BT.709's, its colours use.
    pub has_matrix: bool,
    pub has_audio: bool,
}

/// Reads the shape of the movie at `path`, and decodes its first frame to prove that it can be.
///
/// # Errors
///
/// Fails when the path can't be passed to ffmpeg, the file has no video stream, or its first frame
/// doesn't decode.
pub fn inspect(path: &Path) -> Result<MovieInfo, MovieError> {
    // The error says what is wrong, so ffmpeg needn't.
    // SAFETY: sets a global integer that ffmpeg reads before each message.
    unsafe { ff::av_log_set_level(ff::AV_LOG_QUIET) };
    let (input, stream_index, decoder) = open_decoder(path)?;
    let source = stream(&input, usize::try_from(stream_index).unwrap_or_default());
    let mut frame = Frame::new()?;
    decode_first(&input, stream_index, &decoder, &mut frame)?;
    // SAFETY: the frame is filled, and the stream belongs to the open input. These fields are
    // plain data.
    let (size, aspect, has_matrix) = unsafe {
        let raw = frame.as_ptr();
        let pixel = ff::av_guess_sample_aspect_ratio(input.as_ptr(), source, raw);
        let pixel_aspect = if pixel.num > 0 && pixel.den > 0 {
            f64::from(pixel.num) / f64::from(pixel.den)
        } else {
            1.0
        };
        let size = ((*raw).width, (*raw).height);
        (
            size,
            f64::from(size.0) * pixel_aspect / f64::from(size.1),
            (*raw).colorspace != ff::AVColorSpace::AVCOL_SPC_UNSPECIFIED,
        )
    };
    // SAFETY: the stream and the input are open, and the rest is arithmetic.
    let microseconds = unsafe {
        if (*source).duration == ff::AV_NOPTS_VALUE {
            (*input.as_ptr()).duration
        } else {
            ff::av_rescale_q((*source).duration, (*source).time_base, ff::AV_TIME_BASE_Q)
        }
    };
    let has_audio = (0..stream_count(&input)).any(|index| {
        // SAFETY: `index` is below the stream count, and the parameters are plain data.
        let kind = unsafe { (*(*stream(&input, index)).codecpar).codec_type };
        kind == ff::AVMediaType::AVMEDIA_TYPE_AUDIO
    });
    Ok(MovieInfo {
        size,
        aspect,
        duration: Duration::from_micros(u64::try_from(microseconds).unwrap_or_default()),
        has_matrix,
        has_audio,
    })
}

/// Decodes the first frame of stream `stream_index` into `frame`.
fn decode_first(
    input: &InputFormat,
    stream_index: c_int,
    decoder: &CodecContext,
    frame: &mut Frame,
) -> Result<(), MovieError> {
    let mut packet = Packet::new()?;
    loop {
        let more = read_packet(input, &mut packet)?;
        // SAFETY: the packet is empty, or `av_read_frame` filled it.
        if more && unsafe { (*packet.as_ptr()).stream_index } != stream_index {
            packet.unref();
            continue;
        }
        let sent = if more {
            packet.as_ptr().cast_const()
        } else {
            ptr::null()
        };
        // SAFETY: the decoder is open; a null packet starts draining it.
        check(
            unsafe { ff::avcodec_send_packet(decoder.as_ptr(), sent) },
            "avcodec_send_packet",
        )?;
        packet.unref();
        // SAFETY: the decoder is open and the frame is owned.
        let received = unsafe { ff::avcodec_receive_frame(decoder.as_ptr(), frame.as_ptr()) };
        if !(more && received == ff::AVERROR(ff::EAGAIN)) {
            check(received, "avcodec_receive_frame")?;
            return Ok(());
        }
    }
}

fn stream_count(input: &InputFormat) -> usize {
    // SAFETY: the format context is open; the field is plain data.
    usize::try_from(unsafe { (*input.as_ptr()).nb_streams }).unwrap_or_default()
}

/// The stream at `index`, which the caller keeps below [`stream_count`].
fn stream(input: &InputFormat, index: usize) -> *mut ff::AVStream {
    // SAFETY: the caller keeps `index` below `nb_streams`, the length of `streams`.
    unsafe { *(*input.as_ptr()).streams.add(index) }
}

/// Reads the next packet. `false` at the end of the file.
fn read_packet(input: &InputFormat, packet: &mut Packet) -> Result<bool, FfmpegError> {
    // SAFETY: the input is open and the packet is owned and empty.
    let read = unsafe { ff::av_read_frame(input.as_ptr(), packet.as_ptr()) };
    if read == ff::AVERROR_EOF {
        return Ok(false);
    }
    check(read, "av_read_frame")?;
    Ok(true)
}

/// Opens `path` and finds its best stream of `kind`, returning the input and the stream index.
fn open_stream(
    path: &Path,
    kind: StreamKind,
) -> Result<(InputFormat, c_int, *const ff::AVCodec), MovieError> {
    let input = InputFormat::open(&path_to_cstring(path)?)?;
    // SAFETY: the format context is open.
    check(
        unsafe { ff::avformat_find_stream_info(input.as_ptr(), ptr::null_mut()) },
        "avformat_find_stream_info",
    )?;
    let media = match kind {
        StreamKind::Video => ff::AVMediaType::AVMEDIA_TYPE_VIDEO,
        _ => ff::AVMediaType::AVMEDIA_TYPE_AUDIO,
    };
    let mut codec = ptr::null();
    // SAFETY: the format context is open; ffmpeg stores a registry codec in `codec`.
    let index =
        unsafe { ff::av_find_best_stream(input.as_ptr(), media, -1, -1, &raw mut codec, 0) };
    if index < 0 {
        return Err(MovieError::NoStream {
            path: path.to_owned(),
            kind,
        });
    }
    Ok((input, index, codec))
}

/// Opens `video` and a decoder for its best video stream, returning the stream's index too.
fn open_decoder(video: &Path) -> Result<(InputFormat, c_int, CodecContext), MovieError> {
    let (input, stream_index, codec) = open_stream(video, StreamKind::Video)?;
    let source = stream(&input, usize::try_from(stream_index).unwrap_or_default());
    let decoder = CodecContext::new(codec)?;
    // SAFETY: the context is unopened and the parameters belong to the open input.
    check(
        unsafe { ff::avcodec_parameters_to_context(decoder.as_ptr(), (*source).codecpar) },
        "avcodec_parameters_to_context",
    )?;
    // SAFETY: the context was allocated for `codec`, and no options are passed.
    check(
        unsafe { ff::avcodec_open2(decoder.as_ptr(), codec, ptr::null_mut()) },
        "avcodec_open2 (video decoder)",
    )?;
    Ok((input, stream_index, decoder))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pass {
    First,
    Second,
}

struct EncoderOptions {
    preset: CString,
    profile: CString,
    x264_params: CString,
    stats: CString,
    bitrate: i64,
}

impl EncoderOptions {
    fn new(recipe: &Recipe<'_>, stats: &CString) -> Result<Self, MovieError> {
        let c_string =
            |text: &str| CString::new(text).map_err(|_| MovieError::Setting(text.to_owned()));
        Ok(Self {
            preset: c_string(recipe.preset)?,
            profile: c_string(recipe.profile)?,
            x264_params: c_string(recipe.x264_params)?,
            stats: stats.clone(),
            bitrate: i64::from(recipe.bitrate_kbps) * 1000,
        })
    }
}

/// One decode → filter → `edit` → encode pass over `video`. The first pass only writes x264's
/// statistics; the second hands its packets to `muxer`. Without `options` nothing is encoded.
fn encode_pass(
    video: &Path,
    filters: &CStr,
    options: Option<&EncoderOptions>,
    muxer: Option<&mut Muxer>,
    edit: &mut dyn FnMut(usize, &mut Yuv420),
) -> Result<(), MovieError> {
    let (input, stream_index, decoder) = open_decoder(video)?;
    let source = stream(&input, usize::try_from(stream_index).unwrap_or_default());
    // SAFETY: the stream and the format context are open; these fields are plain data.
    let (time_base, start) = unsafe {
        let time_base = (*source).time_base;
        let start_time = (*input.as_ptr()).start_time;
        // Like the ffmpeg CLI, the timeline starts at the file's start time, so filters that
        // place frames by time, such as `fps`, see the same timestamps.
        let start = if start_time == ff::AV_NOPTS_VALUE {
            0
        } else {
            ff::av_rescale_q(start_time, ff::AV_TIME_BASE_Q, time_base)
        };
        (time_base, start)
    };

    let mut pipeline = Pipeline::new(filters, options, time_base, muxer, edit)?;
    let mut packet = Packet::new()?;
    let mut frame = Frame::new()?;
    while !pipeline.closed && read_packet(&input, &mut packet)? {
        // SAFETY: `av_read_frame` filled the packet.
        if unsafe { (*packet.as_ptr()).stream_index } == stream_index {
            // SAFETY: the decoder is open and the packet is filled.
            check(
                unsafe { ff::avcodec_send_packet(decoder.as_ptr(), packet.as_ptr()) },
                "avcodec_send_packet",
            )?;
            receive_frames(&decoder, &mut frame, start, &mut pipeline)?;
        }
        packet.unref();
    }
    // SAFETY: the decoder is open; a null packet starts draining it.
    check(
        unsafe { ff::avcodec_send_packet(decoder.as_ptr(), ptr::null()) },
        "avcodec_send_packet (flush)",
    )?;
    receive_frames(&decoder, &mut frame, start, &mut pipeline)?;
    pipeline.finish()
}

fn receive_frames(
    decoder: &CodecContext,
    frame: &mut Frame,
    start: i64,
    pipeline: &mut Pipeline<'_>,
) -> Result<(), MovieError> {
    loop {
        // SAFETY: the decoder is open and the frame is owned.
        let received = unsafe { ff::avcodec_receive_frame(decoder.as_ptr(), frame.as_ptr()) };
        if is_drained(received) {
            return Ok(());
        }
        check(received, "avcodec_receive_frame")?;
        // SAFETY: the decoder just filled the frame; the timestamp fields are plain data.
        unsafe {
            let raw = frame.as_ptr();
            (*raw).pts = (*raw).best_effort_timestamp.saturating_sub(start);
        }
        pipeline.push(frame)?;
        frame.unref();
    }
}

const fn is_drained(code: c_int) -> bool {
    code == ff::AVERROR(ff::EAGAIN) || code == ff::AVERROR_EOF
}

/// Filter graph and encoder. Both open on the first frame, once its size and format are known.
struct Pipeline<'a> {
    filters: &'a CStr,
    /// `None` decodes and filters only, for [`decode_movie`].
    options: Option<&'a EncoderOptions>,
    edit: &'a mut dyn FnMut(usize, &mut Yuv420),
    picture: Yuv420,
    time_base: ff::AVRational,
    muxer: Option<&'a mut Muxer>,
    graph: Option<Graph>,
    encoder: Option<CodecContext>,
    filtered: Frame,
    packet: Packet,
    frames_in: usize,
    frames_out: usize,
    /// The chain takes no more frames.
    closed: bool,
}

struct Graph {
    // Owns the filter contexts below; they live exactly as long as the graph.
    _owner: FilterGraph,
    source: *mut ff::AVFilterContext,
    sink: *mut ff::AVFilterContext,
}

impl<'a> Pipeline<'a> {
    fn new(
        filters: &'a CStr,
        options: Option<&'a EncoderOptions>,
        time_base: ff::AVRational,
        muxer: Option<&'a mut Muxer>,
        edit: &'a mut dyn FnMut(usize, &mut Yuv420),
    ) -> Result<Self, MovieError> {
        Ok(Self {
            filters,
            options,
            edit,
            picture: Yuv420 {
                width: 0,
                height: 0,
                planes: [Vec::new(), Vec::new(), Vec::new()],
            },
            time_base,
            muxer,
            graph: None,
            encoder: None,
            filtered: Frame::new()?,
            packet: Packet::new()?,
            frames_in: 0,
            frames_out: 0,
            closed: false,
        })
    }

    const fn pass(&self) -> Pass {
        if self.muxer.is_some() {
            Pass::Second
        } else {
            Pass::First
        }
    }

    /// Filters and encodes one decoded frame. ffmpeg takes the frame's buffers.
    fn push(&mut self, frame: &Frame) -> Result<(), MovieError> {
        if self.graph.is_none() {
            self.graph = Some(self.open_graph(frame)?);
        }
        let Some(graph) = &self.graph else {
            return Ok(());
        };
        let (source, sink) = (graph.source, graph.sink);
        // SAFETY: `source` belongs to the open graph; ffmpeg takes the frame's references.
        let added = unsafe { ff::av_buffersrc_add_frame(source, frame.as_ptr()) };
        // A chain that ends early, such as one with `trim`, refuses further frames.
        if added == ff::AVERROR_EOF {
            self.closed = true;
        } else {
            check(added, "av_buffersrc_add_frame")?;
        }
        self.drain_graph(sink)
    }

    fn drain_graph(&mut self, sink: *mut ff::AVFilterContext) -> Result<(), MovieError> {
        loop {
            // SAFETY: `sink` belongs to the open graph and the frame is owned.
            let received = unsafe { ff::av_buffersink_get_frame(sink, self.filtered.as_ptr()) };
            if is_drained(received) {
                return Ok(());
            }
            check(received, "av_buffersink_get_frame")?;
            self.edit_frame()?;
            let Some(options) = self.options else {
                self.frames_in += 1;
                self.filtered.unref();
                continue;
            };
            if self.encoder.is_none() {
                let encoder = self.open_encoder(sink, options)?;
                if let Some(muxer) = self.muxer.as_deref_mut() {
                    muxer.add_video(&encoder)?;
                }
                self.encoder = Some(encoder);
            }
            self.frames_in += 1;
            // SAFETY: the frame was just filled by the sink. x264 would otherwise copy the
            // source's frame types; the recipe decides them instead.
            unsafe {
                (*self.filtered.as_ptr()).pict_type = ff::AVPictureType::AV_PICTURE_TYPE_NONE;
            }
            self.encode(true)?;
            self.filtered.unref();
        }
    }

    fn open_graph(&self, frame: &Frame) -> Result<Graph, MovieError> {
        // SAFETY: the frame is filled; these fields are plain data.
        let (width, height, format, aspect) = unsafe {
            let frame = frame.as_ptr();
            (
                (*frame).width,
                (*frame).height,
                (*frame).format,
                (*frame).sample_aspect_ratio,
            )
        };
        let source_args = CString::new(format!(
            "video_size={width}x{height}:pix_fmt={format}:time_base={}/{}:pixel_aspect={}/{}",
            self.time_base.num,
            self.time_base.den,
            aspect.num,
            aspect.den.max(1),
        ))
        .map_err(|_| MovieError::Setting(String::from("buffer source arguments")))?;

        let graph = FilterGraph::new()?;
        let source = create_filter(&graph, c"buffer", c"in", Some(&source_args))?;
        let sink = create_filter(&graph, c"buffersink", c"out", None)?;
        parse_chain(&graph, self.filters, source, sink)?;
        // SAFETY: the graph is fully linked.
        check(
            unsafe { ff::avfilter_graph_config(graph.as_ptr(), ptr::null_mut()) },
            "avfilter_graph_config",
        )?;
        Ok(Graph {
            _owner: graph,
            source,
            sink,
        })
    }

    /// Hands the filtered frame to `edit` as packed planes and writes the planes back.
    fn edit_frame(&mut self) -> Result<(), MovieError> {
        let frame = self.filtered.as_ptr();
        // SAFETY: the sink just filled the frame; these fields are plain data.
        let (width, height, format) = unsafe { ((*frame).width, (*frame).height, (*frame).format) };
        if format != ff::AVPixelFormat::AV_PIX_FMT_YUV420P as c_int {
            return Err(MovieError::PixelFormat);
        }
        // SAFETY: the frame is filled; ffmpeg copies its data if a buffer is shared.
        check(
            unsafe { ff::av_frame_make_writable(frame) },
            "av_frame_make_writable",
        )?;
        let picture = &mut self.picture;
        picture.width = usize::try_from(width).unwrap_or_default();
        picture.height = usize::try_from(height).unwrap_or_default();
        for index in 0..3 {
            let (plane_width, plane_height) = picture.plane_size(index);
            let plane = &mut picture.planes[index];
            plane.resize(plane_width * plane_height, 0);
            // SAFETY: a yuv420p frame of this size has `plane_height` rows of at least
            // `plane_width` bytes, `linesize[index]` apart, at `data[index]`.
            unsafe {
                let stride = usize::try_from((*frame).linesize[index]).unwrap_or_default();
                let data = (*frame).data[index];
                for (row, pixels) in plane.chunks_exact_mut(plane_width).enumerate() {
                    ptr::copy_nonoverlapping(
                        data.add(row * stride),
                        pixels.as_mut_ptr(),
                        plane_width,
                    );
                }
            }
        }
        (self.edit)(self.frames_in, picture);
        for index in 0..3 {
            let (plane_width, _) = picture.plane_size(index);
            // SAFETY: as above; the frame is writable.
            unsafe {
                let stride = usize::try_from((*frame).linesize[index]).unwrap_or_default();
                let data = (*frame).data[index];
                for (row, pixels) in picture.planes[index].chunks_exact(plane_width).enumerate() {
                    ptr::copy_nonoverlapping(pixels.as_ptr(), data.add(row * stride), plane_width);
                }
            }
        }
        Ok(())
    }

    fn open_encoder(
        &self,
        sink: *mut ff::AVFilterContext,
        options: &EncoderOptions,
    ) -> Result<CodecContext, MovieError> {
        // SAFETY: looks the encoder up in ffmpeg's static registry.
        let codec = unsafe { ff::avcodec_find_encoder_by_name(c"libx264".as_ptr()) };
        if codec.is_null() {
            return Err(FfmpegError {
                operation: "avcodec_find_encoder_by_name (libx264)",
                code: ff::AVERROR_ENCODER_NOT_FOUND,
            }
            .into());
        }
        let encoder = CodecContext::new(codec)?;
        let pass_flag = match self.pass() {
            Pass::First => ff::AV_CODEC_FLAG_PASS1,
            Pass::Second => ff::AV_CODEC_FLAG_PASS2,
        };
        // SAFETY: the context is fresh and unopened, the frame was just filled by the sink, and
        // `sink` belongs to the open graph. Colour properties are copied as ffmpeg's CLI does.
        unsafe {
            let context = encoder.as_ptr();
            let frame = self.filtered.as_ptr();
            (*context).width = (*frame).width;
            (*context).height = (*frame).height;
            (*context).pix_fmt = ff::AVPixelFormat::AV_PIX_FMT_YUV420P;
            (*context).sample_aspect_ratio = (*frame).sample_aspect_ratio;
            (*context).color_range = (*frame).color_range;
            (*context).color_primaries = (*frame).color_primaries;
            (*context).color_trc = (*frame).color_trc;
            (*context).colorspace = (*frame).colorspace;
            (*context).chroma_sample_location = (*frame).chroma_location;
            (*context).time_base = ff::av_buffersink_get_time_base(sink);
            (*context).framerate = ff::av_buffersink_get_frame_rate(sink);
            (*context).bit_rate = options.bitrate;
            // With VBV on, each x264 frame thread plans its rate against the live size estimates
            // of the frames other threads are still encoding, so more than one thread makes the
            // output depend on timing. One thread keeps every build byte-identical.
            (*context).thread_count = 1;
            // MP4 keeps SPS and PPS in the track header. Both passes set it, so they agree.
            (*context).flags |= (pass_flag | ff::AV_CODEC_FLAG_GLOBAL_HEADER).cast_signed();
        }
        let mut dictionary = Dictionary::new();
        dictionary.set(c"preset", &options.preset)?;
        dictionary.set(c"profile", &options.profile)?;
        dictionary.set(c"x264-params", &options.x264_params)?;
        dictionary.set(c"stats", &options.stats)?;
        // SAFETY: the context was allocated for `codec`; ffmpeg consumes the options it knows.
        check(
            unsafe { ff::avcodec_open2(encoder.as_ptr(), codec, dictionary.as_mut_ptr()) },
            "avcodec_open2 (libx264)",
        )?;
        Ok(encoder)
    }

    /// Sends the filtered frame to the encoder, or flushes it, and passes on every packet.
    fn encode(&mut self, with_frame: bool) -> Result<(), MovieError> {
        let Some(encoder) = &self.encoder else {
            return Ok(());
        };
        let frame = if with_frame {
            self.filtered.as_ptr()
        } else {
            ptr::null_mut()
        };
        // SAFETY: the encoder is open; `frame` is a filled frame or null to flush.
        check(
            unsafe { ff::avcodec_send_frame(encoder.as_ptr(), frame) },
            "avcodec_send_frame",
        )?;
        loop {
            // SAFETY: the encoder is open and the packet is owned.
            let received =
                unsafe { ff::avcodec_receive_packet(encoder.as_ptr(), self.packet.as_ptr()) };
            if is_drained(received) {
                return Ok(());
            }
            check(received, "avcodec_receive_packet")?;
            self.frames_out += 1;
            if let Some(muxer) = self.muxer.as_deref_mut() {
                // SAFETY: the encoder is open; the field is plain data.
                let time_base = unsafe { (*encoder.as_ptr()).time_base };
                muxer.write_video(&mut self.packet, time_base)?;
            }
            self.packet.unref();
        }
    }

    fn finish(mut self) -> Result<(), MovieError> {
        let Some(graph) = &self.graph else {
            return Err(MovieError::Empty);
        };
        let (source, sink) = (graph.source, graph.sink);
        // SAFETY: `source` belongs to the open graph; a null frame marks the end of input.
        let closed = unsafe { ff::av_buffersrc_add_frame(source, ptr::null_mut()) };
        if closed != ff::AVERROR_EOF {
            check(closed, "av_buffersrc_add_frame (flush)")?;
        }
        self.drain_graph(sink)?;
        if self.frames_in == 0 {
            return Err(MovieError::Empty);
        }
        if self.options.is_none() {
            return Ok(());
        }
        self.encode(false)?;
        if self.frames_out != self.frames_in {
            return Err(MovieError::FrameCount {
                filtered: self.frames_in,
                encoded: self.frames_out,
            });
        }
        Ok(())
    }
}

fn create_filter(
    graph: &FilterGraph,
    filter: &CStr,
    name: &CStr,
    args: Option<&CStr>,
) -> Result<*mut ff::AVFilterContext, FfmpegError> {
    // SAFETY: looks the filter up in ffmpeg's static registry.
    let definition = unsafe { ff::avfilter_get_by_name(filter.as_ptr()) };
    if definition.is_null() {
        return Err(FfmpegError {
            operation: "avfilter_get_by_name",
            code: ff::AVERROR_FILTER_NOT_FOUND,
        });
    }
    let mut context = ptr::null_mut();
    let args = args.map_or(ptr::null(), CStr::as_ptr);
    // SAFETY: `graph` is valid, `definition` is a registered filter, and the strings are
    // NUL-terminated; on success the graph owns the new context.
    check(
        unsafe {
            ff::avfilter_graph_create_filter(
                &raw mut context,
                definition,
                name.as_ptr(),
                args,
                ptr::null_mut(),
                graph.as_ptr(),
            )
        },
        "avfilter_graph_create_filter",
    )?;
    Ok(context)
}

/// Parses `chain` into `graph` between `source` and `sink`.
fn parse_chain(
    graph: &FilterGraph,
    chain: &CStr,
    source: *mut ff::AVFilterContext,
    sink: *mut ff::AVFilterContext,
) -> Result<(), FfmpegError> {
    // SAFETY: plain allocations; both are freed below whether parsing succeeds or not.
    let (mut outputs, mut inputs) =
        unsafe { (ff::avfilter_inout_alloc(), ff::avfilter_inout_alloc()) };
    let parsed = if outputs.is_null() || inputs.is_null() {
        Err(FfmpegError::out_of_memory("avfilter_inout_alloc"))
    } else {
        // SAFETY: both lists are freshly allocated, and the filter contexts belong to `graph`.
        // The names are duplicated, because `avfilter_inout_free` frees them.
        unsafe {
            (*outputs).name = ff::av_strdup(c"in".as_ptr());
            (*outputs).filter_ctx = source;
            (*outputs).pad_idx = 0;
            (*outputs).next = ptr::null_mut();
            (*inputs).name = ff::av_strdup(c"out".as_ptr());
            (*inputs).filter_ctx = sink;
            (*inputs).pad_idx = 0;
            (*inputs).next = ptr::null_mut();
            check(
                ff::avfilter_graph_parse_ptr(
                    graph.as_ptr(),
                    chain.as_ptr(),
                    &raw mut inputs,
                    &raw mut outputs,
                    ptr::null_mut(),
                ),
                "avfilter_graph_parse_ptr",
            )
            .map(|_| ())
        }
    };
    // SAFETY: each list is null or owned here, and freed exactly once.
    unsafe {
        ff::avfilter_inout_free(&raw mut inputs);
        ff::avfilter_inout_free(&raw mut outputs);
    }
    parsed
}

/// The output MP4: the copied audio track first, then the video track, interleaved by time.
struct Muxer {
    output: OutputFormat,
    audio: InputFormat,
    audio_index: c_int,
    audio_time_base: ff::AVRational,
    audio_packet: Packet,
    /// `audio_packet` holds a packet that isn't written yet.
    audio_pending: bool,
    audio_done: bool,
    video_stream: *mut ff::AVStream,
}

const AUDIO_TRACK: c_int = 0;
const VIDEO_TRACK: c_int = 1;

impl Muxer {
    fn new(audio: &Path, out: &Path) -> Result<Self, MovieError> {
        let (input, audio_index, _) = open_stream(audio, StreamKind::Audio)?;
        let source = stream(&input, usize::try_from(audio_index).unwrap_or_default());
        let output = OutputFormat::create(c"mp4", &path_to_cstring(out)?)?;
        // SAFETY: the output context is open. Bit-exact output leaves out the muxer's version
        // string, so the file depends only on its inputs.
        let track = unsafe {
            (*output.as_ptr()).flags |= ff::AVFMT_FLAG_BITEXACT;
            ff::avformat_new_stream(output.as_ptr(), ptr::null())
        };
        if track.is_null() {
            return Err(FfmpegError::out_of_memory("avformat_new_stream").into());
        }
        // SAFETY: both streams are valid; ffmpeg copies the parameters and their extradata.
        let audio_time_base = unsafe {
            check(
                ff::avcodec_parameters_copy((*track).codecpar, (*source).codecpar),
                "avcodec_parameters_copy",
            )?;
            (*(*track).codecpar).codec_tag = 0;
            (*track).time_base = (*source).time_base;
            (*source).time_base
        };
        Ok(Self {
            output,
            audio: input,
            audio_index,
            audio_time_base,
            audio_packet: Packet::new()?,
            audio_pending: false,
            audio_done: false,
            video_stream: ptr::null_mut(),
        })
    }

    /// Adds the video track for the opened `encoder` and writes the header.
    fn add_video(&mut self, encoder: &CodecContext) -> Result<(), MovieError> {
        // SAFETY: the output context is open and has no header yet.
        let track = unsafe { ff::avformat_new_stream(self.output.as_ptr(), ptr::null()) };
        if track.is_null() {
            return Err(FfmpegError::out_of_memory("avformat_new_stream").into());
        }
        // SAFETY: the encoder is open, so its parameters and extradata are final.
        unsafe {
            check(
                ff::avcodec_parameters_from_context((*track).codecpar, encoder.as_ptr()),
                "avcodec_parameters_from_context",
            )?;
            (*track).time_base = (*encoder.as_ptr()).time_base;
            (*track).avg_frame_rate = (*encoder.as_ptr()).framerate;
        }
        self.video_stream = track;
        let mut options = Dictionary::new();
        options.set(c"brand", c"mp42")?;
        // SAFETY: the output has both streams and an open file; ffmpeg consumes the options it
        // knows.
        check(
            unsafe { ff::avformat_write_header(self.output.as_ptr(), options.as_mut_ptr()) },
            "avformat_write_header",
        )?;
        Ok(())
    }

    /// Writes one encoded video packet, after every audio packet that starts no later.
    fn write_video(
        &mut self,
        packet: &mut Packet,
        time_base: ff::AVRational,
    ) -> Result<(), MovieError> {
        // SAFETY: the header is written, so the video track exists with its final time base;
        // the packet is filled by the encoder.
        let (dts, track_time_base) = unsafe {
            let track_time_base = (*self.video_stream).time_base;
            let raw = packet.as_ptr();
            ff::av_packet_rescale_ts(raw, time_base, track_time_base);
            (*raw).stream_index = VIDEO_TRACK;
            ((*raw).dts, track_time_base)
        };
        self.write_audio_until(Some((dts, track_time_base)))?;
        // SAFETY: the packet is filled and belongs to the video track; ffmpeg takes its data.
        check(
            unsafe { ff::av_interleaved_write_frame(self.output.as_ptr(), packet.as_ptr()) },
            "av_interleaved_write_frame (video)",
        )?;
        Ok(())
    }

    /// Writes audio packets up to `limit`, a timestamp and its time base, or all of them.
    fn write_audio_until(
        &mut self,
        limit: Option<(i64, ff::AVRational)>,
    ) -> Result<(), MovieError> {
        while !self.audio_done {
            if !self.audio_pending {
                if !read_packet(&self.audio, &mut self.audio_packet)? {
                    self.audio_done = true;
                    return Ok(());
                }
                // SAFETY: `av_read_frame` filled the packet.
                if unsafe { (*self.audio_packet.as_ptr()).stream_index } != self.audio_index {
                    self.audio_packet.unref();
                    continue;
                }
                self.audio_pending = true;
            }
            // SAFETY: the packet is filled; its timestamp is plain data.
            let dts = unsafe { (*self.audio_packet.as_ptr()).dts };
            if let Some((limit, limit_time_base)) = limit {
                // SAFETY: pure arithmetic on the timestamps.
                let later =
                    unsafe { ff::av_compare_ts(dts, self.audio_time_base, limit, limit_time_base) };
                if later > 0 {
                    return Ok(());
                }
            }
            // SAFETY: the header is written, so the audio track has its final time base; the
            // packet is filled, and ffmpeg takes its data.
            unsafe {
                let raw = self.audio_packet.as_ptr();
                let track = *(*self.output.as_ptr()).streams.add(0);
                ff::av_packet_rescale_ts(raw, self.audio_time_base, (*track).time_base);
                (*raw).stream_index = AUDIO_TRACK;
                (*raw).pos = -1;
                check(
                    ff::av_interleaved_write_frame(self.output.as_ptr(), raw),
                    "av_interleaved_write_frame (audio)",
                )?;
            }
            self.audio_pending = false;
        }
        Ok(())
    }

    fn finish(mut self) -> Result<(), MovieError> {
        if self.video_stream.is_null() {
            return Err(MovieError::Empty);
        }
        self.write_audio_until(None)?;
        // SAFETY: the header is written and every packet is in.
        check(
            unsafe { ff::av_write_trailer(self.output.as_ptr()) },
            "av_write_trailer",
        )?;
        Ok(())
    }
}
