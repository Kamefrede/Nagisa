//! Safe wrappers over a statically linked ffmpeg with libx264, for the opening and ending movies.
//!
//! This is the only crate in the workspace allowed `unsafe` code, because calling ffmpeg is FFI.
//! Every `unsafe` block is small and states why it is sound; nothing unsafe is public.
#![allow(unsafe_code, reason = "FFI to ffmpeg; see the crate documentation")]

mod ffi;
mod movie;

/// Notices of the statically linked C libraries: every vcpkg port that installs a static
/// library. `build.rs` collects them from the vcpkg tree.
pub const THIRD_PARTY_LICENSES: &str =
    include_str!(concat!(env!("OUT_DIR"), "/third_party_licenses.txt"));
pub use ffi::{CStringError, FfmpegError};
pub use movie::{
    Frames, MovieError, MovieInfo, Recipe, StreamInfo, StreamKind, Yuv420, decode_movie,
    encode_frames, encode_movie, inspect, probe,
};
