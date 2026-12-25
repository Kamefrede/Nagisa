//! Loading the folder a translator fills.

use std::fs;
use std::path::Path;

use translation::{FillError, Filled, StoryLine, Translation};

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

const SCRIPT: u32 = 0xA;

/// Loads `folder`, fills it with what its `Seen.txt` says, and loads it as the next run does.
fn fill(folder: &Path, seen: &[(u32, Option<&str>)]) -> (Filled, Translation) {
    let story: Vec<StoryLine> = seen
        .iter()
        .map(|&(message, text)| StoryLine {
            id: (SCRIPT, message),
            text: text.map(str::to_owned),
        })
        .collect();
    let filled = Translation::load(folder).unwrap().fill(&story).unwrap();
    (filled, Translation::load(folder).unwrap())
}

const fn written(written: usize) -> Filled {
    Filled {
        written,
        left_out: 0,
    }
}

#[test]
fn a_filled_line_follows_seen_txt_until_the_translator_edits_it() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("filled");
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join("translation.json");
    let start = r#"{"language": "Test", "lines": {"000000a:4": "Mía."}}"#;
    fs::write(&path, start).unwrap();
    let lines = |translation: &Translation| {
        let ours = translation.lines.iter();
        ours.filter(|((script, _), _)| *script == SCRIPT)
            .map(|(&(_, message), text)| (message, text.clone()))
            .collect::<Vec<_>>()
    };

    // The option 3 comes before the message 2 in the story.
    let seen = [
        (1, Some(r"¡Hola, ＊Ｂ!\f \D2;Té\D;.")),
        (3, Some("Sí")),
        (2, Some("Adiós.")),
        (4, None),
    ];
    assert_eq!(fill(&folder, &seen).0, Filled::default());
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        start,
        "nothing is written without a Seen.txt"
    );

    fs::write(folder.join("Seen.txt"), "").unwrap();
    let (filled, translation) = fill(&folder, &seen);
    assert_eq!(filled, written(3));
    assert_eq!(translation.problems, []);
    assert_eq!(lines(&translation), [(4, "Mía.".to_owned())]);
    let json = fs::read_to_string(&path).unwrap();
    let term = ["{term", ":3}Té{/term}"].concat();
    assert!(
        json.starts_with(&format!(
            "{{\n  \"language\": \"Test\",\n  \"lines\": {{\n    \
             \"000000a:1\": \"¡Hola, {{given_name}}!{{click}} {term}.\",\n    \
             \"000000a:3\": \"Sí\",\n    \"000000a:2\": \"Adiós.\",\n    \
             \"000000a:4\": \"Mía.\"\n  }},\n  \"generated\": {{\n    \"000000a:1\": \""
        )),
        "{json}"
    );
    assert_eq!(fill(&folder, &seen).0, written(0));
    assert_eq!(fs::read_to_string(&path).unwrap(), json);

    // The translator edits one line and blanks another, and then gets a new Seen.txt.
    fs::write(&path, json.replace("Té", "Un té").replace("Adiós.", " ")).unwrap();
    let seen = [
        (1, Some(r"¡Buenas, ＊Ｂ!\f \D2;Té\D;.")),
        (3, Some("Claro")),
        (2, Some("Adiós.")),
        (4, None),
    ];
    let (filled, translation) = fill(&folder, &seen);
    assert_eq!(filled, written(2));
    let edited = r"¡Hola, ＊Ｂ!\f \D2;Un té\D;.".to_owned();
    assert_eq!(
        lines(&translation),
        [(1, edited.clone()), (4, "Mía.".to_owned())]
    );
    let json = fs::read_to_string(&path).unwrap();
    assert!(json.contains("\"000000a:3\": \"Claro\",\n    \"000000a:2\": \"Adiós.\""));

    // Without its Seen.txt, the file has the whole translation.
    fs::remove_file(folder.join("Seen.txt")).unwrap();
    assert_eq!(
        lines(&Translation::load(&folder).unwrap()),
        [
            (1, edited),
            (2, "Adiós.".to_owned()),
            (3, "Claro".to_owned()),
            (4, "Mía.".to_owned()),
        ]
    );
}

#[test]
fn a_mistake_in_an_edited_line_is_told_and_the_line_stays() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("mistaken");
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("Seen.txt"), "").unwrap();
    let seen = [(1, Some("Hola.")), (2, Some(r"\D2;Té\D;."))];
    fill(&folder, &seen);
    let path = folder.join("translation.json");
    let json = fs::read_to_string(&path).unwrap();
    let edited = json.replace("Hola.", "{shout}Hola.").replace(":3}", ":96}");
    fs::write(&path, &edited).unwrap();
    let (filled, translation) = fill(&folder, &seen);
    assert_eq!(filled, written(0));
    assert_eq!(fs::read_to_string(&path).unwrap(), edited);
    let problems: Vec<String> = translation
        .problems
        .iter()
        .map(ToString::to_string)
        .collect();
    let term = ["{term", ":96}Té{/term}."].concat();
    assert_eq!(
        problems,
        [
            "lines.000000a:1: \"{shout}Hola.\" has {shout}, which is no token this entry takes."
                .to_owned(),
            format!(
                "lines.000000a:2: \"{term}\" names glossary entry 96. The entries go from 1 to 95."
            ),
        ]
    );
}

#[test]
fn a_file_that_cannot_be_replaced_stays_as_it_is() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("blocked");
    let _ = fs::remove_dir_all(&folder);
    // A folder in the place of the new file, which is written there before it is renamed.
    fs::create_dir_all(folder.join("._translation.json")).unwrap();
    fs::write(folder.join("Seen.txt"), "").unwrap();
    let path = folder.join("translation.json");
    fs::write(&path, r#"{"language": "Test"}"#).unwrap();
    let story = [StoryLine {
        id: (SCRIPT, 1),
        text: Some("Hola.".to_owned()),
    }];
    let filled = Translation::load(&folder).unwrap().fill(&story);
    assert!(matches!(filled, Err(FillError::Write { .. })), "{filled:?}");
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        r#"{"language": "Test"}"#
    );
}
