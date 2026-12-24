use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError, TryLockError};

use translation::{Problem, Translation};

use crate::assets::{self, AssetError};
use crate::{Card, Decrypted, License, Steam, TITLE_ID, Vita};

#[derive(Debug, thiserror::Error)]
pub enum OutputError {
    #[error(
        "Writing to {} would change your game folder {}. Pick an output folder outside the game \
         folder.", out.display(), game.display()
    )]
    InsideGame { out: PathBuf, game: PathBuf },
    #[error("Couldn't write {}: {source}.", path.display())]
    Io { path: PathBuf, source: io::Error },
    #[error("Stopped. Any earlier patch in the output folder is as it was.")]
    Interrupted,
    #[error(
        "The patch is in place, but the earlier one at {} couldn't be deleted: {source}. Delete \
         that folder to free its space.", path.display()
    )]
    Leftover { path: PathBuf, source: io::Error },
    /// What the translator has to fix, all of it ([`crate::report`]).
    #[error("The translation has {} problems.", .0.len())]
    Translation(Vec<Problem>),
    #[error("Building the patch failed: {0}.")]
    Build(AssetError),
}

/// A folder to write the patch into, checked to lie outside the game folder.
#[derive(Debug, Clone)]
pub struct OutputDir {
    dir: PathBuf,
    /// The folder is the root of the memory card the game sits on.
    on_card: bool,
}

impl OutputDir {
    /// Resolves `out` and checks that writing the patch there leaves the game folder untouched.
    /// `out` may be the root of the memory card the game sits on ([`Card::of`]).
    ///
    /// # Errors
    ///
    /// When `out` is inside the game folder, or the game folder is where the patch would go.
    pub fn new(out: &Path, vita: &Vita) -> Result<Self, OutputError> {
        // Resolved paths are only compared. On Windows they carry the verbatim `\\?\` prefix, so
        // the absolute paths are what gets shown and written to.
        let game_dir = fs::canonicalize(vita.dir()).map_err(io_error(vita.dir()))?;
        let resolved_out = resolve(out).map_err(io_error(out))?;
        let title_dir = resolved_out.join("rePatch").join(TITLE_ID);
        let title_dir = resolve(&title_dir).map_err(io_error(&title_dir))?;
        let out = std::path::absolute(out).map_err(io_error(out))?;
        if resolved_out.starts_with(&game_dir) || game_dir.starts_with(&title_dir) {
            let game = std::path::absolute(vita.dir()).map_err(io_error(vita.dir()))?;
            return Err(OutputError::InsideGame { out, game });
        }
        let on_card = match Card::of(vita) {
            Some(card) => {
                fs::canonicalize(card.root()).map_err(io_error(card.root()))? == resolved_out
            }
            None => false,
        };
        Ok(Self { dir: out, on_card })
    }

    /// Whether the patch goes straight onto the memory card the game sits on.
    #[must_use]
    pub const fn on_card(&self) -> bool {
        self.on_card
    }

    /// Moves the files built in `built` to `rePatch/PCSG00415`, and writes `README.txt` and the
    /// licence notices next to `rePatch`. `language` is the patch's. Returns the `rePatch` folder. On
    /// a memory card, nothing but `rePatch/PCSG00415` is written.
    ///
    /// The new files replace the whole `rePatch/PCSG00415` folder, so no file of an earlier patch
    /// stays behind. They go to `rePatch/.PCSG00415.partial` first, on the same drive, and swap
    /// in by renaming only once all of them are there. A failed or [interrupted](interrupt)
    /// copy deletes them and leaves the earlier patch as it was.
    ///
    /// # Errors
    ///
    /// When a file can't be moved or written, or the install was interrupted.
    pub fn install(&self, built: &Path, language: &str) -> Result<PathBuf, OutputError> {
        let _installing = INSTALLING.lock().unwrap_or_else(PoisonError::into_inner);
        INTERRUPTED.store(false, Ordering::SeqCst);
        let repatch = self.dir.join("rePatch");
        let title_dir = repatch.join(TITLE_ID);
        let partial = repatch.join(format!(".{TITLE_ID}.partial"));
        let old = repatch.join(format!(".{TITLE_ID}.old"));
        // A run killed outright, without the chance to clean up, leaves these behind.
        remove_dir(&partial)?;
        remove_dir(&old)?;

        let copied = fs::create_dir_all(&partial)
            .map_err(io_error(&partial))
            .and_then(|()| move_files(built, &partial));
        if let Err(error) = copied {
            let _ = fs::remove_dir_all(&partial);
            return Err(error);
        }
        swap(&partial, &title_dir, &old)?;
        if self.on_card {
            return Ok(repatch);
        }

        let readme = self.dir.join("README.txt");
        fs::write(&readme, readme_text(language)).map_err(io_error(&readme))?;
        let licenses = self.dir.join(LICENSES_FILE);
        fs::write(&licenses, third_party_licenses()).map_err(io_error(&licenses))?;
        Ok(repatch)
    }
}

const LICENSES_FILE: &str = "THIRD_PARTY_LICENSES.txt";
const RUST_LICENSES: &str = include_str!(concat!(env!("OUT_DIR"), "/rust_licenses.txt"));

/// The eboot crate's ports: `Vita3K`'s SELF decryptor and `vita-toolchain`'s fself writer.
const PORTED_CODE: &str = "==== Vita3K ====

The eboot decryption is ported from Vita3K's vita3k/packages/src/sce_utils.cpp
(https://github.com/Vita3K/Vita3K). The patcher as a whole is GPL-3.0-or-later.

Copyright (C) 2026 Vita3K team

This program is free software; you can redistribute it and/or modify it under the terms of the \
GNU General Public License as published by the Free Software Foundation; either version 2 of the \
License, or (at your option) any later version.

This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; \
without even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See \
the GNU General Public License for more details.

==== vita-toolchain ====

The fake-signed SELF writer is ported from vita-toolchain's vita-make-fself
(https://github.com/vitasdk/vita-toolchain).

Copyright (c) 2015 Sergi Granell
Copyright (c) 2015 Danielle Church

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and \
associated documentation files (the \"Software\"), to deal in the Software without restriction, \
including without limitation the rights to use, copy, modify, merge, publish, distribute, \
sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is \
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or \
substantial portions of the Software.

THE SOFTWARE IS PROVIDED \"AS IS\", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING \
BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND \
NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, \
DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT \
OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.

";

const FONT_LICENSE: &str = concat!(
    "The dialogue font and the staff rolls are drawn in Literata, under the SIL Open Font \
     License 1.1:\n\n",
    include_str!("../../builder/fonts/OFL.txt"),
    "\n\n",
);

const IMAGE_FONT_LICENSES: &str = concat!(
    "The English in the menu images, the manual and the opening movie's name cards is drawn \
     with M PLUS 1p, Crimson Pro and Caveat, under the SIL Open Font License 1.1:\n\n",
    include_str!("../../images/fonts/OFL-MPLUS1p.txt"),
    "\n\n",
    include_str!("../../images/fonts/OFL-CrimsonPro.txt"),
    "\n\n",
    include_str!("../../images/fonts/OFL-Caveat.txt"),
    "\n\n",
);

/// The notices of every third-party library and ported code the patcher carries, which their
/// licences require to travel with the program.
#[must_use]
pub fn third_party_licenses() -> String {
    let mut text = String::from(
        "The CLANNAD Vita patcher is licensed GPL-3.0-or-later. It contains the third-party code \
         below, under these notices.\n\n",
    );
    text.push_str(native::THIRD_PARTY_LICENSES);
    text.push_str(PORTED_CODE);
    text.push_str(FONT_LICENSE);
    text.push_str(IMAGE_FONT_LICENSES);
    text.push_str(RUST_LICENSES);
    text
}

/// Builds the patch from the decrypted `game` into `staging`, then installs it in `out` (see
/// [`OutputDir::install`]). `translation` holds the text that isn't the Steam release's. Returns
/// the `rePatch` folder.
///
/// The files move into place only when all of them are built, so a failed build leaves any
/// previous one as it was. So does a failed install.
///
/// # Errors
///
/// When a folder can't be written or the build fails. When the translation has problems, nothing slow
/// has run yet, and the error lists all of them.
pub fn write_patch(
    game: &Decrypted,
    steam: &Steam,
    license: &License,
    translation: &Translation,
    out: &OutputDir,
    staging: &Path,
    on_step: &(impl Fn(&str) + Sync),
) -> Result<PathBuf, OutputError> {
    fs::create_dir_all(staging).map_err(io_error(staging))?;
    assets::build(
        game.dir(),
        steam,
        license.path(),
        translation,
        staging,
        on_step,
    )
    .map_err(|error| match error {
        AssetError::Translation(problems) => OutputError::Translation(problems),
        error => OutputError::Build(error),
    })?;
    out.install(staging, &translation.language)
}

/// Held while [`OutputDir::install`] runs, so that [`interrupt`] can tell whether one does.
static INSTALLING: Mutex<()> = Mutex::new(());
/// Asks a running [`OutputDir::install`] to stop.
static INTERRUPTED: AtomicBool = AtomicBool::new(false);

/// Handles Ctrl+C without leaving half an install behind.
///
/// When no [`OutputDir::install`] runs, calls `exit` and keeps any install from starting
/// meanwhile. When one runs, asks it to stop instead: before the swap, it deletes the files it
/// copied and fails with [`OutputError::Interrupted`]. Once the swap has begun, the install
/// finishes.
pub fn interrupt(exit: impl FnOnce() -> !) {
    let _idle = match INSTALLING.try_lock() {
        Ok(idle) => idle,
        Err(TryLockError::Poisoned(idle)) => idle.into_inner(),
        Err(TryLockError::WouldBlock) => {
            INTERRUPTED.store(true, Ordering::SeqCst);
            return;
        }
    };
    exit()
}

/// Puts `partial` in place of `title_dir`. The earlier patch steps aside to `old` first, and
/// comes back when `partial` can't take its place.
fn swap(partial: &Path, title_dir: &Path, old: &Path) -> Result<(), OutputError> {
    if INTERRUPTED.load(Ordering::SeqCst) {
        let _ = fs::remove_dir_all(partial);
        return Err(OutputError::Interrupted);
    }
    let had_earlier = match fs::rename(title_dir, old) {
        Ok(()) => true,
        Err(source) if source.kind() == io::ErrorKind::NotFound => false,
        Err(source) => {
            let _ = fs::remove_dir_all(partial);
            return Err(OutputError::Io {
                path: title_dir.to_owned(),
                source,
            });
        }
    };
    if let Err(source) = fs::rename(partial, title_dir) {
        if had_earlier {
            let _ = fs::rename(old, title_dir);
        }
        let _ = fs::remove_dir_all(partial);
        return Err(OutputError::Io {
            path: title_dir.to_owned(),
            source,
        });
    }
    match fs::remove_dir_all(old) {
        Err(source) if source.kind() != io::ErrorKind::NotFound => Err(OutputError::Leftover {
            path: old.to_owned(),
            source,
        }),
        _ => Ok(()),
    }
}

/// Deletes the folder `dir` and everything in it, when it exists.
fn remove_dir(dir: &Path) -> Result<(), OutputError> {
    match fs::remove_dir_all(dir) {
        Err(source) if source.kind() != io::ErrorKind::NotFound => Err(OutputError::Io {
            path: dir.to_owned(),
            source,
        }),
        _ => Ok(()),
    }
}

/// Moves every file under `from` to the same place under `to`. Across drives, it copies them
/// instead. Stops when [`interrupt`]ed.
fn move_files(from: &Path, to: &Path) -> Result<(), OutputError> {
    for entry in fs::read_dir(from).map_err(io_error(from))? {
        if INTERRUPTED.load(Ordering::SeqCst) {
            return Err(OutputError::Interrupted);
        }
        let entry = entry.map_err(io_error(from))?;
        let path = entry.path();
        let target = to.join(entry.file_name());
        if path.is_dir() {
            fs::create_dir_all(&target).map_err(io_error(&target))?;
            move_files(&path, &target)?;
        } else {
            match fs::rename(&path, &target) {
                Err(error) if error.kind() == io::ErrorKind::CrossesDevices => {
                    fs::copy(&path, &target).map_err(io_error(&target))?;
                }
                moved => moved.map_err(io_error(&target))?,
            }
        }
    }
    Ok(())
}

fn io_error(path: &Path) -> impl FnOnce(io::Error) -> OutputError {
    let path = path.to_owned();
    move |source| OutputError::Io { path, source }
}

/// Makes `path` absolute with symlinks resolved, even when its last components don't exist yet.
/// Existing components take their on-disk casing on Windows and macOS, so resolved paths compare
/// correctly on case-insensitive filesystems.
fn resolve(path: &Path) -> io::Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    let mut existing = absolute.as_path();
    let mut missing = Vec::new();
    while !existing.exists() {
        let Some(parent) = existing.parent() else {
            break;
        };
        missing.extend(existing.file_name());
        existing = parent;
    }
    let mut resolved = fs::canonicalize(existing)?;
    resolved.extend(missing.iter().rev());
    Ok(resolved)
}

/// The `README.txt` next to `rePatch`, which says how to install a patch in `language`.
fn readme_text(language: &str) -> String {
    format!("CLANNAD Vita patch, {language}\n{README}")
}

const README: &str = "Built for the Japanese release, PCSG00415, from your Steam copy of CLANNAD.

Your Vita needs the rePatch reDux0 and NoNpDrm plugins first.

To install:
1. When ux0:rePatch/PCSG00415 exists already, delete it. Files left over from an
   earlier patch would mix with this one.
2. Copy the rePatch folder next to this file to the root of ux0: on your Vita.
   Merge it with any rePatch folder already there.
3. Check that eboot.bin sits in ux0:rePatch/PCSG00415/.
4. Start the game and begin a new game. Saves from the unpatched game aren't supported.

To uninstall, delete ux0:rePatch/PCSG00415/.

Nagisa built this patch. Report bugs at https://github.com/Kamefrede/Nagisa/issues.
";
