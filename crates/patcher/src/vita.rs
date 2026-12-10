use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use npdrm::LicenseError;
use pfs::{Decryptor, PfsError, Seed};

use crate::known::{EBOOT_SEED, Hash, VITA_FILES, VITA_MANUAL, sha256};
use crate::sfo::{self, SfoError};

/// The Japanese CLANNAD, the only release the patch targets.
pub const TITLE_ID: &str = "PCSG00415";
const SUPPORTED_APP_VER: &str = "01.00";
const WORK_BIN: &str = "sce_sys/package/work.bin";
const UNICV_DB: &str = "sce_pfs/unicv.db";
const COPY_AGAIN: &str = "Copy ux0:app/PCSG00415 from your Vita again as it is, without \
                          VitaShell's \"Open decrypted\".";

/// The player's Vita game folder, `ux0:app/PCSG00415` copied as it is, so its files are still
/// encrypted. Identified by its `param.sfo`, which the Vita stores unencrypted.
#[derive(Debug, Clone)]
pub struct Vita {
    dir: PathBuf,
}

#[derive(Debug, thiserror::Error)]
pub enum VitaError {
    #[error(
        "{} isn't a Vita game folder: it has no sce_sys/param.sfo. Pick the folder named \
         {TITLE_ID}.", .0.display()
    )]
    NotAGameFolder(PathBuf),
    #[error("The game's sce_sys/param.sfo can't be read, because {0}.")]
    BadParamSfo(SfoError),
    #[error("This game folder is {0}. The patch needs the Japanese CLANNAD, {TITLE_ID}.")]
    WrongGame(String),
    #[error("This game is version {0}. The patch needs version {SUPPORTED_APP_VER}.")]
    WrongVersion(String),
    #[error("This game folder has no {UNICV_DB}, so it looks decrypted. {COPY_AGAIN}")]
    Decrypted,
    #[error("The game folder has no {0}. Copy the full game folder again.")]
    Missing(&'static str),
    #[error("{0} doesn't match the original game. It may be damaged or patched. {COPY_AGAIN}")]
    Modified(&'static str),
    #[error("{} can't be used, because {source}.", path.display())]
    License { path: PathBuf, source: LicenseError },
    #[error("Couldn't read or write {}: {source}.", path.display())]
    Io { path: PathBuf, source: io::Error },
}

/// A `NoNpDrm` fake licence, whose key decrypts the game.
#[derive(Debug, Clone)]
pub struct License {
    path: PathBuf,
    klicensee: [u8; 16],
}

impl License {
    /// Reads the licence at `path`.
    ///
    /// # Errors
    ///
    /// When it doesn't read, isn't a licence, or is bound to one console.
    pub fn read(path: &Path) -> Result<Self, VitaError> {
        let bytes = fs::read(path).map_err(io_error(path))?;
        let klicensee = npdrm::klicensee(&bytes).map_err(|source| VitaError::License {
            path: path.to_owned(),
            source,
        })?;
        Ok(Self {
            path: path.to_owned(),
            klicensee,
        })
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// The plaintext of every game file the patch reads, each checked against the original.
#[derive(Debug)]
pub struct Decrypted {
    dir: PathBuf,
}

impl Decrypted {
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }
}

impl Vita {
    /// Reads the title ID and version from `sce_sys/param.sfo`, and checks that the folder is
    /// still encrypted. Cheap; [`Vita::decrypt`] checks the files.
    ///
    /// # Errors
    ///
    /// When `dir` isn't a Vita game folder, is a different game or version, or was decrypted.
    pub fn identify(dir: &Path) -> Result<Self, VitaError> {
        let sfo_path = dir.join("sce_sys").join("param.sfo");
        if !sfo_path.is_file() {
            return Err(VitaError::NotAGameFolder(dir.to_owned()));
        }
        let sfo = fs::read(&sfo_path).map_err(io_error(&sfo_path))?;
        let title_id = sfo::string(&sfo, "TITLE_ID").map_err(VitaError::BadParamSfo)?;
        if title_id != TITLE_ID {
            return Err(VitaError::WrongGame(title_id));
        }
        let app_ver = sfo::string(&sfo, "APP_VER").map_err(VitaError::BadParamSfo)?;
        if app_ver != SUPPORTED_APP_VER {
            return Err(VitaError::WrongVersion(app_ver));
        }
        if !dir.join(UNICV_DB).is_file() {
            return Err(VitaError::Decrypted);
        }
        Ok(Self {
            dir: dir.to_owned(),
        })
    }

    /// The game's own licence, `sce_sys/package/work.bin`. `None` when it is bound to one
    /// console, as a bought game's is.
    ///
    /// # Errors
    ///
    /// When `work.bin` is missing, doesn't read or isn't a licence.
    pub fn own_license(&self) -> Result<Option<License>, VitaError> {
        let path = self.dir.join(WORK_BIN);
        if !path.is_file() {
            return Err(VitaError::Missing(WORK_BIN));
        }
        match License::read(&path) {
            Ok(license) => Ok(Some(license)),
            Err(VitaError::License {
                source: LicenseError::NotFake,
                ..
            }) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Decrypts every file the patch reads into `into` with `license`, and checks each against
    /// the original. Calls `on_file` before each of the named files. The manual pages are one
    /// step.
    ///
    /// # Errors
    ///
    /// When a file is missing, doesn't decrypt to the original, or can't be read or written.
    pub fn decrypt(
        &self,
        license: &License,
        into: &Path,
        mut on_file: impl FnMut(&str),
    ) -> Result<Decrypted, VitaError> {
        let unicv_path = self.dir.join(UNICV_DB);
        let unicv = fs::read(&unicv_path).map_err(io_error(&unicv_path))?;
        let decryptor = Decryptor::new(&unicv, &license.klicensee)
            .map_err(|_| VitaError::Modified(UNICV_DB))?;
        for (name, expected) in &VITA_FILES {
            on_file(name);
            self.decrypt_file(&decryptor, name, expected, into)?;
        }
        on_file("manual pages");
        for (name, expected) in &VITA_MANUAL {
            self.decrypt_file(&decryptor, name, expected, into)?;
        }
        Ok(Decrypted {
            dir: into.to_owned(),
        })
    }

    fn decrypt_file(
        &self,
        decryptor: &Decryptor,
        name: &'static str,
        expected: &Hash,
        into: &Path,
    ) -> Result<(), VitaError> {
        let seed: Seed = if name == "eboot.bin" {
            EBOOT_SEED
        } else {
            std::array::from_fn(|index| expected[index])
        };
        let path = self.dir.join(name);
        let mut encrypted = match File::open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Err(VitaError::Missing(name));
            }
            Err(source) => return Err(VitaError::Io { path, source }),
        };
        let target = into.join(name);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(io_error(parent))?;
        }
        let mut plain = File::create(&target).map_err(io_error(&target))?;
        decryptor
            .decrypt(&seed, &mut encrypted, &mut plain)
            .map_err(|error| match error {
                PfsError::NotUnicv | PfsError::NoFile => VitaError::Modified(name),
                PfsError::Read(source) => VitaError::Io { path, source },
                PfsError::Write(source) => VitaError::Io {
                    path: target.clone(),
                    source,
                },
            })?;
        drop(plain);

        let mut plain = File::open(&target).map_err(io_error(&target))?;
        let actual = sha256(&mut plain).map_err(io_error(&target))?;
        if actual != *expected {
            return Err(VitaError::Modified(name));
        }
        Ok(())
    }

    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }
}

fn io_error(path: &Path) -> impl FnOnce(io::Error) -> VitaError {
    let path = path.to_owned();
    move |source| VitaError::Io { path, source }
}
