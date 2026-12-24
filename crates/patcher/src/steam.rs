use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use images::SteamArt;

use crate::known::{Hash, STEAM_DANGOPEDIA_G00, STEAM_ENDING_G00, STEAM_FILES, STEAM_G00, sha256};
use crate::{OverrideProblem, Overrides};

/// The player's Steam CLANNAD folder, the one holding `Seen.txt`, and the translator's files that
/// stand in for some of its pictures and for the movies.
#[derive(Debug, Clone)]
pub struct Steam {
    dir: PathBuf,
    overrides: Overrides,
}

#[derive(Debug, thiserror::Error)]
pub enum SteamError {
    #[error(
        "{} isn't the Steam CLANNAD folder: it has no Seen.txt. In Steam, right-click CLANNAD, \
         pick Manage, then Browse local files, and pick that folder.", .0.display()
    )]
    NotSteamFolder(PathBuf),
    #[error("The Steam folder has no {0}. Verify the game's files in Steam, then try again.")]
    Missing(String),
    #[error("{0} doesn't match Steam's CLANNAD. Verify the game's files in Steam, then try again.")]
    Modified(String),
    #[error("Couldn't read {}: {source}.", path.display())]
    Io { path: PathBuf, source: io::Error },
}

impl Steam {
    /// Checks that `dir` looks like the Steam CLANNAD folder. Cheap; see [`Steam::verify`].
    ///
    /// # Errors
    ///
    /// When `dir` has no `Seen.txt`.
    pub fn identify(dir: &Path) -> Result<Self, SteamError> {
        if !dir.join("Seen.txt").is_file() {
            return Err(SteamError::NotSteamFolder(dir.to_owned()));
        }
        Ok(Self {
            dir: dir.to_owned(),
            overrides: Overrides::default(),
        })
    }

    /// Adds the files of the `overrides` folder at `folder`, which may be missing.
    ///
    /// # Errors
    ///
    /// Returns every problem in the folder, as [`Overrides::load`] does.
    pub fn with_overrides(self, folder: &Path) -> Result<Self, Vec<OverrideProblem>> {
        Ok(Self {
            overrides: Overrides::load(folder, &self.dir)?,
            ..self
        })
    }

    /// Checks every file of Steam's that the patch reads against the known checksums, calling
    /// `on_file` before each of the named files. The g00 images are checked as one step.
    ///
    /// # Errors
    ///
    /// When a file is missing or differs from Steam's.
    pub fn verify(&self, mut on_file: impl FnMut(&str)) -> Result<(), SteamError> {
        for (name, expected) in STEAM_FILES {
            on_file(name);
            self.check(name, &expected)?;
        }
        on_file("g00 images");
        for &(name, expected) in STEAM_G00
            .iter()
            .chain(&STEAM_ENDING_G00)
            .chain(&STEAM_DANGOPEDIA_G00)
        {
            self.check(&format!("g00/{name}.g00"), &expected)?;
        }
        Ok(())
    }

    fn check(&self, name: &str, expected: &Hash) -> Result<(), SteamError> {
        let path = self.dir.join(name);
        let mut file = match File::open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Err(SteamError::Missing(name.to_owned()));
            }
            Err(source) => return Err(SteamError::Io { path, source }),
        };
        let actual = sha256(&mut file).map_err(|source| SteamError::Io { path, source })?;
        if actual != *expected {
            return Err(SteamError::Modified(name.to_owned()));
        }
        Ok(())
    }

    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    #[must_use]
    pub const fn overrides(&self) -> &Overrides {
        &self.overrides
    }

    /// Steam's pictures, with the translator's in place of some.
    #[must_use]
    pub fn art(&self) -> SteamArt {
        SteamArt::new(&self.dir, self.overrides.pictures.clone())
    }
}
