//! `#[file(blocks)]`: a list that the file doesn't have yet is written as `[[name]]` blocks.

use beals_config::{
    ConfigFile, Field, FileType, Labels, Layout, Presence, Shape, TableShape, Value, patch,
};

#[derive(Clone, Debug, Default, PartialEq, FileType)]
struct Settings {
    enabled: bool,
    #[file(rename = "shortcut", blocks)]
    shortcuts: Vec<Shortcut>,
    general: General,
    #[file(blocks)]
    extra: Option<Vec<Label>>,
    overlay: Overlay,
}

impl ConfigFile for Settings {}

#[derive(Clone, Debug, Default, PartialEq, FileType)]
struct General {
    delay: u8,
}

#[derive(Clone, Debug, Default, PartialEq, FileType)]
struct Overlay {
    size: u8,
    #[file(blocks)]
    element: Vec<Shortcut>,
}

#[derive(Clone, Debug, PartialEq, FileType)]
#[file(tag = "action", tag_after = "keys", rename_all = "kebab-case")]
enum Shortcut {
    Switch {
        #[file(required)]
        keys: String,
    },
    ToggleLabel {
        #[file(required)]
        keys: String,
        label: Label,
    },
}

#[derive(Clone, Debug, Default, PartialEq, FileType)]
struct Label {
    name: String,
}

fn switch(keys: &str) -> Shortcut {
    Shortcut::Switch { keys: keys.into() }
}

fn block(name: &str, keys: &str) -> String {
    format!("[[{name}]]\nkeys = \"{keys}\"\naction = \"switch\"\n")
}

/// Changes the settings in `text`, with LF and with CRLF, and checks what is written. `patch` reads
/// it back.
#[track_caller]
fn check(text: &str, change: impl Fn(&mut Settings), expected: &str) {
    for ending in ["\n", "\r\n"] {
        let (text, expected) = (text.replace('\n', ending), expected.replace('\n', ending));
        let mut settings = Settings::read(&text).unwrap().value;
        change(&mut settings);
        let written = settings.patch(&text).unwrap();
        // An empty file says nothing about its line endings.
        let expected = if text.is_empty() {
            expected.replace("\r\n", "\n")
        } else {
            expected
        };
        assert!(
            written == expected,
            "---- got ----\n{written}\n---- expected ----\n{expected}"
        );
        assert_eq!(settings.patch(&written).unwrap(), written);
    }
}

fn add(settings: &mut Settings) {
    settings.shortcuts.push(switch("K"));
}

#[test]
fn an_empty_file_gets_a_block() {
    check("", add, &block("shortcut", "K"));
    let two = format!("{}\n{}", block("shortcut", "K"), block("shortcut", "K"));
    let twice = |s: &mut Settings| {
        add(s);
        add(s);
    };
    check("", twice, &two);
}

#[test]
fn a_header_comment_stays_on_top() {
    for comments in ["# Mine.\n", "# Mine.\n\n# See the docs.\n", "\n# Mine.\n"] {
        check(
            comments,
            add,
            &format!("{comments}\n{}", block("shortcut", "K")),
        );
    }
    check(
        "# Mine.\n\n",
        add,
        &format!("# Mine.\n\n{}", block("shortcut", "K")),
    );
}

#[test]
fn the_first_block_goes_after_the_other_tables() {
    for text in [
        "enabled = true\n",
        "# Mine.\n\n# Why.\nenabled = true # yes\n",
        "# Mine.\n[general]\ndelay = 1\n",
        "# Mine.\n\nenabled = true\n\n[general]\ndelay = 1 # ms\n\n[overlay]\nsize = 3\n",
        "[overlay]\nsize = 3\n\n[general]\ndelay = 1\n# the end\n",
        "[overlay]\nsize = 3\n\n[[overlay.element]]\nkeys = \"E\"\naction = \"switch\"\n",
    ] {
        check(text, add, &format!("{text}\n{}", block("shortcut", "K")));
    }
}

#[test]
fn other_changes_in_the_same_save() {
    let change = |s: &mut Settings| {
        add(s);
        s.enabled = true;
        s.overlay.size = 2;
        s.extra = Some(vec![Label { name: "x".into() }]);
    };
    let added = block("shortcut", "K");
    let extra = "[[extra]]\nname = \"x\"\n";
    let overlay = "[overlay]\nsize = 2\n";
    check(
        "",
        change,
        &format!("enabled = true\n\n{added}\n{extra}\n{overlay}"),
    );
    // What a save adds to a file with only comments goes below them.
    check(
        "# Mine.\n",
        change,
        &format!("# Mine.\n\nenabled = true\n\n{added}\n{extra}\n{overlay}"),
    );
    // Each goes after what the file had.
    let text = "enabled = false\n\n[general]\ndelay = 1\n";
    let expected = format!("enabled = true\n\n[general]\ndelay = 1\n\n{extra}\n{overlay}\n{added}");
    check(text, change, &expected);
}

#[test]
fn a_list_in_a_table_gets_blocks_too() {
    let change = |s: &mut Settings| s.overlay.element.push(switch("E"));
    let element = block("overlay.element", "E");
    check("", change, &element);
    let text = "[overlay]\nsize = 3\n\n[general]\ndelay = 1\n";
    let expected = format!("[overlay]\nsize = 3\n\n{element}\n[general]\ndelay = 1\n");
    check(text, change, &expected);
}

#[test]
fn an_inline_list_stays_inline() {
    let text = "# Mine.\nshortcut = [{ keys = \"A\", action = \"switch\" }]\n";
    let expected = text.replace(" }]", " }, { keys = \"K\", action = \"switch\" }]");
    check(text, add, &expected);
    check(
        "shortcut = []\n",
        add,
        "shortcut = [{ keys = \"K\", action = \"switch\" }]\n",
    );
}

#[test]
fn an_empty_list_is_a_line_where_it_means_something() {
    // `None` and an empty list aren't the same.
    let empty = |s: &mut Settings| s.extra = Some(vec![]);
    check("", empty, "extra = []\n");
    check(
        "[general]\ndelay = 1\n",
        empty,
        "extra = []\n[general]\ndelay = 1\n",
    );
    // For `shortcut` they are.
    check(
        "enabled = true\n",
        |s| s.shortcuts.clear(),
        "enabled = true\n",
    );
}

#[test]
fn the_last_block_can_go() {
    let text = format!("enabled = true\n\n{}", block("shortcut", "K"));
    check(&text, |s| s.shortcuts.clear(), "enabled = true\n");
}

#[test]
fn the_last_block_leaves_an_empty_list_where_it_means_something() {
    let text = "enabled = true\n\n[[extra]]\nname = \"x\"\n";
    check(
        text,
        |s| s.extra = Some(vec![]),
        "enabled = true\nextra = []\n",
    );
}

/// The hand-written shape, with the values given as they are.
#[test]
fn a_hand_written_field_can_say_it_too() {
    let shape = |layout| {
        let table = TableShape {
            fields: vec![Field {
                name: "shortcut",
                doc: String::new(),
                shape: Vec::<Shortcut>::shape(),
                presence: Presence::Default(Value::List(vec![])),
                labels: Labels::default(),
                layout,
            }],
            ..TableShape::default()
        };
        Shape::Table(table)
    };
    let list = |items: &[Shortcut]| {
        let items = items.iter().map(FileType::to_value).collect();
        Value::Table(vec![("shortcut".into(), Value::List(items))])
    };
    let write = |layout| patch("", &list(&[]), &list(&[switch("K")]), &shape(layout)).unwrap();
    assert_eq!(write(Layout::Blocks), block("shortcut", "K"));
    assert_eq!(
        write(Layout::Auto),
        "shortcut = [{ keys = \"K\", action = \"switch\" }]\n"
    );
}
