# native

Rust wrappers over a statically linked FFmpeg with x264, which encode the opening and ending movies. vcpkg builds FFmpeg and its dependencies from `vcpkg.json` in this folder. The manifest's `builtin-baseline` pins every port version.

## Linux

1. Clone vcpkg anywhere and point `VCPKG_ROOT` at the clone. Clone it in full, because the baseline is a commit in its history.

   ```sh
   export VCPKG_ROOT=<vcpkg-dir>
   git clone https://github.com/microsoft/vcpkg.git "$VCPKG_ROOT"
   "$VCPKG_ROOT/bootstrap-vcpkg.sh" -disableMetrics
   ```

2. Install the libraries into `crates/native/vcpkg_installed/`. The build needs nasm, pkg-config, autotools, bison and flex, and takes several minutes the first time.

   ```sh
   cd crates/native
   "$VCPKG_ROOT/vcpkg" install --triplet x64-linux-release --host-triplet x64-linux-release
   ```

3. Run `cargo build` from the repo root.

vcpkg caches its builds in `~/.cache/vcpkg/archives`, so a later install, such as in a new worktree, takes seconds.

`.cargo/config.toml` sets `PKG_CONFIG_LIBDIR` to the vcpkg tree. That hides the system's pkg-config files, so a system FFmpeg can't be linked by mistake. On another platform, a shell variable of the same name overrides it.

## Windows, cross-built from Linux

The release builds the Windows patcher on Ubuntu 26.04 with MinGW-w64 GCC 13 (`gcc-mingw-w64-x86-64` and `g++-mingw-w64-x86-64`). It needs MinGW-w64 headers 12 or newer, because ffmpeg's Direct3D 12 header includes `d3d12video.h`. Ubuntu 24.04 ships older headers. The default win32 thread model is enough.

1. Add the Rust target.

   ```sh
   rustup target add x86_64-pc-windows-gnu
   ```

2. Install the libraries into their own install root, `crates/native/vcpkg_installed_mingw/`. The overlay triplet in `triplets/` explains its two fixes.

   ```sh
   cd crates/native
   "$VCPKG_ROOT/vcpkg" install --overlay-triplets=triplets \
     --triplet x64-mingw-release --host-triplet x64-linux-release \
     --x-install-root=vcpkg_installed_mingw
   ```

3. Build the patcher.

   ```sh
   cargo build --release --target x86_64-pc-windows-gnu -p patcher
   ```

`nagisa.exe` must import only Windows system DLLs. `x86_64-w64-mingw32-objdump -p nagisa.exe | grep 'DLL Name'` lists them.

When you edit `BINDGEN_EXTRA_CLANG_ARGS_x86_64_pc_windows_gnu` in `.cargo/config.toml`, run `cargo clean -p ffmpeg-sys-next --target x86_64-pc-windows-gnu`. Cargo doesn't rebuild `ffmpeg-sys-next` when that variable changes.

## Windows with MSVC, and macOS

These builds are untested.

- On Windows, use the `x64-windows-static-md` triplet, which matches the dynamic CRT of Rust's MSVC target. `ffmpeg-sys-next` finds FFmpeg through the `vcpkg` crate there, so set `VCPKG_ROOT` and `VCPKGRS_TRIPLET`.
- On macOS, use `arm64-osx` or `x64-osx`, which are static by default. Set `PKG_CONFIG_LIBDIR` to that triplet's `lib/pkgconfig`.

## Licences

FFmpeg is built with `--enable-gpl` and links x264, which is GPL-2.0-or-later. Any executable that links this crate is therefore GPL-3.0-or-later as a whole. Each release attaches the FFmpeg and x264 source.

`build.rs` collects the `share/<port>/copyright` file of every installed port that links statically into `THIRD_PARTY_LICENSES`. Host tools such as pkgconf are left out. The patcher adds the notices of its Rust crates and of the ported Vita3K and vita-toolchain code.
