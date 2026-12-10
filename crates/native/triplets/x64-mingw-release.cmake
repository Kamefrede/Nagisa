# vcpkg's community x64-mingw-static-release, with two fixes for cross-building from Linux.
set(VCPKG_TARGET_ARCHITECTURE x64)
set(VCPKG_CRT_LINKAGE dynamic)
set(VCPKG_LIBRARY_LINKAGE static)
set(VCPKG_ENV_PASSTHROUGH PATH)

set(VCPKG_CMAKE_SYSTEM_NAME MinGW)
set(VCPKG_BUILD_TYPE release)

# g++ links libgcc_s by default, and harfbuzz.pc lists g++'s implicit libraries. The patcher
# would then import libgcc_s_seh-1.dll, and with it a second unwinder.
set(VCPKG_LINKER_FLAGS -static-libgcc)

# vcpkg only prepends its own folders to PKG_CONFIG_PATH, so pkg-config would still find the
# Linux system's .pc files, such as fontconfig's, and libass would build against them.
set(ENV{PKG_CONFIG_LIBDIR} "${CURRENT_INSTALLED_DIR}/lib/pkgconfig")
