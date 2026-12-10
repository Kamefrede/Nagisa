//! The name entry screen's clash lists, read from Steam's name change scene.
//!
//! The Vita warns when the player picks a character's name, from four tables of Japanese names in
//! the eboot. Steam's scene 9034 runs the same check with romanized names: for each character it
//! compares the surname (`strS[0]`) and the given name (`strS[1]`) with `strcmp`, then tests the
//! results. Major characters' blocks test `intA[0]` and `intA[1]`, minor characters' test
//! `intA[10]` and `intA[11]`, and the closing checks against the protagonist's own default names
//! test `intA[20]` and `intA[21]`.
//!
//! The repo holds no Steam text, so the builder reads the names from the player's `Seen.txt`.

use reallive::Seen;

/// The scene that changes the protagonist's name.
const NAME_SCENE: u16 = 9034;

/// `strcmp(strS[<var>], "<name>")`: the command header, then `($ 0x12 [$ 0xff <i32 var>] "`.
const COMPARE: &[u8] = b"#\x01\x0a\x04\x00\x02\x00\x00($\x12[$\xff";
const SURNAME_VARIABLE: u32 = 0;
const GIVEN_VARIABLE: u32 = 1;
/// `intA[10] ==` and `intA[20] ==`: the tests that mark a minor character's block and a default
/// name's block.
const MINOR_MARK: &[u8] = b"$\x00[$\xff\x0a\x00\x00\x00]\\(";
const DEFAULT_MARK: &[u8] = b"$\x00[$\xff\x14\x00\x00\x00]\\(";

/// One character's names, as Shift-JIS bytes. A name the check ignores is a run of `□`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clash {
    pub surname: Vec<u8>,
    pub given: Vec<u8>,
}

/// The characters whose names the name entry screen warns about.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Clashes {
    pub major: Vec<Clash>,
    pub minor: Vec<Clash>,
}

#[derive(Debug, thiserror::Error)]
pub enum ClashError {
    #[error("Seen.txt: {0}")]
    Seen(#[from] reallive::Error),
    #[error("Seen.txt has no scene {NAME_SCENE}")]
    NoScene,
    #[error(
        "scene {NAME_SCENE}: the name comparison at {0:#x} is not a surname and given name pair"
    )]
    Malformed(usize),
}

/// Reads the clash lists from Steam's scene 9034.
///
/// # Errors
///
/// Fails when the scene is missing or its comparisons are not in surname and given name pairs.
pub fn clashes(seen: &Seen) -> Result<Clashes, ClashError> {
    let scene = seen.scene(NAME_SCENE)?.ok_or(ClashError::NoScene)?;
    let code = &scene.bytecode;
    let compares = compares(code);
    let mut out = Clashes::default();
    for (index, pair) in compares.chunks(2).enumerate() {
        let [(at, surname_var, surname), (_, given_var, given)] = pair else {
            return Err(ClashError::Malformed(compares[index * 2].0));
        };
        if (*surname_var, *given_var) != (SURNAME_VARIABLE, GIVEN_VARIABLE) {
            return Err(ClashError::Malformed(*at));
        }
        let block_end = compares
            .get(index * 2 + 2)
            .map_or(code.len(), |next| next.0);
        let block = &code[*at..block_end];
        if contains(block, DEFAULT_MARK) {
            continue;
        }
        let clash = Clash {
            surname: surname.to_vec(),
            given: given.to_vec(),
        };
        if contains(block, MINOR_MARK) {
            out.minor.push(clash);
        } else {
            out.major.push(clash);
        }
    }
    Ok(out)
}

/// Every `strcmp(strS[var], "name")` in the code: its offset, `var` and the name's bytes.
fn compares(code: &[u8]) -> Vec<(usize, u32, &[u8])> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(found) = find(&code[from..], COMPARE) {
        let at = from + found;
        from = at + COMPARE.len();
        let Some(rest) = code.get(from..) else { break };
        let Some((var, rest)) = rest.split_first_chunk::<4>() else {
            break;
        };
        let Some(name) = rest.strip_prefix(b"]\"") else {
            continue;
        };
        let Some(end) = name.iter().position(|&byte| byte == b'"') else {
            break;
        };
        out.push((at, u32::from_le_bytes(*var), &name[..end]));
    }
    out
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    find(haystack, needle).is_some()
}
