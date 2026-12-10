//! Decryption of a synthetic PFS folder, and of the real game when `CLANNADVITA_VITA_APP` names
//! the `PCSG00415` folder copied as it is from `ux0:app`, with a `NoNpDrm` `work.bin`.

use std::fs::{self, File};
use std::path::PathBuf;

use aes::Aes128;
use aes::cipher::array::Array;
use aes::cipher::{BlockCipherDecrypt, BlockCipherEncrypt, BlockModeEncrypt, KeyInit, KeyIvInit};
use hmac::{Hmac, Mac};
use pfs::{Decryptor, PfsError, Seed};
use sha1::Sha1;
use sha2::{Digest, Sha256};

const CONTRACT_KEY0: [u8; 16] = [
    0xE1, 0x22, 0x13, 0xB4, 0x80, 0x16, 0xB0, 0xE9, 0x9A, 0xB8, 0x1F, 0x8E, 0xC0, 0x2A, 0xD4, 0xA2,
];
const HMAC_KEY0: [u8; 20] = [
    0xE4, 0x62, 0x25, 0x8B, 0x1F, 0x31, 0x21, 0x56, 0x07, 0x45, 0xDB, 0x62, 0xB1, 0x43, 0x67, 0x23,
    0xD2, 0xBF, 0x80, 0xFE,
];
const SECTOR_LEN: usize = 0x40;
const KLICENSEE: [u8; 16] = [0x5A; 16];

fn unicv_db(seeds: &[Seed]) -> Vec<u8> {
    let mut db = vec![0; 0x400];
    db[..8].copy_from_slice(b"SCEIRODB");
    for seed in seeds {
        let mut page = vec![0; 0x400];
        page[..8].copy_from_slice(b"SCEIFTBL");
        page[0x18..0x1c].copy_from_slice(&u32::try_from(SECTOR_LEN).unwrap().to_le_bytes());
        page[0x34..0x48].copy_from_slice(seed);
        db.extend(page);
    }
    db
}

/// The PFS encryption of `plain`, sector by sector, the inverse of what the crate decrypts.
fn encrypt(seed: &Seed, plain: &[u8]) -> Vec<u8> {
    let mut sector_key = Array::from(KLICENSEE);
    Aes128::new(&CONTRACT_KEY0.into()).decrypt_block(&mut sector_key);
    let mut mac = <Hmac<Sha1> as KeyInit>::new_from_slice(&HMAC_KEY0).unwrap();
    mac.update(seed);
    let mask = mac.finalize().into_bytes();

    let mut out = plain.to_vec();
    for (index, sector) in out.chunks_mut(SECTOR_LEN).enumerate() {
        let mut iv = [0; 16];
        iv.copy_from_slice(&mask[..16]);
        let offset = u64::try_from(index * SECTOR_LEN).unwrap();
        for (byte, offset_byte) in iv.iter_mut().zip(offset.to_le_bytes()) {
            *byte ^= offset_byte;
        }
        let whole = sector.len() / 16 * 16;
        let (blocks, _) = Array::slice_as_chunks_mut(&mut sector[..whole]);
        cbc::Encryptor::<Aes128>::new(&sector_key, &iv.into()).encrypt_blocks(blocks);
        let mut stream = Array::from(iv);
        if whole > 0 {
            stream.copy_from_slice(&sector[whole - 16..whole]);
        }
        Aes128::new(&sector_key).encrypt_block(&mut stream);
        for (byte, key) in sector[whole..].iter_mut().zip(stream) {
            *byte ^= key;
        }
    }
    out
}

#[test]
fn decrypts_each_file_by_its_seed() {
    let long_seed = [1; 20];
    let short_seed = [2; 20];
    let decryptor = Decryptor::new(&unicv_db(&[long_seed, short_seed]), &KLICENSEE).unwrap();

    let long: Vec<u8> = (0..2 * SECTOR_LEN + 21)
        .map(|i| u8::try_from(i % 251).unwrap())
        .collect();
    let short = b"seven b".to_vec();
    for (seed, plain) in [(long_seed, long), (short_seed, short)] {
        let encrypted = encrypt(&seed, &plain);
        assert_ne!(encrypted, plain);
        let mut decrypted = Vec::new();
        decryptor
            .decrypt(&seed, &mut encrypted.as_slice(), &mut decrypted)
            .unwrap();
        assert_eq!(decrypted, plain);
    }

    assert!(matches!(
        decryptor.decrypt(&[3; 20], &mut [0_u8; 4].as_slice(), &mut Vec::new()),
        Err(PfsError::NoFile)
    ));
    assert!(matches!(
        Decryptor::new(b"not a database", &KLICENSEE),
        Err(PfsError::NotUnicv)
    ));
}

#[test]
fn decrypts_the_real_game() {
    let Some(app) = std::env::var_os("CLANNADVITA_VITA_APP").map(PathBuf::from) else {
        eprintln!("skipped: set CLANNADVITA_VITA_APP to run this test");
        return;
    };
    let license = fs::read(app.join("sce_sys/package/work.bin")).unwrap();
    let klicensee = npdrm::klicensee(&license).unwrap();
    let decryptor =
        Decryptor::new(&fs::read(app.join("sce_pfs/unicv.db")).unwrap(), &klicensee).unwrap();
    // eboot.bin's seed isn't its plaintext's hash prefix, unlike the other files'.
    for (name, seed, sha256) in [
        (
            "imgsys.tbl",
            "4ec4cf70ac9e376992a72a75aa6f9c30bddcfdd7",
            "4ec4cf70ac9e376992a72a75aa6f9c30bddcfdd7ced7236d7f5214d8dccaf8fb",
        ),
        (
            "eboot.bin",
            "55580454dfd2c39a60668dfcf684d737b93920a6",
            "76b2b2af4ba367ada9dfcd9d464c713d18976f14cd5a4d117bb188b1a9c61b5b",
        ),
    ] {
        let seed: Seed =
            std::array::from_fn(|i| u8::from_str_radix(&seed[2 * i..2 * i + 2], 16).unwrap());
        let mut plain = Vec::new();
        decryptor
            .decrypt(&seed, &mut File::open(app.join(name)).unwrap(), &mut plain)
            .unwrap();
        let actual: String = Sha256::digest(&plain)
            .iter()
            .flat_map(|byte| [byte >> 4, byte & 0xF])
            .filter_map(|nibble| char::from_digit(u32::from(nibble), 16))
            .collect();
        assert_eq!(actual, sha256, "{name}");
    }
}
