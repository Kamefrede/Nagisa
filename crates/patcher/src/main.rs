use std::io::{self, BufRead};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use clap::Parser;
use patcher::{
    Card, License, OutputDir, OutputError, Steam, Vita, report, third_party_licenses, write_patch,
};
use rfd::{FileDialog, MessageButtons, MessageDialog, MessageDialogResult};
use translation::{Problem, Translation};

#[derive(Parser)]
#[command(
    name = "nagisa",
    version,
    about = "Builds a CLANNAD Vita patch from your Vita game and your Steam CLANNAD.",
    long_about = "Builds a CLANNAD Vita patch from your Vita game and your Steam CLANNAD. The \
                  patch is in the language of the translation folder next to the patcher, or in \
                  English without one.\n\nRun it with no arguments, or drop the game folder and the Steam \
                  folder onto it, to pick everything in dialogs. With VitaShell's USB mode on, it \
                  finds the game on the memory card by itself. Pass --vita, --steam and --out to \
                  run without dialogs."
)]
struct Cli {
    #[arg(
        conflicts_with = "vita",
        help = "Vita game folder, Steam CLANNAD folder and NoNpDrm .rif license, in any order, as \
                dropped onto the patcher"
    )]
    dropped: Vec<PathBuf>,

    #[arg(
        long,
        requires_all = ["steam", "out"],
        help = "Vita game folder PCSG00415, ux0:app/PCSG00415 copied as it is"
    )]
    vita: Option<PathBuf>,

    #[arg(
        long,
        requires = "vita",
        help = "Steam CLANNAD folder, the one holding Seen.txt"
    )]
    steam: Option<PathBuf>,

    #[arg(
        long,
        requires = "vita",
        help = "NoNpDrm license of PCSG00415, the .rif from ux0:nonpdrm/license/app/PCSG00415/. \
                Needed only when the game's own work.bin is bound to one console"
    )]
    license: Option<PathBuf>,

    #[arg(
        long,
        requires = "vita",
        help = "Folder to write rePatch/PCSG00415 and README.txt into. The root of the memory \
                card the game sits on gets rePatch/PCSG00415 only"
    )]
    out: Option<PathBuf>,

    #[arg(
        long,
        exclusive = true,
        help = "Print the licence notices of the third-party code in the patcher"
    )]
    licenses: bool,
}

const NO_DIALOGS: &str = "The patcher couldn't open a dialog here. On Linux the dialogs need a \
     graphical desktop and zenity installed. Or run it without dialogs: --vita <game folder> \
     --steam <Steam CLANNAD folder> --out <output folder>, plus --license <.rif> for a bought \
     game.";

/// The file that lists everything wrong with a translation, next to the `translation` folder.
const PROBLEMS_FILE: &str = "translation-problems.txt";

const NO_LICENSE: &str = "This game's own license, sce_sys/package/work.bin, is bound to one \
     console, so the patcher can't decrypt the game with it. Pass the NoNpDrm license with \
     --license: ux0:nonpdrm/license/app/PCSG00415/6488b73b912a753a492e2714e9b38bc7.rif.";

struct Choices {
    vita: Vita,
    steam: Steam,
    license: License,
    out: OutputDir,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    if cli.licenses {
        print!("{}", third_party_licenses());
        return ExitCode::SUCCESS;
    }
    let interactive = cli.vita.is_none();

    let result = run(cli);
    if let Err(message) = &result {
        eprintln!("\n{message}");
    }
    if interactive {
        println!("\nPress Enter to close this window.");
        let mut line = String::new();
        let _ = io::stdin().lock().read_line(&mut line);
    }
    if result.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn run(cli: Cli) -> Result<(), String> {
    let folder = translation_folder()?;
    let translation = load_translation(&folder)?;
    let Some(mut choices) = choose(cli)? else {
        println!("Cancelled. Nothing was written.");
        return Ok(());
    };
    choices.steam = load_overrides(choices.steam, &folder);

    let started = Instant::now();
    let work = tempfile::Builder::new()
        .prefix("nagisa-")
        .tempdir()
        .map_err(|error| format!("Couldn't make a temporary folder: {error}."))?;
    remove_when_interrupted(work.path());
    println!("Decrypting and checking your Vita game files.");
    let game = choices
        .vita
        .decrypt(&choices.license, &work.path().join("game"), |name| {
            println!("  {name}");
        })
        .map_err(|error| error.to_string())?;
    println!("Checking your Steam CLANNAD files.");
    choices
        .steam
        .verify(|name| println!("  {name}"))
        .map_err(|error| error.to_string())?;

    println!("Checking the translation and building the patch. This takes a few minutes.");
    let repatch = write_patch(
        &game,
        &choices.steam,
        &choices.license,
        &translation,
        &choices.out,
        &work.path().join("build"),
        &|step: &str| println!("  {step}"),
    )
    .map_err(|error| match error {
        OutputError::Translation(problems) => told(&problems, &folder),
        error => error.to_string(),
    })?;
    // The list of an earlier run, whose problems are fixed now.
    let _ = std::fs::remove_file(folder.with_file_name(PROBLEMS_FILE));
    let seconds = started.elapsed().as_secs();
    if choices.out.on_card() {
        println!(
            "\nDone in {seconds} s. The patch is in {}. Close VitaShell's USB connection, then \
             start the game.",
            repatch.join(patcher::TITLE_ID).display()
        );
    } else {
        println!(
            "\nDone in {seconds} s. Copy {} to the root of ux0: on your Vita. README.txt next to \
             it explains the rest.",
            repatch.display()
        );
    }
    Ok(())
}

/// Deletes `work`, the temporary folder of decrypted and built files, when the player presses
/// Ctrl+C or closes the window. Files still open may stay behind. While the patch moves into
/// place, the install stops by itself instead (see [`patcher::interrupt`]).
fn remove_when_interrupted(work: &Path) {
    let work = work.to_owned();
    // Without the handler, an interrupted run only leaves the temporary folder behind.
    let _ = ctrlc::set_handler(move || {
        patcher::interrupt(|| {
            let _ = std::fs::remove_dir_all(&work);
            std::process::exit(130)
        });
    });
}

/// The license to decrypt with: the one given, else the game's own `work.bin` when it isn't
/// bound to one console, else the `NoNpDrm` license on the memory card the game sits on. `None`
/// when none of those exists.
fn find_license(vita: &Vita, given: Option<PathBuf>) -> Result<Option<License>, String> {
    if given.is_none()
        && let Some(own) = vita.own_license().map_err(|error| error.to_string())?
    {
        return Ok(Some(own));
    }
    given
        .or_else(|| Card::of(vita).and_then(|card| card.license()))
        .map(|path| License::read(&path))
        .transpose()
        .map_err(|error| error.to_string())
}

/// The `translation` folder next to the patcher, which may be missing.
fn translation_folder() -> Result<PathBuf, String> {
    let patcher = std::env::current_exe()
        .map_err(|error| format!("Couldn't find the patcher's own folder: {error}."))?;
    Ok(patcher.with_file_name("translation"))
}

/// The text of the translation in `folder`, or the English in the patcher.
fn load_translation(folder: &Path) -> Result<Translation, String> {
    let translation = Translation::load(folder).map_err(|error| error.to_string())?;
    println!("Language: {}", translation.language);
    if let Some(seen) = &translation.seen {
        println!("Story text: {}", seen.display());
    }
    if let Some(notice) = untranslated_notice(&translation.untranslated) {
        println!("{notice}");
    }
    Ok(translation)
}

/// The report of the translation's `problems`, with the full list in a file next to the translation
/// `folder`.
fn told(problems: &[Problem], folder: &Path) -> String {
    let list = folder.with_file_name(PROBLEMS_FILE);
    let full = match std::fs::write(&list, report::full(problems)) {
        Ok(()) => format!("The full list is in {}.", list.display()),
        Err(error) => format!(
            "Couldn't write the full list to {}: {error}.",
            list.display()
        ),
    };
    format!(
        "{}\n{full} Fix the files in {}, then run the patcher again. It may then find problems \
         that these ones hide.",
        report::short(problems),
        folder.display()
    )
}

/// Adds the translation's own pictures and movies to `steam`, and says which there are.
fn load_overrides(steam: Steam, translation: &Path) -> Steam {
    let steam = steam.with_overrides(translation);
    let pictures = steam.overrides().pictures.len();
    if pictures > 0 {
        println!("The translation's own pictures: {pictures}");
    }
    for movie in steam.overrides().movies() {
        println!("The translation's own movie: {}", movie.path.display());
        if movie.has_audio {
            println!("  Its sound is ignored. The patch keeps the game's own.");
        }
    }
    steam
}

/// Says how many texts stay in English, with a few of them.
fn untranslated_notice(untranslated: &[String]) -> Option<String> {
    const EXAMPLES: usize = 3;
    if untranslated.is_empty() {
        return None;
    }
    let examples = &untranslated[..untranslated.len().min(EXAMPLES)];
    Some(format!(
        "{} texts of translation.json are blank or missing and stay in English, such as {}.",
        untranslated.len(),
        examples.join(", ")
    ))
}

/// Collects the inputs from flags, or from dropped paths and dialogs. `None` means the player
/// closed a dialog.
fn choose(cli: Cli) -> Result<Option<Choices>, String> {
    if let (Some(vita_dir), Some(steam_dir), Some(out)) = (cli.vita, cli.steam, cli.out) {
        let vita = Vita::identify(&vita_dir).map_err(|error| error.to_string())?;
        let Some(license) = find_license(&vita, cli.license)? else {
            return Err(NO_LICENSE.to_owned());
        };
        return Ok(Some(Choices {
            out: OutputDir::new(&out, &vita).map_err(|error| error.to_string())?,
            steam: Steam::identify(&steam_dir).map_err(|error| error.to_string())?,
            vita,
            license,
        }));
    }

    let nothing_dropped = cli.dropped.is_empty();
    let dropped = sort_dropped(cli.dropped)?;
    if !dialogs_available() {
        return Err(NO_DIALOGS.to_owned());
    }
    let found = if nothing_dropped { find_card() } else { None };
    let Some(vita_dir) = dropped.vita.or(found).or_else(pick_vita) else {
        return Ok(None);
    };
    let vita = Vita::identify(&vita_dir).map_err(|error| error.to_string())?;
    println!("Vita game: {}", vita_dir.display());

    let Some(steam_dir) = dropped.steam.or_else(pick_steam) else {
        return Ok(None);
    };
    let steam = Steam::identify(&steam_dir).map_err(|error| error.to_string())?;
    println!("Steam CLANNAD: {}", steam_dir.display());

    let found_license = find_license(&vita, dropped.license)?;
    let license = if let Some(license) = found_license {
        license
    } else {
        let Some(path) = pick_license(&vita_dir) else {
            return Ok(None);
        };
        License::read(&path).map_err(|error| error.to_string())?
    };
    println!("License: {}", license.path().display());

    let card = Card::of(&vita).filter(confirm_card_output);
    let Some(out) = card
        .map(|card| card.root().to_owned())
        .or_else(|| pick_out(&vita_dir))
    else {
        return Ok(None);
    };
    println!("Output: {}", out.display());
    let out = OutputDir::new(&out, &vita).map_err(|error| error.to_string())?;
    Ok(Some(Choices {
        vita,
        steam,
        license,
        out,
    }))
}

#[derive(Default)]
struct Dropped {
    vita: Option<PathBuf>,
    steam: Option<PathBuf>,
    license: Option<PathBuf>,
}

/// Sorts dropped paths: a folder with `sce_sys/param.sfo` is the Vita game, a folder with
/// `Seen.txt` is the Steam release, and a file is the license.
fn sort_dropped(paths: Vec<PathBuf>) -> Result<Dropped, String> {
    let mut dropped = Dropped::default();
    for path in paths {
        let slot = if path.join("sce_sys").join("param.sfo").is_file() {
            &mut dropped.vita
        } else if path.join("Seen.txt").is_file() {
            &mut dropped.steam
        } else if path.is_file() {
            &mut dropped.license
        } else {
            return Err(format!(
                "{} is neither the Vita game folder, the Steam CLANNAD folder nor a \
                 license file.",
                path.display()
            ));
        };
        if slot.replace(path).is_some() {
            return Err(
                "Drop one Vita game folder, one Steam CLANNAD folder and at most one license, \
                 not more."
                    .to_owned(),
            );
        }
    }
    Ok(dropped)
}

/// The game folder on the one mounted memory card that holds the game, as `VitaShell`'s USB
/// mode mounts it. `None` when no card or several cards hold it.
fn find_card() -> Option<PathBuf> {
    let cards = Card::mounted();
    match cards.as_slice() {
        [card] => {
            println!(
                "Found CLANNAD on the memory card at {}.",
                card.root().display()
            );
            Some(card.game_dir())
        }
        [] => None,
        _ => {
            println!("Found CLANNAD on more than one drive.");
            None
        }
    }
}

fn pick_vita() -> Option<PathBuf> {
    println!(
        "Pick your CLANNAD Vita game folder (PCSG00415), copied from ux0:app as it is, without \
         \"Open decrypted\"."
    );
    FileDialog::new()
        .set_title("Pick your CLANNAD Vita game folder (PCSG00415)")
        .pick_folder()
}

fn pick_steam() -> Option<PathBuf> {
    println!("Pick your Steam CLANNAD folder, the one holding Seen.txt.");
    FileDialog::new()
        .set_title("Pick your Steam CLANNAD folder")
        .pick_folder()
}

fn pick_license(vita_dir: &Path) -> Option<PathBuf> {
    println!(
        "This game's own license is bound to your console. Pick the NoNpDrm license instead: \
         ux0:nonpdrm/license/app/PCSG00415/6488b73b912a753a492e2714e9b38bc7.rif"
    );
    let dialog = FileDialog::new()
        .set_title("Pick the NoNpDrm license for PCSG00415 (.rif)")
        .add_filter("NoNpDrm license", &["rif"]);
    let dialog = match vita_dir.parent() {
        Some(parent) => dialog.set_directory(parent),
        None => dialog,
    };
    dialog.pick_file()
}

/// rfd's Linux backend shows pickers with zenity when the desktop portal fails. When zenity is
/// missing or has no display, rfd reports a closed dialog, so check before asking anything.
#[cfg(not(any(windows, target_os = "macos")))]
fn dialogs_available() -> bool {
    let display = ["DISPLAY", "WAYLAND_DISPLAY"]
        .into_iter()
        .any(|variable| std::env::var_os(variable).is_some_and(|value| !value.is_empty()));
    let zenity = std::env::var_os("PATH")
        .is_some_and(|paths| std::env::split_paths(&paths).any(|dir| dir.join("zenity").is_file()));
    display && zenity
}

#[cfg(any(windows, target_os = "macos"))]
const fn dialogs_available() -> bool {
    true
}

/// Asks whether to write the patch straight to `card`, saying exactly what changes there.
fn confirm_card_output(card: &Card) -> bool {
    let patch_dir = card.patch_dir();
    let replaces = if patch_dir.exists() {
        format!(
            " It replaces the {} that is already there.",
            patch_dir.display()
        )
    } else {
        String::new()
    };
    let question = format!(
        "Your game sits on a memory card, or a copy of one, at {}. The patcher can write the \
         patch straight to {}.{replaces} Nothing else on the card changes.\n\nWrite the patch \
         there? Pick No to choose another folder.",
        card.root().display(),
        patch_dir.display()
    );
    println!("{question}");
    let answer = MessageDialog::new()
        .set_title("Write the patch to the memory card?")
        .set_description(question)
        .set_buttons(MessageButtons::YesNo)
        .show();
    answer == MessageDialogResult::Yes
}

fn pick_out(vita_dir: &Path) -> Option<PathBuf> {
    println!("Pick a folder to write the patch into. It must be outside the game folder.");
    let dialog = FileDialog::new().set_title("Pick a folder to write the patch into");
    let dialog = match vita_dir.parent() {
        Some(parent) => dialog.set_directory(parent),
        None => dialog,
    };
    dialog.pick_folder()
}
