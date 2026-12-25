//! Flow tests for input validation and output writing.
//!
//! Synthetic tests build fake game folders in a temp dir. The full build runs only when these
//! point at real data, which never enters the repo:
//!
//! - `CLANNADVITA_VITA_APP`: the `PCSG00415` folder copied as it is from `ux0:app`, still
//!   encrypted, with a `NoNpDrm` `work.bin`.
//! - `CLANNADVITA_STEAM_DIR`: the Steam `CLANNAD` folder.
//!
//! The full build writes to `CLANNADVITA_PATCHER_OUT` when it is set, else to a temp dir.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use native::StreamKind;
use patcher::{
    Card, License, OutputDir, OutputError, Steam, SteamError, TITLE_ID, Vita, VitaError, report,
    third_party_licenses, write_patch,
};
use tempfile::TempDir;
use translation::Translation;

const RIF_NAME: &str = "6488b73b912a753a492e2714e9b38bc7.rif";

fn encode_sfo(fields: &[(&str, &str)]) -> Vec<u8> {
    const HEADER_LEN: usize = 20;
    const ENTRY_LEN: usize = 16;
    const FORMAT_UTF8: u16 = 0x0204;
    let as_u32 = |value: usize| u32::try_from(value).expect("small sfo");

    let mut keys = Vec::new();
    let mut data = Vec::new();
    let mut entries = Vec::new();
    for (key, value) in fields {
        let key_offset = u16::try_from(keys.len()).expect("small key table");
        keys.extend_from_slice(key.as_bytes());
        keys.push(0);
        let data_offset = as_u32(data.len());
        data.extend_from_slice(value.as_bytes());
        data.push(0);
        let len = as_u32(value.len() + 1);
        entries.extend_from_slice(&key_offset.to_le_bytes());
        entries.extend_from_slice(&FORMAT_UTF8.to_le_bytes());
        entries.extend_from_slice(&len.to_le_bytes());
        entries.extend_from_slice(&len.to_le_bytes());
        entries.extend_from_slice(&data_offset.to_le_bytes());
    }
    let key_table = HEADER_LEN + fields.len() * ENTRY_LEN;
    let data_table = key_table + keys.len();

    let mut sfo = b"\0PSF".to_vec();
    sfo.extend_from_slice(&0x0101_u32.to_le_bytes());
    sfo.extend_from_slice(&as_u32(key_table).to_le_bytes());
    sfo.extend_from_slice(&as_u32(data_table).to_le_bytes());
    sfo.extend_from_slice(&as_u32(fields.len()).to_le_bytes());
    sfo.extend(entries);
    sfo.extend(keys);
    sfo.extend(data);
    sfo
}

/// A `NoNpDrm` fake licence, or a console-bound one when `bound`.
fn license(bound: bool) -> Vec<u8> {
    let account_id: u64 = if bound {
        0x1111_1111_1111_1111
    } else {
        0x0123_4567_89AB_CDEF
    };
    let mut license = vec![0; 512];
    license[8..16].copy_from_slice(&account_id.to_le_bytes());
    license[0x10..0x24].copy_from_slice(b"JP0000-PCSG00415_00-");
    license
}

/// A still-encrypted game folder: `param.sfo`, an empty `unicv.db` and a fake `work.bin`.
fn fake_vita(root: &Path, title_id: &str, app_ver: &str) -> PathBuf {
    let game = root.join(title_id);
    fs::create_dir_all(game.join("sce_sys").join("package")).unwrap();
    fs::create_dir_all(game.join("sce_pfs")).unwrap();
    let sfo = encode_sfo(&[
        ("APP_VER", app_ver),
        ("TITLE_ID", title_id),
        ("VERSION", "01.01"),
    ]);
    fs::write(game.join("sce_sys").join("param.sfo"), sfo).unwrap();
    let mut unicv = b"SCEIRODB".to_vec();
    unicv.resize(0x400, 0);
    fs::write(game.join("sce_pfs").join("unicv.db"), unicv).unwrap();
    fs::write(game.join("sce_sys/package/work.bin"), license(false)).unwrap();
    game
}

#[test]
fn accepts_only_pcsg00415_version_01_00() {
    let temp = TempDir::new().unwrap();
    assert!(Vita::identify(&fake_vita(temp.path(), TITLE_ID, "01.00")).is_ok());
    assert!(matches!(
        Vita::identify(&fake_vita(temp.path(), "PCSE00644", "01.00")),
        Err(VitaError::WrongGame(id)) if id == "PCSE00644"
    ));
    let other = temp.path().join("update");
    fs::create_dir(&other).unwrap();
    let updated = fake_vita(&other, TITLE_ID, "01.01");
    assert!(matches!(
        Vita::identify(&updated),
        Err(VitaError::WrongVersion(version)) if version == "01.01"
    ));
    assert!(matches!(
        Vita::identify(temp.path()),
        Err(VitaError::NotAGameFolder(_))
    ));
}

#[test]
fn rejects_a_decrypted_copy_and_tells_to_copy_again() {
    let temp = TempDir::new().unwrap();
    let dir = fake_vita(temp.path(), TITLE_ID, "01.00");
    fs::remove_dir_all(dir.join("sce_pfs")).unwrap();
    let error = Vita::identify(&dir).unwrap_err();
    assert!(matches!(error, VitaError::Decrypted));
    assert!(
        error
            .to_string()
            .contains("Copy ux0:app/PCSG00415 from your Vita again as it is")
    );
}

#[test]
fn rejects_a_vita_folder_with_missing_or_changed_files() {
    let temp = TempDir::new().unwrap();
    let dir = fake_vita(temp.path(), TITLE_ID, "01.00");
    let vita = Vita::identify(&dir).unwrap();
    let license = vita.own_license().unwrap().unwrap();
    let into = temp.path().join("decrypted");
    assert!(matches!(
        vita.decrypt(&license, &into, |_| {}),
        Err(VitaError::Missing("eboot.bin"))
    ));

    fs::write(dir.join("eboot.bin"), "not the game").unwrap();
    let error = vita.decrypt(&license, &into, |_| {}).unwrap_err();
    assert!(matches!(error, VitaError::Modified("eboot.bin")));
    assert!(
        error
            .to_string()
            .contains("without VitaShell's \"Open decrypted\"")
    );
}

#[test]
fn uses_the_games_own_license_unless_it_is_bound_to_one_console() {
    let temp = TempDir::new().unwrap();
    let dir = fake_vita(temp.path(), TITLE_ID, "01.00");
    let vita = Vita::identify(&dir).unwrap();
    let work_bin = dir.join("sce_sys/package/work.bin");
    assert_eq!(
        vita.own_license().unwrap().unwrap().path(),
        work_bin.as_path()
    );

    fs::write(&work_bin, license(true)).unwrap();
    assert!(vita.own_license().unwrap().is_none());
    assert!(matches!(
        License::read(&work_bin),
        Err(VitaError::License {
            source: npdrm::LicenseError::NotFake,
            ..
        })
    ));

    fs::remove_file(&work_bin).unwrap();
    assert!(matches!(
        vita.own_license(),
        Err(VitaError::Missing("sce_sys/package/work.bin"))
    ));
}

#[test]
fn rejects_the_license_of_another_game_and_names_the_right_one() {
    let temp = TempDir::new().unwrap();
    let rif = temp.path().join(RIF_NAME);
    let mut other = license(false);
    other[0x10..0x24].copy_from_slice(b"JP0000-PCSE00000_00-");
    fs::write(&rif, other).unwrap();

    let error = License::read(&rif).unwrap_err();
    assert!(matches!(
        &error,
        VitaError::License {
            source: npdrm::LicenseError::WrongGame(id),
            ..
        } if id == "JP0000-PCSE00000_00-"
    ));
    assert!(
        error
            .to_string()
            .contains("ux0:nonpdrm/license/app/PCSG00415/")
    );
}

/// A memory card as `VitaShell`'s USB mode mounts it: the game in `app/`, a bought game's
/// licence in `nonpdrm/`, and another game's patch in `rePatch/`.
fn fake_card(root: &Path) -> (PathBuf, PathBuf) {
    let card = root.join("card");
    let game = fake_vita(&card.join("app"), TITLE_ID, "01.00");
    fs::write(game.join("sce_sys/package/work.bin"), license(true)).unwrap();
    let rif_dir = card.join("nonpdrm/license/app").join(TITLE_ID);
    fs::create_dir_all(&rif_dir).unwrap();
    fs::write(rif_dir.join(RIF_NAME), license(false)).unwrap();
    fs::create_dir_all(card.join("rePatch/PCSB00724")).unwrap();
    fs::write(card.join("rePatch/PCSB00724/eboot.bin"), "another game").unwrap();
    (card, game)
}

#[test]
fn finds_the_game_and_its_license_on_a_memory_card() {
    let temp = TempDir::new().unwrap();
    let (card, game) = fake_card(temp.path());
    let elsewhere = temp.path().join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();

    let found = Card::among([elsewhere, card.clone(), temp.path().join("missing")]);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].root(), card.as_path());
    assert_eq!(found[0].game_dir(), game);

    let vita = Vita::identify(&found[0].game_dir()).unwrap();
    assert!(vita.own_license().unwrap().is_none(), "a bought game");
    let on_card = Card::of(&vita).unwrap();
    assert_eq!(on_card, found[0]);
    let rif = card
        .join("nonpdrm/license/app")
        .join(TITLE_ID)
        .join(RIF_NAME);
    assert_eq!(on_card.license(), Some(rif.clone()));
    assert!(License::read(&rif).is_ok());
    assert_eq!(on_card.patch_dir(), card.join("rePatch").join(TITLE_ID));

    let loose = Vita::identify(&fake_vita(temp.path(), TITLE_ID, "01.00")).unwrap();
    assert_eq!(Card::of(&loose), None);
}

fn file_names(dir: &Path) -> Vec<std::ffi::OsString> {
    let mut names: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    names.sort();
    names
}

/// Built files as `write_patch` leaves them before installing.
fn fake_build(root: &Path) -> PathBuf {
    let built = root.join("built");
    fs::create_dir_all(built.join("sce_sys/manual")).unwrap();
    fs::write(built.join("eboot.bin"), "new eboot").unwrap();
    fs::write(built.join("sce_sys/manual/001.png"), "new page").unwrap();
    built
}

#[test]
fn writes_only_the_games_patch_onto_the_memory_card() {
    let temp = TempDir::new().unwrap();
    let (card, game) = fake_card(temp.path());
    let vita = Vita::identify(&game).unwrap();
    let title = card.join("rePatch").join(TITLE_ID);
    fs::create_dir_all(&title).unwrap();
    fs::write(title.join("stale.pak"), "an earlier patch").unwrap();
    let killed_run = card.join("rePatch/.PCSG00415.partial");
    fs::create_dir_all(&killed_run).unwrap();
    fs::write(killed_run.join("eboot.bin"), "half a patch").unwrap();
    let before = file_names(&card);

    let out = OutputDir::new(&card, &vita).unwrap();
    assert!(out.on_card(), "the card's root is outside app/PCSG00415");
    let repatch = out.install(&fake_build(temp.path()), "Español").unwrap();

    assert_eq!(repatch, card.join("rePatch"));
    assert_eq!(file_names(&card), before, "no README.txt or notices");
    assert_eq!(file_names(&repatch), ["PCSB00724", TITLE_ID]);
    assert_eq!(file_names(&title), ["eboot.bin", "sce_sys"]);
    assert_eq!(fs::read(title.join("eboot.bin")).unwrap(), b"new eboot");
    assert_eq!(
        fs::read(card.join("rePatch/PCSB00724/eboot.bin")).unwrap(),
        b"another game"
    );
    assert!(game.join("sce_sys/param.sfo").is_file());
}

#[cfg(unix)]
#[test]
fn a_failed_copy_leaves_the_earlier_patch_as_it_was() {
    use std::os::unix::fs::PermissionsExt;

    let temp = TempDir::new().unwrap();
    let (card, game) = fake_card(temp.path());
    let vita = Vita::identify(&game).unwrap();
    let title = card.join("rePatch").join(TITLE_ID);
    fs::create_dir_all(&title).unwrap();
    fs::write(title.join("eboot.bin"), "an earlier patch").unwrap();
    let built = fake_build(temp.path());
    let unreadable = built.join("sce_sys");
    fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o000)).unwrap();

    let installed = OutputDir::new(&card, &vita)
        .unwrap()
        .install(&built, "Español");
    fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o755)).unwrap();

    assert!(matches!(installed, Err(OutputError::Io { .. })));
    assert_eq!(
        file_names(&card.join("rePatch")),
        ["PCSB00724", TITLE_ID],
        "no half-copied patch beside the earlier one"
    );
    assert_eq!(file_names(&title), ["eboot.bin"]);
    assert_eq!(
        fs::read(title.join("eboot.bin")).unwrap(),
        b"an earlier patch"
    );
}

#[test]
fn writes_the_patch_readme_and_notices_into_another_folder() {
    let temp = TempDir::new().unwrap();
    let (_, game) = fake_card(temp.path());
    let vita = Vita::identify(&game).unwrap();
    let folder = temp.path().join("out");
    let out = OutputDir::new(&folder, &vita).unwrap();
    assert!(!out.on_card());

    out.install(&fake_build(temp.path()), "Español").unwrap();
    assert!(
        folder
            .join("rePatch")
            .join(TITLE_ID)
            .join("eboot.bin")
            .is_file()
    );
    let readme = fs::read_to_string(folder.join("README.txt")).unwrap();
    assert!(
        readme.starts_with("CLANNAD Vita patch, Español\n"),
        "{readme}"
    );
    assert_eq!(
        fs::read_to_string(folder.join("THIRD_PARTY_LICENSES.txt")).unwrap(),
        third_party_licenses()
    );
}

#[test]
fn rejects_a_steam_folder_without_its_files() {
    let temp = TempDir::new().unwrap();
    assert!(matches!(
        Steam::identify(temp.path()),
        Err(SteamError::NotSteamFolder(_))
    ));
    fs::write(temp.path().join("Seen.txt"), "not the scenes").unwrap();
    let steam = Steam::identify(temp.path()).unwrap();
    assert!(matches!(
        steam.verify(|_| {}),
        Err(SteamError::Modified(name)) if name == "Seen.txt"
    ));
}

#[test]
fn refuses_to_write_inside_the_game_folder() {
    let temp = TempDir::new().unwrap();
    let dir = fake_vita(temp.path(), TITLE_ID, "01.00");
    let vita = Vita::identify(&dir).unwrap();
    assert!(matches!(
        OutputDir::new(&dir.join("out"), &vita),
        Err(OutputError::InsideGame { .. })
    ));
    assert!(OutputDir::new(&temp.path().join("out"), &vita).is_ok());
}

#[test]
fn the_licence_notices_cover_ffmpeg_x264_and_the_ported_code() {
    let notices = third_party_licenses();
    for name in [
        "ffmpeg",
        "x264",
        "Copyright (C) 2026 Vita3K team",
        "vita-toolchain",
        "clap",
        "Literata",
        "M+ Project",
        "Crimson Pro",
        "Caveat",
    ] {
        assert!(notices.contains(name), "{name}");
    }
}

fn real_inputs() -> Option<(PathBuf, PathBuf)> {
    let (Some(vita), Some(steam)) = (
        std::env::var_os("CLANNADVITA_VITA_APP"),
        std::env::var_os("CLANNADVITA_STEAM_DIR"),
    ) else {
        eprintln!(
            "skipped: set CLANNADVITA_VITA_APP and CLANNADVITA_STEAM_DIR to run the full build"
        );
        return None;
    };
    Some((vita.into(), steam.into()))
}

#[test]
fn builds_the_whole_patch_from_real_data() {
    let Some((vita_dir, steam_dir)) = real_inputs() else {
        return;
    };
    let temp = TempDir::new().unwrap();
    let out = std::env::var_os("CLANNADVITA_PATCHER_OUT")
        .map_or_else(|| temp.path().join("out"), PathBuf::from);
    let vita = Vita::identify(&vita_dir).unwrap();
    let steam = Steam::identify(&steam_dir).unwrap();
    let license = vita.own_license().unwrap().expect("a NoNpDrm work.bin");
    let game = vita
        .decrypt(&license, &temp.path().join("game"), |_| {})
        .unwrap();
    steam.verify(|_| {}).unwrap();

    let repatch = write_patch(
        &game,
        &steam,
        &license,
        &Translation::english().unwrap(),
        &OutputDir::new(&out, &vita).unwrap(),
        &temp.path().join("build"),
        &|_: &str| {},
    )
    .unwrap();
    let game_dir = game.dir();

    let title = repatch.join(TITLE_ID);
    let mut files: Vec<String> = fs::read_dir(&title)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    files.sort();
    assert_eq!(
        files,
        [
            "eboot.bin",
            "ed00.mp4",
            "imgcg.tbl",
            "imgcg00.pak",
            "imgscr.tbl",
            "imgscr00.pak",
            "imgsys.tbl",
            "imgsys00.pak",
            "op00.mp4",
            "sce_sys"
        ]
    );
    let mut pages: Vec<String> = fs::read_dir(title.join("sce_sys/manual"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    pages.sort();
    let originals: Vec<String> = (1..=26).map(|page| format!("{page:03}.png")).collect();
    assert_eq!(
        pages, originals,
        "all 26 manual pages, since rePatch can't drop one"
    );
    let left: Vec<_> = fs::read_dir(&out)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(
        left.len(),
        3,
        "rePatch, README.txt and the licences only: {left:?}"
    );
    assert!(
        fs::read_to_string(out.join("README.txt"))
            .unwrap()
            .contains("ux0:rePatch/PCSG00415/")
    );
    assert_eq!(
        fs::read_to_string(out.join("THIRD_PARTY_LICENSES.txt")).unwrap(),
        third_party_licenses()
    );

    let fself = fs::read(title.join("eboot.bin")).unwrap();
    let elf = eboot::decrypt(&fself, &[]).unwrap();
    eboot::Elf::parse(&elf).unwrap();

    assert_archives_keep_their_files(game_dir, &title);

    assert_fonts_and_rendered_images_survive(game_dir, &steam_dir, &title);

    assert_movies_and_staff_rolls(game_dir, &title);
}

/// A translation that is wrong in every file is reported whole, before any movie encodes.
#[test]
fn a_broken_translation_has_all_its_problems_in_one_report() {
    let Some((vita_dir, steam_dir)) = real_inputs() else {
        return;
    };
    let temp = TempDir::new().unwrap();
    let folder = temp.path().join("translation");
    let pictures = folder.join("overrides/g00");
    fs::create_dir_all(&pictures).unwrap();
    fs::write(folder.join("notes.doc"), "").unwrap();
    fs::write(pictures.join("SCLA0419.png"), "not a PNG").unwrap();
    // Scene 7500 leaves the index, with an offset and a length of zero.
    let mut seen = fs::read(steam_dir.join("Seen.txt")).unwrap();
    seen[7500 * 8..][..8].fill(0);
    fs::write(folder.join("Seen.txt"), seen).unwrap();
    let json = format!(
        r#"{{
            "language": "Test",
            "system": {{
                "save_promt": "Save?",
                "save_prompt": "{{centre}}Save?",
                "skip_progress": "Skipping messages. Please wait for a moment."
            }},
            "dates": {{"months": ["", "", "", "A very long April", "", "", "", "", "", "", "", ""]}},
            "speakers": {{"Nagisa": "Nagisa Furukawa of the Furukawa bakery"}},
            "lines": {{"05a743b:496": "{}", "05a743b:9999": "Nobody says this."}},
            "glossary": {{"1": {{"term": "{}"}}}},
            "opening_cards": {{"fuko_ibuki": "Фуко"}},
            "images": {{"config_text": {{"font": "The font that every message is in"}}}},
            "manual": {{"page_001": {{"title": "Contents ő"}}}},
            "credits": {{"original_picture": "Original pictures and characters"}}
        }}"#,
        "Congratulations! ".repeat(60),
        "Term ".repeat(30),
    );
    fs::write(folder.join("translation.json"), &json).unwrap();

    let vita = Vita::identify(&vita_dir).unwrap();
    let license = vita.own_license().unwrap().expect("a NoNpDrm work.bin");
    let game = vita
        .decrypt(&license, &temp.path().join("game"), |_| {})
        .unwrap();
    let steps = Mutex::new(Vec::new());
    let out = temp.path().join("out");
    let error = write_patch(
        &game,
        &Steam::identify(&steam_dir).unwrap().with_overrides(&folder),
        &license,
        &Translation::load(&folder).unwrap(),
        &OutputDir::new(&out, &vita).unwrap(),
        &temp.path().join("build"),
        &|step: &str| steps.lock().unwrap().push(step.to_owned()),
    )
    .unwrap_err();
    let OutputError::Translation(problems) = error else {
        panic!("{error}");
    };
    assert_eq!(steps.into_inner().unwrap(), ["Text, game code and credits"]);
    assert!(!out.exists(), "nothing is written");
    assert_eq!(
        fs::read_to_string(folder.join("translation.json")).unwrap(),
        json,
        "no lines are taken from a Seen.txt with other lines than Steam's"
    );

    let report = report::full(&problems);
    let lines: Vec<&str> = report.lines().filter(|line| !line.is_empty()).collect();
    let expected = [
        ("The translation has 15 problems.", ""),
        ("translation folder: 1 problem", ""),
        ("  notes.doc: ", "is nothing Nagisa can use"),
        ("translation.json: 12 problems", ""),
        ("  system.save_prompt: ", "has {centre}, which is no token"),
        ("  system.save_promt: ", "is no entry of this patch"),
        ("  lines.05a743b:9999: ", "names no story message"),
        ("  system.skip_progress: ", "The space is 43 bytes."),
        ("  glossary.1.term: ", "The space is 2 lines."),
        ("  lines.05a743b:496: ", "A message has room for 12"),
        ("  speakers.Nagisa: ", "The space is 39 bytes."),
        (
            "  dates.label with dates.months.4: ",
            "The space is 215 px.",
        ),
        ("  credits.original_picture: ", "on its title card"),
        (
            "  opening_cards.fuko_ibuki: ",
            "which the cards' font lacks",
        ),
        ("  images.config_text.font: ", "The space is 264 px."),
        (
            "  manual.page_001.title: ",
            "has 'ő', which the image fonts lack",
        ),
        ("Seen.txt: 1 problem", ""),
        ("  scene 7500: ", "is missing"),
        ("overrides: 1 problem", ""),
        ("  overrides/g00/SCLA0419.png: ", "can't be read"),
    ];
    assert_eq!(lines.len(), expected.len(), "{report}");
    for (line, (start, what)) in lines.into_iter().zip(expected) {
        assert!(line.starts_with(start) && line.contains(what), "{line}");
    }
}

/// Each archive holds the original's files, plus the Dangopedia page's new art in `imgsys`, and
/// every entry reads.
fn assert_archives_keep_their_files(game_dir: &Path, title: &Path) {
    for archive in ["imgcg", "imgscr", "imgsys"] {
        let mut built = tblpak::Archive::open(&title.join(format!("{archive}.tbl"))).unwrap();
        let original = tblpak::Archive::open(&game_dir.join(format!("{archive}.tbl"))).unwrap();
        let ids = |archive: &tblpak::Archive| -> Vec<u32> {
            archive
                .table()
                .entries()
                .iter()
                .map(|entry| entry.id)
                .collect()
        };
        let mut expected = ids(&original);
        if archive == "imgsys" {
            // The Dangopedia page's art is new.
            expected.extend(
                [images::dango::PAGE_PATH, images::dango::PARTS_PATH]
                    .map(|path| tblpak::path_id(path.as_bytes())),
            );
            expected.sort_unstable();
        }
        assert_eq!(ids(&built), expected, "{archive}: the same files");
        for entry in built.table().entries().to_vec() {
            built.read_entry(&entry).unwrap();
        }
    }
}

/// Both movies are re-encoded around the original audio, and the English staff rolls replace
/// the Japanese ones in `imgcg`.
fn assert_movies_and_staff_rolls(vita_dir: &Path, title: &Path) {
    for (movie, frames) in [("op00.mp4", 4566), ("ed00.mp4", 8452)] {
        let streams = native::probe(&title.join(movie)).unwrap();
        let original = native::probe(&vita_dir.join(movie)).unwrap();
        assert_eq!(streams[0].kind, StreamKind::Audio, "{movie}");
        assert!(
            streams[0].payload == original[0].payload,
            "{movie}: the audio isn't the original's"
        );
        let video = &streams[1];
        assert_eq!(
            (video.width, video.height, video.packets),
            (960, 544, frames)
        );
        assert_eq!((video.profile, video.level), (100, 31), "{movie}");
    }

    assert_opening_cards(&title.join("op00.mp4"));

    let mut imgcg = tblpak::Archive::open(&title.join("imgcg.tbl")).unwrap();
    let credits =
        ending::render_credits(vita_dir, &Translation::english().unwrap().credits).unwrap();
    for item in &credits.images {
        assert_eq!(
            imgcg.read(item.id).unwrap(),
            item.image.encode().unwrap(),
            "imgcg {:07x} is the English staff roll",
            item.id
        );
    }
}

/// A frame in the middle of each name card's hold, and the columns its kanji cover.
const CARD_HOLDS: [(usize, (usize, usize)); 8] = [
    (1340, (190, 360)),
    (1540, (605, 775)),
    (1740, (110, 420)),
    (2730, (160, 370)),
    (2925, (585, 795)),
    (3055, (125, 385)),
    (3145, (615, 780)),
    (3245, (150, 370)),
];

/// The built opening differs from Steam's frames where the name cards' kanji were, and only
/// there, apart from the encode's own noise.
fn assert_opening_cards(built: &Path) {
    let Some(steam) = std::env::var_os("CLANNADVITA_STEAM_DIR").map(PathBuf::from) else {
        return;
    };
    let wanted: Vec<usize> = CARD_HOLDS.iter().map(|(index, _)| *index).collect();
    let grab = |path: &Path, filters: &str| {
        let mut frames = std::collections::BTreeMap::new();
        native::decode_movie(path, filters, &mut |index, picture| {
            if wanted.contains(&index) {
                frames.insert(index, picture.planes[0].clone());
            }
        })
        .unwrap();
        frames
    };
    let original = grab(&steam.join("mov").join("op00_kfx.wmv"), opening::FILTERS);
    let english = grab(built, "format=yuv420p");
    let mean_difference = |a: &[u8], b: &[u8], rows: (usize, usize), columns: (usize, usize)| {
        let mut sum = 0_u64;
        let mut count = 0_u64;
        for row in rows.0..rows.1 {
            for column in columns.0..columns.1 {
                let at = row * opening::WIDTH + column;
                sum += u64::from(a[at].abs_diff(b[at]));
                count += 1;
            }
        }
        sum / count
    };
    for (index, columns) in CARD_HOLDS {
        let (before, after) = (&original[&index], &english[&index]);
        assert!(
            mean_difference(before, after, (88, 122), columns) > 20,
            "frame {index}: the kanji are still there"
        );
        assert!(
            mean_difference(before, after, (150, opening::HEIGHT), (0, opening::WIDTH)) < 3,
            "frame {index}: the picture below the card changed"
        );
    }
}

/// Each archive is repacked once, so the builder's fonts and every rendered image survive the
/// repack of the other replacements.
fn assert_fonts_and_rendered_images_survive(vita_dir: &Path, steam_dir: &Path, title: &Path) {
    let mut imgsys = tblpak::Archive::open(&title.join("imgsys.tbl")).unwrap();
    for (id, bytes) in builder::fonts::build(
        vita_dir,
        builder::fonts::SHADOW,
        &builder::charset::Charset::default(),
    )
    .unwrap()
    .files
    {
        assert!(imgsys.read(id).unwrap() == bytes, "imgsys font {id:07x}");
    }
    let translation = Translation::english().unwrap();
    for rendered in images::render_all(vita_dir, steam_dir, &translation).unwrap() {
        match (rendered.spec.target, rendered.output) {
            (images::Target::Archive { archive, id }, images::Output::Archive(image)) => {
                let mut built =
                    tblpak::Archive::open(&title.join(format!("{archive}.tbl"))).unwrap();
                assert!(
                    built.read(id).unwrap() == image.encode().unwrap(),
                    "{archive} {id:07x}"
                );
            }
            (images::Target::Manual { page }, images::Output::Manual(png)) => {
                let path = title.join(format!("sce_sys/manual/{page:03}.png"));
                assert!(fs::read(path).unwrap() == png, "manual page {page}");
            }
            _ => unreachable!(),
        }
    }
}
