//! The CLANNAD Vita `eboot.bin`: NPDRM decryption, code-segment growth and fake signing.
//!
//! [`decrypt`] turns the player's NPDRM SELF into its ELF with their `NoNpDrm` license. [`Elf`]
//! appends code to the text segment, redirects calls into it, patches bytes and repoints
//! references.
//! [`Elf::to_fself`] signs the result for rePatch.

mod bytes;
mod decrypt;
mod elf;
mod fself;
mod reloc;

pub use decrypt::{DecryptError, decrypt};
pub use elf::{EditError, Elf, ElfError};
