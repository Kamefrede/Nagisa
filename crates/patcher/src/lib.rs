//! Front end of the CLANNAD Vita patch: decrypts and checks the player's `PCSG00415` folder,
//! copied as it is from `ux0:app`, checks their Steam CLANNAD folder, then builds a ready
//! `rePatch` folder.

mod assets;
mod card;
mod known;
mod output;
mod overrides;
mod sfo;
mod steam;
mod vita;

pub use assets::AssetError;
pub use card::Card;
pub use output::{OutputDir, OutputError, interrupt, third_party_licenses, write_patch};
pub use overrides::{Movie, OverrideProblem, Overrides};
pub use sfo::SfoError;
pub use steam::{Steam, SteamError};
pub use vita::{Decrypted, License, TITLE_ID, Vita, VitaError};
