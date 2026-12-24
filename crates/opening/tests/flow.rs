//! Flow tests against the player's Steam release. They run only when `CLANNADVITA_STEAM_DIR`
//! points at the Steam `CLANNAD` folder; game data never enters the repo.

use std::path::PathBuf;

use translation::Translation;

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
    let translation = Translation::english().unwrap();
    let names = opening::names(&steam, &translation.opening_cards).unwrap();
    assert_eq!(names.len(), opening::kanji().len());
    let credits = include_str!("../../ending/src/credits.txt");
    let texts = &translation.credits;
    let roles: Vec<&str> = credits
        .lines()
        .filter_map(|line| line.strip_prefix('{')?.split_once("} |"))
        .map(|(id, _)| texts.get(id).unwrap())
        .collect();
    for name in &names {
        let credited = roles.contains(&name.as_str());
        assert!(credited, "{name} isn't a cast role in credits.txt");
    }

    let own = r#"{"language": "Test", "opening_cards": {"fuko_ibuki": "Fúko"}}"#;
    let own = Translation::parse(own).unwrap().opening_cards;
    let mut expected = names;
    expected[3] = "Fúko".to_owned();
    assert_eq!(opening::names(&steam, &own).unwrap(), expected);
}
