//! Golden tests against the retail `PCSG00415` eboot.
//!
//! They run only when `CLANNADVITA_VITA_DIR` names the PFS-decrypted `PCSG00415` folder (its
//! `eboot.bin` is still an NPDRM SELF) and `CLANNADVITA_LICENSE` names the `NoNpDrm` fake
//! license (`sce_sys/package/work.bin` of a `NoNpDrm` dump, or the `.rif`). Game data never
//! enters the repo.

use std::fs;
use std::path::PathBuf;

use eboot::Elf;
use sha2::{Digest, Sha256};

/// SHA-256 of the decrypted retail ELF, `eboot_orig.elf` in the research notes.
const ELF_SHA256: &str = "31605f81bd54e07e8f861c085f7ac9b87642a1cf13ad89af43007a23fdd14e56";
/// SHA-256 of `vita-make-fself -c -a 0x210000101cce019f eboot_orig.elf eboot.bin`, built by
/// vita-toolchain c527abce.
const FSELF_SHA256: &str = "dd2200be3302e029ae99a9b79a42892aa506f1b5a7e5c36f9e5be68849ef543c";
/// Where the `module_nid` of `module_info` sits in the retail ELF. The signer rewrites it.
const MODULE_NID_FILE_OFFSET: usize = 0xe0 + 0xa_9898 + 0x34;

fn hex_sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .flat_map(|byte| [byte >> 4, byte & 0xF])
        .filter_map(|nibble| char::from_digit(u32::from(nibble), 16))
        .collect()
}

fn license() -> Option<(Vec<u8>, Vec<u8>)> {
    let (Some(vita), Some(license)) = (
        std::env::var_os("CLANNADVITA_VITA_DIR"),
        std::env::var_os("CLANNADVITA_LICENSE"),
    ) else {
        eprintln!("skipped: set CLANNADVITA_VITA_DIR and CLANNADVITA_LICENSE to run this test");
        return None;
    };
    let self_file = fs::read(PathBuf::from(vita).join("eboot.bin")).expect("eboot.bin");
    Some((self_file, fs::read(license).expect("license")))
}

#[test]
fn decrypts_the_retail_eboot() {
    let Some((self_file, license)) = license() else {
        return;
    };
    let elf = eboot::decrypt(&self_file, &license).expect("decrypts");
    assert_eq!(hex_sha256(&elf), ELF_SHA256);
    let relaid = Elf::parse(&elf).expect("parses").to_bytes();
    assert!(relaid == elf, "laying the ELF out again changed it");
}

#[test]
fn signs_like_vita_make_fself() {
    let Some((self_file, license)) = license() else {
        return;
    };
    let elf = eboot::decrypt(&self_file, &license).expect("decrypts");
    let fself = Elf::parse(&elf).expect("parses").to_fself();
    assert_eq!(hex_sha256(&fself), FSELF_SHA256);

    let signed_elf = eboot::decrypt(&fself, &[]).expect("plain SELF needs no license");
    let nid = MODULE_NID_FILE_OFFSET..MODULE_NID_FILE_OFFSET + 4;
    assert_eq!(signed_elf.len(), elf.len());
    assert_eq!(signed_elf[..nid.start], elf[..nid.start]);
    assert_eq!(signed_elf[nid.end..], elf[nid.end..]);
}

#[test]
fn rejects_a_console_bound_or_wrong_license() {
    let Some((self_file, license)) = license() else {
        return;
    };
    let mut bound = license.clone();
    bound[8..16].fill(0x11);
    assert!(matches!(
        eboot::decrypt(&self_file, &bound),
        Err(eboot::DecryptError::License(npdrm::LicenseError::NotFake))
    ));
    let mut wrong = license;
    wrong[0x50] ^= 1;
    assert!(matches!(
        eboot::decrypt(&self_file, &wrong),
        Err(eboot::DecryptError::WrongLicense)
    ));
}
