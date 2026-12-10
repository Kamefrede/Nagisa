//! Flow tests against the player's Steam release. They run only when `CLANNADVITA_STEAM_DIR`
//! points at the Steam `CLANNAD` folder; game data never enters the repo.

use std::path::PathBuf;

fn steam() -> Option<PathBuf> {
    let Some(dir) = std::env::var_os("CLANNADVITA_STEAM_DIR") else {
        eprintln!("skipped: set CLANNADVITA_STEAM_DIR to run this test");
        return None;
    };
    Some(dir.into())
}

/// Every card's name comes from Steam's own English, and it is the name the staff roll credits
/// for that character.
#[test]
fn names_every_card_as_the_staff_roll_credits_the_character() {
    let Some(steam) = steam() else {
        return;
    };
    let names = opening::names(&steam).unwrap();
    assert_eq!(names.len(), opening::kanji().len());
    let credits = include_str!("../../ending/src/credits.txt");
    for name in &names {
        let credited = credits.lines().any(|line| {
            line.split('|')
                .next()
                .is_some_and(|role| role.trim() == name)
        });
        assert!(credited, "{name} isn't a cast role in credits.txt");
    }
}
