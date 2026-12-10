//! Owned ffmpeg objects, freed on drop, and ffmpeg's error codes as a Rust error.

use std::ffi::{CStr, CString, c_char, c_int};
use std::fmt;
use std::path::{Path, PathBuf};
use std::ptr::{self, NonNull};

use ffmpeg_sys_next as ff;

/// A failed ffmpeg call: what was attempted and ffmpeg's error code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FfmpegError {
    pub operation: &'static str,
    pub code: c_int,
}

impl FfmpegError {
    pub(crate) const fn out_of_memory(operation: &'static str) -> Self {
        Self {
            operation,
            code: ff::AVERROR(ff::ENOMEM),
        }
    }
}

impl fmt::Display for FfmpegError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut message = [0 as c_char; 128];
        // SAFETY: `av_strerror` writes at most `message.len()` bytes, NUL-terminated, into `message`.
        let found = unsafe { ff::av_strerror(self.code, message.as_mut_ptr(), message.len()) } == 0;
        let description = if found {
            // SAFETY: `av_strerror` succeeded, so `message` holds a NUL-terminated string.
            unsafe { CStr::from_ptr(message.as_ptr()) }.to_string_lossy()
        } else {
            "unknown error".into()
        };
        write!(
            f,
            "{} failed: {description} ({})",
            self.operation, self.code
        )
    }
}

impl std::error::Error for FfmpegError {}

/// Passes non-negative return values through and turns negative ones into an [`FfmpegError`].
pub const fn check(code: c_int, operation: &'static str) -> Result<c_int, FfmpegError> {
    if code < 0 {
        Err(FfmpegError { operation, code })
    } else {
        Ok(code)
    }
}

/// A string that can't cross into ffmpeg: a non-UTF-8 path, or one with an interior NUL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CStringError(pub PathBuf);

impl fmt::Display for CStringError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} can't be passed to ffmpeg", self.0.display())
    }
}

impl std::error::Error for CStringError {}

/// ffmpeg takes UTF-8 paths on every platform.
pub fn path_to_cstring(path: &Path) -> Result<CString, CStringError> {
    path.to_str()
        .and_then(|text| CString::new(text).ok())
        .ok_or_else(|| CStringError(path.to_path_buf()))
}

macro_rules! owned {
    ($name:ident, $raw:ty, $free:expr) => {
        pub struct $name(NonNull<$raw>);

        impl $name {
            pub const fn as_ptr(&self) -> *mut $raw {
                self.0.as_ptr()
            }
        }

        impl Drop for $name {
            fn drop(&mut self) {
                let mut raw = self.0.as_ptr();
                // SAFETY: `raw` came from the matching allocator and is freed exactly once, here.
                unsafe { $free(&raw mut raw) };
            }
        }
    };
}

owned!(CodecContext, ff::AVCodecContext, ff::avcodec_free_context);
owned!(Frame, ff::AVFrame, ff::av_frame_free);
owned!(Packet, ff::AVPacket, ff::av_packet_free);
owned!(FilterGraph, ff::AVFilterGraph, ff::avfilter_graph_free);
owned!(InputFormat, ff::AVFormatContext, ff::avformat_close_input);

impl CodecContext {
    pub fn new(codec: *const ff::AVCodec) -> Result<Self, FfmpegError> {
        // SAFETY: `codec` is null or a codec from ffmpeg's static registry, as the function accepts.
        let raw = unsafe { ff::avcodec_alloc_context3(codec) };
        NonNull::new(raw)
            .map(Self)
            .ok_or_else(|| FfmpegError::out_of_memory("avcodec_alloc_context3"))
    }
}

impl Frame {
    pub fn new() -> Result<Self, FfmpegError> {
        // SAFETY: plain allocation with no preconditions.
        let raw = unsafe { ff::av_frame_alloc() };
        NonNull::new(raw)
            .map(Self)
            .ok_or_else(|| FfmpegError::out_of_memory("av_frame_alloc"))
    }

    pub fn unref(&mut self) {
        // SAFETY: the frame is valid and owned by `self`.
        unsafe { ff::av_frame_unref(self.as_ptr()) };
    }
}

impl Packet {
    pub fn new() -> Result<Self, FfmpegError> {
        // SAFETY: plain allocation with no preconditions.
        let raw = unsafe { ff::av_packet_alloc() };
        NonNull::new(raw)
            .map(Self)
            .ok_or_else(|| FfmpegError::out_of_memory("av_packet_alloc"))
    }

    pub fn unref(&mut self) {
        // SAFETY: the packet is valid and owned by `self`.
        unsafe { ff::av_packet_unref(self.as_ptr()) };
    }
}

impl FilterGraph {
    pub fn new() -> Result<Self, FfmpegError> {
        // SAFETY: plain allocation with no preconditions.
        let raw = unsafe { ff::avfilter_graph_alloc() };
        NonNull::new(raw)
            .map(Self)
            .ok_or_else(|| FfmpegError::out_of_memory("avfilter_graph_alloc"))
    }
}

impl InputFormat {
    pub fn open(path: &CStr) -> Result<Self, FfmpegError> {
        let mut raw = ptr::null_mut();
        // SAFETY: `raw` starts null, so ffmpeg allocates the context, and frees it on failure.
        check(
            unsafe {
                ff::avformat_open_input(&raw mut raw, path.as_ptr(), ptr::null(), ptr::null_mut())
            },
            "avformat_open_input",
        )?;
        NonNull::new(raw)
            .map(Self)
            .ok_or_else(|| FfmpegError::out_of_memory("avformat_open_input"))
    }
}

/// A muxer writing to its own file. Drop closes the file and frees the context, without a
/// trailer, so a muxer dropped early leaves a truncated file.
pub struct OutputFormat(NonNull<ff::AVFormatContext>);

impl OutputFormat {
    /// Creates a muxer for the format named `format` that writes to `path`.
    pub fn create(format: &CStr, path: &CStr) -> Result<Self, FfmpegError> {
        let mut raw = ptr::null_mut();
        // SAFETY: `raw` starts null, so ffmpeg allocates the context; the strings are
        // NUL-terminated.
        check(
            unsafe {
                ff::avformat_alloc_output_context2(
                    &raw mut raw,
                    ptr::null(),
                    format.as_ptr(),
                    path.as_ptr(),
                )
            },
            "avformat_alloc_output_context2",
        )?;
        let output = NonNull::new(raw)
            .map(Self)
            .ok_or_else(|| FfmpegError::out_of_memory("avformat_alloc_output_context2"))?;
        // SAFETY: the context is fresh and owns no file yet; ffmpeg stores the opened one in it.
        check(
            unsafe { ff::avio_open(&raw mut (*raw).pb, path.as_ptr(), ff::AVIO_FLAG_WRITE) },
            "avio_open",
        )?;
        Ok(output)
    }

    pub const fn as_ptr(&self) -> *mut ff::AVFormatContext {
        self.0.as_ptr()
    }
}

impl Drop for OutputFormat {
    fn drop(&mut self) {
        let raw = self.0.as_ptr();
        // SAFETY: the context came from `avformat_alloc_output_context2` and its file, if any,
        // from `avio_open`. Both are released exactly once, here.
        unsafe {
            ff::avio_closep(&raw mut (*raw).pb);
            ff::avformat_free_context(raw);
        }
    }
}

/// Key/value options for `avcodec_open2`, freed on drop.
pub struct Dictionary(*mut ff::AVDictionary);

impl Dictionary {
    pub const fn new() -> Self {
        Self(ptr::null_mut())
    }

    pub fn set(&mut self, key: &CStr, value: &CStr) -> Result<(), FfmpegError> {
        // SAFETY: `self.0` is null or a dictionary owned by `self`; ffmpeg copies both strings.
        check(
            unsafe { ff::av_dict_set(&raw mut self.0, key.as_ptr(), value.as_ptr(), 0) },
            "av_dict_set",
        )?;
        Ok(())
    }

    pub const fn as_mut_ptr(&mut self) -> *mut *mut ff::AVDictionary {
        &raw mut self.0
    }
}

impl Drop for Dictionary {
    fn drop(&mut self) {
        // SAFETY: `self.0` is null or a dictionary owned by `self`, freed exactly once.
        unsafe { ff::av_dict_free(&raw mut self.0) };
    }
}
