//! The patched eboot: the committed payload against its sources, and the patch of the player's
//! eboot. Each test skips without its environment variables.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

use builder::charset::Charset;
use builder::eboot::{EbootError, PAYLOAD, patch};
use builder::names::{Clashes, clashes};
use builder::payload::PayloadTexts;
use builder::text::read_steam;
use builder::{DANGOPEDIA, dango, fonts, strings};
use reallive::Seen;
use translation::Translation;

/// The committed blob must match its sources. Needs `VITASDK`.
#[test]
fn payload_matches_its_sources() {
    let Some(vitasdk) = env::var_os("VITASDK") else {
        eprintln!("skipped: set VITASDK to rebuild the payload");
        return;
    };
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../payload");
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join("payload");
    fs::create_dir_all(&out).expect("payload build directory");
    let status = Command::new("make")
        .arg("-C")
        .arg(&source)
        .arg(format!("OUT={}", out.display()))
        .arg(format!("VITASDK={}", vitasdk.to_string_lossy()))
        .status()
        .expect("runs make");
    assert!(status.success(), "make -C payload: {status}");
    let built = fs::read(out.join("payload.bin")).expect("payload.bin");
    assert!(
        built == PAYLOAD,
        "payload/payload.bin is stale: run `make -C payload` and commit it"
    );
}

/// The clash lists of the player's Steam folder, which hold every name.
fn steams_clashes(steam: &Path) -> Clashes {
    let seen =
        Seen::new(fs::read(steam.join("Seen.txt")).expect("Seen.txt")).expect("reads Seen.txt");
    let clashes = clashes(&seen).expect("reads the clash lists");
    assert_eq!((clashes.major.len(), clashes.minor.len()), (32, 39));
    let mut all = clashes.major.iter().chain(&clashes.minor);
    assert!(all.all(|clash| !clash.surname.is_empty() && !clash.given.is_empty()));
    clashes
}

/// Patches the player's eboot. Needs `CLANNADVITA_VITA_DIR`, `CLANNADVITA_LICENSE` and
/// `CLANNADVITA_STEAM_DIR`. Writes the result to `CLANNADVITA_EBOOT_OUT` when set, for a `Vita3K`
/// boot test.
#[test]
fn patches_the_retail_eboot() {
    let (Some(vita), Some(license), Some(steam)) = (
        env::var_os("CLANNADVITA_VITA_DIR"),
        env::var_os("CLANNADVITA_LICENSE"),
        env::var_os("CLANNADVITA_STEAM_DIR"),
    ) else {
        eprintln!(
            "skipped: set CLANNADVITA_VITA_DIR, CLANNADVITA_LICENSE and CLANNADVITA_STEAM_DIR"
        );
        return;
    };
    let steam = PathBuf::from(steam);
    let clashes = steams_clashes(&steam);

    let vita = PathBuf::from(vita);
    let dbs = fs::read(steam.join(DANGOPEDIA)).expect("dangopedia.dbs");
    let entries = reallive::dangopedia(&dbs).expect("reads dangopedia.dbs");
    let translation = Translation::english().expect("the shipped translation");
    let mut charset = Charset::default();
    let mut problems = Vec::new();
    let strings = strings::encode(&translation.system, &mut charset, &mut problems)
        .expect("has every string");
    let (script, _) = read_steam(&steam, &translation, &mut problems).expect("reads the scenes");
    let entries =
        dango::encode(&entries, &script, &translation, &mut charset).expect("encodes the entries");
    let texts = PayloadTexts::encode(&translation, &script, &mut charset, &mut problems)
        .expect("has every text");
    let fonts = fonts::build(&vita, fonts::SHADOW, &charset).expect("builds the fonts");
    let unlocks = BTreeMap::from([(0, BTreeSet::from([1]))]);
    let dangopedia = dango::data(&entries, &unlocks, &fonts.merged).expect("builds the data");
    problems.extend(texts.check(&fonts.merged, &charset));
    assert_eq!(problems, []);
    let texts = texts.data().expect("builds the texts");

    let self_file = fs::read(vita.join("eboot.bin")).expect("eboot.bin");
    let license = fs::read(license).expect("license");
    let signed = patch(
        &self_file,
        &license,
        &clashes,
        &dangopedia,
        &texts,
        &strings,
    )
    .expect("patches");

    let elf = eboot::decrypt(&signed, &[]).expect("a plain SELF needs no license");
    let original = eboot::decrypt(&self_file, &license).expect("decrypts");
    // The payload, then the strings too long for their slots.
    assert!(elf.len() - original.len() > PAYLOAD.len().next_multiple_of(16));
    let mut parsed = eboot::Elf::parse(&elf).expect("parses");
    assert_eq!(parsed.read(0x810b_45f8, 8).expect("reads"), b"Okazaki\0");
    assert_eq!(parsed.read(0x810b_4600, 8).expect("reads"), b"Tomoya\0\0");
    assert_eq!(parsed.read(0x810b_ce74, 8).expect("reads"), b"Surname\0");
    let first_major = &clashes.major[0];
    let slot = parsed.read(0x810b_c4c4, 16).expect("reads");
    assert_eq!(&slot[..first_major.surname.len()], first_major.surname);
    assert_eq!(
        parsed.read(0x810b_30a0, 8).expect("reads"),
        b"Yes\0\0\0\0\0"
    );
    // The trial-version notice is longer than its slot, so it moves after the payload, and the
    // message table at 0x810b4288 points at the copy.
    let table_entry = parsed.read(0x810b_4288, 4).expect("reads");
    let moved = u32::from_le_bytes(table_entry.try_into().expect("4 bytes"));
    assert!(moved > 0x810c_7000);
    let english = b"Not available in the trial version.\0";
    assert_eq!(parsed.read(moved, english.len()).expect("reads"), english);
    // The payload finds the Dangopedia data from the word at payload base + 44, and its own texts
    // from the one at + 52.
    for (slot, expected) in [(0x810c_7000 + 44, &dangopedia), (0x810c_7000 + 52, &texts)] {
        let offset = parsed.read(slot, 4).expect("reads");
        let data = slot + u32::from_le_bytes(offset.try_into().expect("4 bytes"));
        assert_eq!(parsed.read(data, expected.len()).expect("reads"), expected);
    }
    // The save screens' time stamp goes to the payload's English date at payload base + 48:
    // redirecting the call succeeds only when it already calls that entry.
    let date_entry = 0x810c_7000 + 48;
    parsed
        .redirect_call(0x8101_afe4, date_entry, date_entry)
        .expect("the time stamp calls the payload");
    // Story choices wrap at 472 px, and the choice vtable's update is the payload's.
    assert_eq!(
        parsed.read(0x8105_d94e, 4).expect("reads"),
        [0x5f, 0xf4, 0xec, 0x73]
    );
    assert_eq!(
        parsed.read(0x810c_49a4, 4).expect("reads"),
        (0x810c_7000_u32 + 68 + 1).to_le_bytes()
    );
    // The Config buttons tab reads and writes its D-pad right row through payload base + 72
    // and + 76.
    for (entry, sites) in [
        (0x810c_7000 + 72, [0x8101_2300, 0x810a_19fe]),
        (0x810c_7000 + 76, [0x8101_2e34, 0x8101_2e9a]),
    ] {
        for site in sites {
            parsed
                .redirect_call(site, entry, entry)
                .expect("the buttons tab calls the payload");
        }
    }
    assert!(matches!(
        patch(&signed, &[], &clashes, &dangopedia, &texts, &strings),
        Err(EbootError::PayloadBase(_))
    ));
    if let Some(out) = env::var_os("CLANNADVITA_EBOOT_OUT").map(PathBuf::from) {
        fs::create_dir_all(out.parent().expect("output directory")).expect("directory");
        fs::write(&out, &signed).expect("writes the eboot");
    }
}
