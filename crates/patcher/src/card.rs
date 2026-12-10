use std::path::{Path, PathBuf};

use crate::{TITLE_ID, Vita};

/// The name `NoNpDrm` gives every licence it writes (`ksceNpDrmGetFixedRifName`).
const RIF_NAME: &str = "6488b73b912a753a492e2714e9b38bc7.rif";

/// A Vita memory card, or a copy of one, holding the game at `app/PCSG00415`. `VitaShell`'s USB
/// mode mounts `ux0:` on the PC as a drive like this, with `nonpdrm/` and `rePatch/` beside
/// `app/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    root: PathBuf,
}

impl Card {
    /// The card the game folder sits on, when the folder is `<card>/app/PCSG00415`.
    #[must_use]
    pub fn of(vita: &Vita) -> Option<Self> {
        let game = std::path::absolute(vita.dir()).ok()?;
        let app = game.parent()?;
        let named = |path: &Path, name: &str| {
            path.file_name()
                .is_some_and(|file_name| file_name.eq_ignore_ascii_case(name))
        };
        if !named(&game, TITLE_ID) || !named(app, "app") {
            return None;
        }
        Some(Self {
            root: app.parent()?.to_owned(),
        })
    }

    /// The mounted drives holding the game: drive letters on Windows, `/Volumes` on macOS, and
    /// `/media/$USER`, `/run/media/$USER` and `/mnt` elsewhere.
    #[must_use]
    pub fn mounted() -> Vec<Self> {
        Self::among(mount_points())
    }

    /// The folders of `roots` that hold the game at `app/PCSG00415`.
    pub fn among(roots: impl IntoIterator<Item = PathBuf>) -> Vec<Self> {
        roots
            .into_iter()
            .filter(|root| {
                root.join("app")
                    .join(TITLE_ID)
                    .join("sce_sys")
                    .join("param.sfo")
                    .is_file()
            })
            .map(|root| Self { root })
            .collect()
    }

    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    #[must_use]
    pub fn game_dir(&self) -> PathBuf {
        self.root.join("app").join(TITLE_ID)
    }

    /// The licence `NoNpDrm` wrote for the game, when the card has it.
    #[must_use]
    pub fn license(&self) -> Option<PathBuf> {
        let path = self
            .root
            .join("nonpdrm")
            .join("license")
            .join("app")
            .join(TITLE_ID)
            .join(RIF_NAME);
        path.is_file().then_some(path)
    }

    /// Where rePatch looks for the patch: `<card>/rePatch/PCSG00415`.
    #[must_use]
    pub fn patch_dir(&self) -> PathBuf {
        self.root.join("rePatch").join(TITLE_ID)
    }
}

#[cfg(windows)]
fn mount_points() -> Vec<PathBuf> {
    (b'A'..=b'Z')
        .map(|letter| PathBuf::from(format!("{}:\\", char::from(letter))))
        .collect()
}

#[cfg(target_os = "macos")]
fn mount_points() -> Vec<PathBuf> {
    children(Path::new("/Volumes"))
}

#[cfg(not(any(windows, target_os = "macos")))]
fn mount_points() -> Vec<PathBuf> {
    let mut roots = vec![PathBuf::from("/mnt")];
    if let Some(user) = std::env::var_os("USER") {
        roots.push(Path::new("/media").join(&user));
        roots.push(Path::new("/run/media").join(&user));
    }
    roots.iter().flat_map(|root| children(root)).collect()
}

#[cfg(not(windows))]
fn children(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .collect()
}
