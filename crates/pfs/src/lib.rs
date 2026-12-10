//! Decrypts files of a Vita game folder copied as it is from `ux0:app`, whose files still carry
//! the PFS layer, the Vita's per-file encryption. Covers the read-only gamedata kind a game
//! installs: `sce_pfs/unicv.db` file tables of version 2 under key slot 0.
//!
//! Written from the algorithm as `docs/technical.md#pfs-decryption` records it. The reverse
//! engineering is motoharu-gosuto's psvpfstools (<https://github.com/motoharu-gosuto/psvpfstools>),
//! and cretz's vitaslop (<https://github.com/cretz/vitaslop>, `ingest/pfscrypt.rs`) served as the
//! reference description. No code is taken from either.
//!
//! The per-sector integrity values in `unicv.db` are not checked. Callers check each plaintext
//! against a known SHA-256 instead.

use std::io::{self, Read, Write};

use aes::Aes128;
use aes::cipher::array::Array;
use aes::cipher::{BlockCipherDecrypt, BlockCipherEncrypt, BlockModeDecrypt, KeyInit, KeyIvInit};
use hmac::{Hmac, Mac};
use sha1::Sha1;

/// The key the Vita's secure processor applies to the klicensee for PFS key slot 0.
const CONTRACT_KEY0: [u8; 16] = [
    0xE1, 0x22, 0x13, 0xB4, 0x80, 0x16, 0xB0, 0xE9, 0x9A, 0xB8, 0x1F, 0x8E, 0xC0, 0x2A, 0xD4, 0xA2,
];
/// The HMAC-SHA1 key that turns a file table's seed into the mask of its sector IVs. The key is
/// 20 bytes. HMAC pads a short key with zeros to the hash's 64-byte block, so the padded form is
/// the same key and needs no length check.
const HMAC_KEY0: [u8; 64] = [
    0xE4, 0x62, 0x25, 0x8B, 0x1F, 0x31, 0x21, 0x56, 0x07, 0x45, 0xDB, 0x62, 0xB1, 0x43, 0x67, 0x23,
    0xD2, 0xBF, 0x80, 0xFE, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

const DB_MAGIC: &[u8; 8] = b"SCEIRODB";
const TABLE_MAGIC: &[u8; 8] = b"SCEIFTBL";
/// `unicv.db` is laid out in pages of this size, and each file table starts a page.
const PAGE_LEN: usize = 0x400;
const SECTOR_LEN_OFFSET: usize = 0x18;
const SEED_OFFSET: usize = 0x34;
const BLOCK_LEN: usize = 16;

pub type Seed = [u8; 20];

#[derive(Debug, thiserror::Error)]
pub enum PfsError {
    #[error("sce_pfs/unicv.db isn't a read-only PFS index")]
    NotUnicv,
    #[error("sce_pfs/unicv.db has no file with this seed")]
    NoFile,
    #[error("reading failed: {0}")]
    Read(#[source] io::Error),
    #[error("writing failed: {0}")]
    Write(#[source] io::Error),
}

/// The file tables of one folder's `unicv.db`, with the sector key its licence gives.
pub struct Decryptor {
    sector_key: [u8; 16],
    tables: Vec<Table>,
}

struct Table {
    seed: Seed,
    sector_len: usize,
}

impl Decryptor {
    /// Reads the file tables of `unicv_db` and derives the sector key from `klicensee`, the key
    /// in the game's licence.
    ///
    /// # Errors
    ///
    /// When `unicv_db` isn't a read-only PFS index.
    pub fn new(unicv_db: &[u8], klicensee: &[u8; 16]) -> Result<Self, PfsError> {
        if !unicv_db.starts_with(DB_MAGIC) {
            return Err(PfsError::NotUnicv);
        }
        let tables = unicv_db
            .as_chunks::<PAGE_LEN>()
            .0
            .iter()
            .filter(|page| page.starts_with(TABLE_MAGIC))
            .map(|page| {
                let mut sector_len = [0; 4];
                sector_len.copy_from_slice(&page[SECTOR_LEN_OFFSET..SECTOR_LEN_OFFSET + 4]);
                let mut seed = [0; 20];
                seed.copy_from_slice(&page[SEED_OFFSET..SEED_OFFSET + 20]);
                Table {
                    seed,
                    sector_len: u32::from_le_bytes(sector_len) as usize,
                }
            })
            .collect();
        let mut sector_key = Array::from(*klicensee);
        Aes128::new(&CONTRACT_KEY0.into()).decrypt_block(&mut sector_key);
        Ok(Self {
            sector_key: sector_key.into(),
            tables,
        })
    }

    /// Decrypts the file whose table carries `seed`, reading the ciphertext from `from` and
    /// writing the plaintext to `to`. For a game's files, the seed is the first 20 bytes of the
    /// plaintext's SHA-256, apart from signed files such as `eboot.bin`.
    ///
    /// # Errors
    ///
    /// When no table has the seed, or reading or writing fails.
    pub fn decrypt(
        &self,
        seed: &Seed,
        from: &mut impl Read,
        to: &mut impl Write,
    ) -> Result<(), PfsError> {
        let table = self
            .tables
            .iter()
            .find(|table| table.seed == *seed)
            .ok_or(PfsError::NoFile)?;
        let mut mac = <Hmac<Sha1> as KeyInit>::new(&HMAC_KEY0.into());
        mac.update(seed);
        let mut mask = [0; BLOCK_LEN];
        mask.copy_from_slice(&mac.finalize().into_bytes()[..BLOCK_LEN]);

        let mut sector = vec![0; table.sector_len];
        let mut offset = 0_u64;
        loop {
            let len = read_full(from, &mut sector).map_err(PfsError::Read)?;
            if len == 0 {
                return Ok(());
            }
            self.decrypt_sector(&mask, offset, &mut sector[..len]);
            to.write_all(&sector[..len]).map_err(PfsError::Write)?;
            if len < sector.len() {
                return Ok(());
            }
            offset += len as u64;
        }
    }

    /// AES-128-CBC under the sector key. The IV is the sector's byte offset, exclusive-or `mask`.
    /// The bytes after the last whole block are exclusive-or the encryption of the last whole
    /// ciphertext block, or of the IV when the sector has no whole block.
    fn decrypt_sector(&self, mask: &[u8; BLOCK_LEN], offset: u64, sector: &mut [u8]) {
        let mut iv = *mask;
        for (byte, offset_byte) in iv.iter_mut().zip(offset.to_le_bytes()) {
            *byte ^= offset_byte;
        }
        let whole = sector.len() - sector.len() % BLOCK_LEN;
        let mut tail_key = iv;
        if whole > 0 {
            tail_key.copy_from_slice(&sector[whole - BLOCK_LEN..whole]);
            let (blocks, _) = Array::slice_as_chunks_mut(&mut sector[..whole]);
            cbc::Decryptor::<Aes128>::new(&self.sector_key.into(), &iv.into())
                .decrypt_blocks(blocks);
        }
        if whole < sector.len() {
            let mut stream = Array::from(tail_key);
            Aes128::new(&self.sector_key.into()).encrypt_block(&mut stream);
            for (byte, key) in sector[whole..].iter_mut().zip(stream) {
                *byte ^= key;
            }
        }
    }
}

/// Fills `buffer` as far as `reader` goes, returning how much it filled.
fn read_full(reader: &mut impl Read, buffer: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buffer.len() {
        match reader.read(&mut buffer[filled..]) {
            Ok(0) => break,
            Ok(read) => filled += read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(filled)
}
