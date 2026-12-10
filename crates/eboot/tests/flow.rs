//! The spike's `HELLO FROM C` hook, injected end to end: decrypt, grow text, redirect the eight
//! calls to the text layout routine, sign.
//!
//! Needs `CLANNADVITA_VITA_DIR` and `CLANNADVITA_LICENSE` (see `golden.rs`) and `VITASDK`, the
//! `VitaSDK` install that builds `tests/hook/`. Without them it skips. When
//! `CLANNADVITA_EBOOT_OUT` is set, the signed eboot is written there for a `Vita3K` boot test.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

use eboot::Elf;
use sha2::{Digest, Sha256};

/// The engine's text layout routine, `(ctx, Shift-JIS text, layout or NULL)`.
const LAYOUT_TEXT: u32 = 0x8103_a25a;
/// Every direct call to [`LAYOUT_TEXT`]. Nothing calls it indirectly.
const CALLERS: [u32; 8] = [
    0x8100_ba72,
    0x8102_9536,
    0x8102_95c6,
    0x8102_965a,
    0x8102_97c4,
    0x8102_ce0c,
    0x8102_d6b8,
    0x8104_e168,
];
/// The retail text end, `0x810c6ff4`, rounded up to 16. `tests/hook/` is linked here.
const HOOK_BASE: u32 = 0x810c_7000;
/// SHA-256 of the spike's `hooked.elf` (`grow_text.py` with the same hook and call sites).
const HOOKED_SHA256: &str = "dc80879e066e1a52a29d10e64745e178cf38ecd0a7270964e49706255a9004be";

fn hex_sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .flat_map(|byte| [byte >> 4, byte & 0xF])
        .filter_map(|nibble| char::from_digit(u32::from(nibble), 16))
        .collect()
}

fn run(program: &Path, args: &[&str]) {
    let status = Command::new(program)
        .args(args)
        .status()
        .unwrap_or_else(|error| panic!("{}: {error}", program.display()));
    assert!(status.success(), "{} {args:?}: {status}", program.display());
}

/// Compiles and links the hook at [`HOOK_BASE`] with the spike's flags and returns its code.
fn build_hook(vitasdk: &Path) -> Vec<u8> {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/hook");
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join("hook");
    fs::create_dir_all(&out).expect("hook build directory");
    let tool = |name: &str| vitasdk.join("bin").join(format!("arm-vita-eabi-{name}"));
    let path = |dir: &Path, name: &str| dir.join(name).to_string_lossy().into_owned();
    let (hook_o, syms_o) = (path(&out, "hook.o"), path(&out, "syms.o"));
    let (hook_elf, hook_bin) = (path(&out, "hook.elf"), path(&out, "hook.bin"));
    run(
        &tool("gcc"),
        &[
            "-mthumb",
            "-march=armv7-a",
            "-mfpu=neon",
            "-mfloat-abi=hard",
            "-O2",
            "-fPIC",
            "-ffreestanding",
            "-ffunction-sections",
            "-fno-asynchronous-unwind-tables",
            "-c",
            &path(&source, "hook.c"),
            "-o",
            &hook_o,
        ],
    );
    run(
        &tool("gcc"),
        &["-c", &path(&source, "syms.S"), "-o", &syms_o],
    );
    run(
        &tool("ld"),
        &[
            "-nostdlib",
            &format!("--defsym=HOOK_BASE={HOOK_BASE:#x}"),
            "-T",
            &path(&source, "hook.ld"),
            &hook_o,
            &syms_o,
            "-o",
            &hook_elf,
        ],
    );
    run(
        &tool("objcopy"),
        &["-O", "binary", "-j", ".text", &hook_elf, &hook_bin],
    );
    fs::read(&hook_bin).expect("hook.bin")
}

#[test]
fn hook_replaces_every_message() {
    let (Some(vita), Some(license), Some(vitasdk)) = (
        env::var_os("CLANNADVITA_VITA_DIR"),
        env::var_os("CLANNADVITA_LICENSE"),
        env::var_os("VITASDK"),
    ) else {
        eprintln!("skipped: set CLANNADVITA_VITA_DIR, CLANNADVITA_LICENSE and VITASDK");
        return;
    };
    let hook = build_hook(Path::new(&vitasdk));
    let self_file = fs::read(PathBuf::from(vita).join("eboot.bin")).expect("eboot.bin");
    let license = fs::read(license).expect("license");
    let mut elf =
        Elf::parse(&eboot::decrypt(&self_file, &license).expect("decrypts")).expect("parses");

    assert_eq!(elf.append_to_text(&hook).expect("appends"), HOOK_BASE);
    for site in CALLERS {
        elf.redirect_call(site, LAYOUT_TEXT, HOOK_BASE)
            .expect("redirects");
    }
    assert!(matches!(
        elf.redirect_call(CALLERS[0], LAYOUT_TEXT, HOOK_BASE),
        Err(eboot::EditError::UnexpectedTarget { .. })
    ));
    let hooked = elf.to_bytes();
    assert_eq!(hex_sha256(&hooked), HOOKED_SHA256);

    let fself = elf.to_fself();
    let signed_elf = eboot::decrypt(&fself, &[]).expect("plain SELF needs no license");
    assert_eq!(signed_elf.len(), hooked.len());
    if let Some(out) = env::var_os("CLANNADVITA_EBOOT_OUT").map(PathBuf::from) {
        fs::create_dir_all(out.parent().expect("output directory")).expect("output directory");
        fs::write(&out, &fself).expect("writes the eboot");
        eprintln!("wrote {}", out.display());
    }
}
