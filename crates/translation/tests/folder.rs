//! Loading the folder a translator fills.

use std::fs;
use std::path::Path;

use translation::Translation;

#[test]
fn the_folder_may_hold_either_file_or_none() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("translation");
    let _ = fs::remove_dir_all(&folder);
    let absent = Translation::load(&folder).unwrap();
    assert_eq!((absent.language.as_str(), absent.seen), ("English", None));

    fs::create_dir_all(&folder).unwrap();
    let seen = folder.join("Seen.txt");
    fs::write(&seen, "").unwrap();
    let english = Translation::load(&folder).unwrap();
    assert_eq!(english.language, "English");
    assert_eq!(english.seen, Some(seen));
    assert_eq!(english.untranslated, [""; 0]);

    fs::write(
        folder.join("translation.json"),
        r#"{"language": "Test", "system": {"yes": "Oui"}}"#,
    )
    .unwrap();
    let both = Translation::load(&folder).unwrap();
    assert_eq!(both.language, "Test");
    assert_eq!(both.system.get("yes").unwrap(), "Oui");
    assert!(both.untranslated.contains(&"speakers.Nagisa".to_owned()));
    assert!(both.untranslated.contains(&"system.no".to_owned()));
    for entry in [
        "save_labels.prologue",
        "glossary.1.term",
        "system.name_girl",
    ] {
        assert!(
            !both.untranslated.contains(&entry.to_owned()),
            "the translated Seen.txt has {entry}"
        );
    }
}
