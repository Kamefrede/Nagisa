//! `Gameexe.ini`: the speaker name table.

use encoding_rs::SHIFT_JIS;

const NAMAE: &str = "#NAMAE";

/// The `#NAMAE = "JP" = "EN" = (...)` pairs of `Gameexe.ini`, in file order. The Japanese name is
/// the speaker tag a line carries and the English one is what the game shows.
#[must_use]
pub fn names(gameexe: &[u8]) -> Vec<(String, String)> {
    let text = SHIFT_JIS.decode_without_bom_handling(gameexe).0;
    text.lines()
        .filter_map(|line| line.trim_start().strip_prefix(NAMAE))
        .filter_map(|rest| {
            let mut quoted = rest.split('"').skip(1).step_by(2);
            Some((quoted.next()?.to_owned(), quoted.next()?.to_owned()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_name_pairs() {
        let ini = SHIFT_JIS
            .encode("#WINDOW.000 = 1\r\n#NAMAE = \"朋也\" = \"Tomoya\" = (0, -1, -1)\r\n")
            .0;
        assert_eq!(names(&ini), [("朋也".to_owned(), "Tomoya".to_owned())]);
    }
}
