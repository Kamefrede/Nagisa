//! The Vita game licence, `sce_sys/package/work.bin` or a `NoNpDrm` `.rif`: a 512-byte
//! `SceNpDrmLicense` whose klicensee unlocks both the PFS layer and the eboot.
//!
//! Only `NoNpDrm`'s fake licences hold the klicensee in plain text. A licence from the store is
//! wrapped with keys of the console that bought it, so a PC can't use it.

/// The length of a licence file.
pub const LICENSE_LEN: usize = 512;
/// pkgj 0.47 to 0.56 wrote the licence followed by 512 leftover bytes of its zRIF decoder
/// (fixed by pkgj commit c313f60, "Save rif as proper size").
const OLD_PKGJ_LICENSE_LEN: usize = 2 * LICENSE_LEN;
const ACCOUNT_ID_OFFSET: usize = 0x08;
const CONTENT_ID_OFFSET: usize = 0x10;
const CONTENT_ID_LEN: usize = 0x30;
/// A content ID reads `JP0548-PCSG00415_00-…`: the title ID follows the publisher's six
/// characters and a dash.
const TITLE_ID_OFFSET: usize = CONTENT_ID_OFFSET + 7;
const TITLE_ID: &[u8] = b"PCSG00415";
const KLICENSEE_OFFSET: usize = 0x50;
/// The account ID `NoNpDrm` writes into the licences it makes (`FAKE_AID` in `NoNpDrm`'s `main.c`).
const FAKE_ACCOUNT_ID: u64 = 0x0123_4567_89AB_CDEF;

#[derive(Debug, thiserror::Error)]
pub enum LicenseError {
    #[error(
        "the license is {0} bytes, but a .rif or work.bin is {LICENSE_LEN} bytes, or \
         {OLD_PKGJ_LICENSE_LEN} from pkgj 0.56 or older"
    )]
    Length(usize),
    #[error(
        "the license is for another game, {0}; use the license NoNpDrm writes to \
         ux0:nonpdrm/license/app/PCSG00415/"
    )]
    WrongGame(String),
    #[error(
        "the license is bound to one console; use the fake license NoNpDrm writes to \
         ux0:nonpdrm/license/app/PCSG00415/"
    )]
    NotFake,
}

/// The klicensee of a `NoNpDrm` fake licence of `PCSG00415`.
///
/// # Errors
///
/// When `license` isn't a licence file, is for another game, or is bound to one console.
pub fn klicensee(license: &[u8]) -> Result<[u8; 16], LicenseError> {
    let license = match license.len() {
        LICENSE_LEN | OLD_PKGJ_LICENSE_LEN => &license[..LICENSE_LEN],
        len => return Err(LicenseError::Length(len)),
    };
    if &license[TITLE_ID_OFFSET..TITLE_ID_OFFSET + TITLE_ID.len()] != TITLE_ID {
        let content_id = &license[CONTENT_ID_OFFSET..CONTENT_ID_OFFSET + CONTENT_ID_LEN];
        let content_id = String::from_utf8_lossy(content_id);
        return Err(LicenseError::WrongGame(
            content_id.trim_end_matches('\0').to_owned(),
        ));
    }
    let mut account_id = [0; 8];
    account_id.copy_from_slice(&license[ACCOUNT_ID_OFFSET..ACCOUNT_ID_OFFSET + 8]);
    if u64::from_le_bytes(account_id) != FAKE_ACCOUNT_ID {
        return Err(LicenseError::NotFake);
    }
    let mut klicensee = [0; 16];
    klicensee.copy_from_slice(&license[KLICENSEE_OFFSET..KLICENSEE_OFFSET + 16]);
    Ok(klicensee)
}

#[cfg(test)]
mod tests {
    use super::{LicenseError, klicensee};

    fn fake_license() -> Vec<u8> {
        let mut license = vec![0; 512];
        license[0x10..0x24].copy_from_slice(b"JP0000-PCSG00415_00-");
        license[8..16].copy_from_slice(&0x0123_4567_89AB_CDEF_u64.to_le_bytes());
        license[0x50..0x60].copy_from_slice(&[7; 16]);
        license
    }

    #[test]
    fn rejects_the_license_of_another_game() {
        let mut other = fake_license();
        other[0x10..0x24].copy_from_slice(b"JP0000-PCSE00000_00-");
        assert!(matches!(
            klicensee(&other),
            Err(LicenseError::WrongGame(id)) if id == "JP0000-PCSE00000_00-"
        ));
    }

    #[test]
    fn reads_the_license_in_front_of_old_pkgj_padding() {
        let mut old_pkgj = fake_license();
        old_pkgj.extend_from_slice(&[0x5a; 512]);
        assert_eq!(klicensee(&old_pkgj).unwrap(), [7; 16]);

        let mut padded_other = fake_license();
        padded_other[0x10..0x24].copy_from_slice(b"JP0000-PCSE00000_00-");
        padded_other.extend_from_slice(&[0; 512]);
        assert!(matches!(
            klicensee(&padded_other),
            Err(LicenseError::WrongGame(_))
        ));
        assert!(matches!(
            klicensee(&[0; 768]),
            Err(LicenseError::Length(768))
        ));
    }

    #[test]
    fn reads_the_klicensee_of_a_fake_license_only() {
        assert_eq!(klicensee(&fake_license()).unwrap(), [7; 16]);

        let mut bound = fake_license();
        bound[8..16].fill(0x11);
        assert!(matches!(klicensee(&bound), Err(LicenseError::NotFake)));
        assert!(matches!(
            klicensee(&fake_license()[..100]),
            Err(LicenseError::Length(100))
        ));
    }
}
