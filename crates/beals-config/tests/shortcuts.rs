//! A settings file shaped like a real app's: five sections, `[[shortcut]]` with raw entries and a
//! dotted `rule.cel`, `[[label]]`, `[[overlay.element]]` and a `Sides` value, with CRLF line endings.
//! Saved leniently, around the parts that can't be read.

mod common;

use std::collections::BTreeMap;

use beals_config::{ConfigFile, Entry, Mode, PatchError, Saved, Sides};
use common::shortcuts::*;

const FIXTURE: &str = include_str!("fixtures/shortcuts.toml");

// ---- Helpers ----

const LENIENT: Mode = Mode::Lenient { on_problem: None };

/// The fixture, which must still have its CRLF line endings.
fn fixture() -> &'static str {
    assert!(FIXTURE.contains("\r\n") && !FIXTURE.replace("\r\n", "").contains('\n'));
    FIXTURE
}

fn lenient(text: &str) -> Settings {
    match Settings::read_with(text, &LENIENT) {
        Ok(parsed) => parsed.value,
        Err(diagnostics) => panic!("{diagnostics:#?}"),
    }
}

/// Changes the settings in `text` and saves them leniently.
#[track_caller]
fn save(text: &str, change: impl FnOnce(&mut Settings)) -> Saved {
    let mut settings = lenient(text);
    change(&mut settings);
    settings
        .patch_with(text, &LENIENT)
        .unwrap_or_else(|error| panic!("{error:?}"))
}

/// `text` with each first string, which it has only once, replaced by the second one.
#[track_caller]
fn replaced(text: &str, changes: &[(&str, &str)]) -> String {
    let mut text = text.to_owned();
    for (from, to) in changes {
        assert_eq!(text.matches(from).count(), 1, "{from}");
        text = text.replace(from, to);
    }
    text
}

#[track_caller]
fn assert_text(actual: &str, expected: &str) {
    assert!(
        actual == expected,
        "---- got ----\n{actual}\n---- expected ----\n{expected}"
    );
}

fn paths(saved: &Saved) -> Vec<String> {
    saved.untouched.iter().map(ToString::to_string).collect()
}

fn switch(keys: &str, rule: Option<&str>) -> Entry<Shortcut> {
    let rule = rule.map(|text| Rule(BTreeMap::from([("cel".to_owned(), text.to_owned())])));
    Entry::Read(Shortcut::Switch {
        keys: keys.to_owned(),
        rule,
        outside_click: OutsideClick::Close,
    })
}

const UNTOUCHED: [&str; 2] = ["overlay.element[1]", "shortcut[1]"];

const FIRST_SHORTCUT: &str = "# Switch between all windows.\r\n[[shortcut]]\r\nkeys = \"Alt+Esc\"\r\naction = \"switch\"\r\n\r\n";

// ---- Tests ----

#[test]
fn the_fixture_reads_leniently_with_its_problems() {
    let settings = lenient(fixture());
    let Some(elements) = &settings.overlay.elements else {
        panic!("no elements")
    };
    assert!(matches!(
        elements[..],
        [Entry::Read(Element::Icon), Entry::Raw(_), Entry::Read(_)]
    ));
    let [first, Entry::Raw(raw), last] = &settings.shortcuts[..] else {
        panic!("{:#?}", settings.shortcuts)
    };
    assert_eq!(*first, switch("Alt+Esc", None));
    assert!(
        raw.text.starts_with("[[shortcut]]\nkeys = \"Alt+Q\""),
        "{raw:?}"
    );
    assert_eq!(
        *last,
        switch("Alt+`", Some("window.app.key == current.app.key"))
    );
    assert_eq!(
        settings.overlay.card_padding,
        Sides::Each(vec![("left".into(), 8.0), ("top".into(), 4.0)])
    );
    assert_eq!(settings.labels.len(), 2);
}

#[test]
fn edit_an_option_keeps_everything_else() {
    let text = fixture();
    let saved = save(text, |settings| settings.switch.show_delay_ms = 200);
    let expected = replaced(text, &[("show-delay-ms = 100 #", "show-delay-ms = 200 #")]);
    assert_text(&saved.text, &expected);
    let differ = saved
        .text
        .split("\r\n")
        .zip(text.split("\r\n"))
        .filter(|(a, b)| a != b);
    assert_eq!(differ.count(), 1);
    assert_eq!(paths(&saved), UNTOUCHED);
}

#[test]
fn raw_shortcut_survives_reorder_and_delete() {
    let text = fixture();
    let raw_block = "# For a later version.\r\n[[shortcut]]\r\nkeys = \"Alt+Q\"\r\naction = \"launch\"\r\napp = \"notes\"\r\n";
    assert!(text.contains(raw_block));

    // The first good one deleted, the second one edited: the raw one stays as it is, between what
    // was before the list and the edited one.
    let saved = save(text, |settings| {
        settings.shortcuts.remove(0);
        let Entry::Read(Shortcut::Switch { keys, .. }) = &mut settings.shortcuts[1] else {
            panic!("not a switch")
        };
        *keys = "Alt+Shift+`".into();
    });
    let expected = replaced(
        text,
        &[
            (FIRST_SHORTCUT, ""),
            ("keys = \"Alt+`\"", "keys = \"Alt+Shift+`\""),
        ],
    );
    assert_text(&saved.text, &expected);
    assert!(saved.text.contains(&format!(
        "enabled = false\r\n\r\n{raw_block}\r\n[[shortcut]]\r\nkeys = \"Alt+Shift+"
    )));
    assert_eq!(paths(&saved), ["overlay.element[1]", "shortcut[0]"]);

    // The good ones swapped: the raw one stays between them.
    let saved = save(text, |settings| settings.shortcuts.swap(0, 2));
    let (before, rest) = text.split_once(FIRST_SHORTCUT).unwrap();
    let (raw, rest) = rest.split_once("[[shortcut]]\r\nkeys = \"Alt+`\"").unwrap();
    let (last, labels) = rest.split_once("\r\n\r\n").unwrap();
    let expected = format!(
        "{before}[[shortcut]]\r\nkeys = \"Alt+`\"{last}\r\n\r\n{raw}{FIRST_SHORTCUT}{labels}"
    );
    assert_text(&saved.text, &expected);
    assert!(saved.text.contains(raw_block));
    assert_eq!(paths(&saved), UNTOUCHED);
}

#[test]
fn append_label_to_a_file_with_problems() {
    let text = fixture();
    let saved = save(text, |settings| {
        settings.labels.push(Label {
            name: "games".into(),
            id: 3,
        });
    });
    assert!(saved.text.starts_with(text), "{}", saved.text);
    assert_text(
        &saved.text,
        &format!("{text}\r\n[[label]]\r\nname = \"games\"\r\nid = 3\r\n"),
    );
    assert_eq!(paths(&saved), UNTOUCHED);
}

#[test]
fn strict_refuses_the_same_file() {
    let text = fixture();
    let errors = Settings::read(text).unwrap_err();
    let settings = lenient(text);
    assert_eq!(
        settings.patch(text),
        Err(PatchError::Unreadable(errors.clone()))
    );
    let strict = settings.patch_with(text, &Mode::Strict);
    assert_eq!(strict, Err(PatchError::Unreadable(errors)));
}

#[test]
fn unchanged_settings_give_the_text_back() {
    let text = fixture();
    let saved = save(text, |_| ());
    assert_eq!(saved.text, text);
    assert_eq!(paths(&saved), UNTOUCHED);
}

#[test]
fn a_rule_has_exactly_one_entry() {
    let shortcut = "[[shortcut]]\nkeys = \"Alt+Q\"\naction = \"switch\"\n";
    for rule in ["rule = {}\n", "rule.cel = \"a\"\nrule.js = \"b\"\n"] {
        let errors = Settings::read(&format!("{shortcut}{rule}")).unwrap_err();
        let [error] = &errors[..] else {
            panic!("{errors:#?}")
        };
        assert_eq!(error.path.to_string(), "shortcut[0].rule");
        assert_eq!(error.message, "must have exactly one entry");
    }
    let settings = Settings::read(&format!("{shortcut}rule.cel = \"a\"\n")).unwrap();
    assert_eq!(settings.value.shortcuts, [switch("Alt+Q", Some("a"))]);
}

#[test]
fn a_new_rule_is_a_dotted_key() {
    let text = fixture();
    let saved = save(text, |settings| {
        settings.shortcuts[0] = switch("Alt+Esc", Some("true"));
        settings
            .shortcuts
            .push(switch("Alt+W", Some("window.app.key == \"notes\"")));
    });
    let expected = replaced(
        text,
        &[
            // After `keys`, the nearest earlier field: a variant's fields start with its tag.
            ("\"Alt+Esc\"\r\n", "\"Alt+Esc\"\r\nrule.cel = \"true\"\r\n"),
            (
                "# same app\r\n",
                "# same app\r\n\r\n[[shortcut]]\r\nkeys = \"Alt+W\"\r\naction = \"switch\"\r\nrule.cel = 'window.app.key == \"notes\"'\r\n",
            ),
        ],
    );
    assert_text(&saved.text, &expected);
}

#[test]
fn a_raw_item_is_replaced_not_edited() {
    // Raw for its unknown key, though it's a switch like the one that replaces it.
    let telemetry = "[telemetry]\nenabled = false\n\n";
    let text =
        format!("{telemetry}[[shortcut]]\nkeys = \"Alt+Q\"\naction = \"switch\"\ncolour = 1\n");
    let saved = save(&text, |settings| {
        settings.shortcuts[0] = switch("Alt+W", None);
    });
    let expected = format!("{telemetry}[[shortcut]]\nkeys = \"Alt+W\"\naction = \"switch\"\n");
    assert_text(&saved.text, &expected);
    assert_eq!(paths(&saved), [""; 0]);
}
