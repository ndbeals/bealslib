//! `edit_variants` and `match_by`: an item whose variant changes is edited where it is.

mod common;

use beals_config::{ConfigFile, FileType, Mode, Shape, Value, VariantMatch, patch};
use common::shortcuts::Rule;

/// Items are told apart by their keys.
#[derive(Clone, Debug, Default, PartialEq, FileType)]
struct Keyed {
    #[file(rename = "shortcut", match_by = "keys")]
    shortcuts: Vec<Shortcut>,
}

/// Items are only told apart by where they are.
#[derive(Clone, Debug, Default, PartialEq, FileType)]
struct Placed {
    #[file(rename = "shortcut", edit_variants)]
    shortcuts: Vec<Shortcut>,
}

/// Without the option.
#[derive(Clone, Debug, Default, PartialEq, FileType)]
struct Plain {
    #[file(rename = "shortcut")]
    shortcuts: Vec<Shortcut>,
}

impl ConfigFile for Keyed {}
impl ConfigFile for Placed {}
impl ConfigFile for Plain {}

/// A keyboard shortcut.
#[derive(Clone, Debug, PartialEq, FileType)]
#[file(tag = "action", tag_after = "keys", rename_all = "kebab-case")]
enum Shortcut {
    /// Shows the list.
    Switch {
        #[file(required)]
        keys: String,
        rule: Option<Rule>,
        #[file(rename = "outside-click")]
        outside_click: bool,
        #[file(default = 5)]
        delay: u8,
    },
    /// Turns a label on or off.
    ToggleLabel {
        #[file(required)]
        keys: String,
        #[file(required)]
        label: String,
        #[file(default = 9)]
        delay: u8,
    },
    /// Holds a list under a name that is a flag elsewhere.
    Run {
        #[file(required)]
        keys: String,
        #[file(rename = "outside-click")]
        outside_click: Vec<String>,
    },
}

fn switch(keys: &str) -> Shortcut {
    Shortcut::Switch {
        keys: keys.into(),
        rule: None,
        outside_click: false,
        delay: 5,
    }
}

fn toggle(keys: &str, label: &str) -> Shortcut {
    Shortcut::ToggleLabel {
        keys: keys.into(),
        label: label.into(),
        delay: 9,
    }
}

const FILE: &str = "# Mine.

# The first one.
[[shortcut]]
# Why these.
keys = \"Alt+A\" # end of keys
action = \"switch\" # end of tag
outside-click = true # end of flag

# The middle one.
[[shortcut]]
action   = 'switch' # end of tag
# Above keys.
keys = \"Alt+B\" # end of keys
rule.cel = \"true\"

# The last one.
[[shortcut]]
keys = \"Alt+C\" # end of keys
action = \"switch\" # end of tag
";

#[track_caller]
fn check_as<T: ConfigFile>(
    text: &str,
    list: &[Shortcut],
    to: impl Fn(Vec<Shortcut>) -> T,
    expected: &str,
) {
    for crlf in [false, true] {
        let ending = |text: &str| match crlf {
            true => text.replace('\n', "\r\n"),
            false => text.to_owned(),
        };
        let value = to(list.to_vec());
        let written = value.patch(&ending(text)).unwrap();
        assert!(
            written == ending(expected),
            "---- got ----\n{written}\n---- expected ----\n{expected}"
        );
        assert!(T::read(&written).unwrap().value == value);
    }
}

/// Saves `list` over `text`, both ways of matching, with LF and with CRLF.
#[track_caller]
fn check(text: &str, list: &[Shortcut], expected: &str) {
    check_as(text, list, |shortcuts| Placed { shortcuts }, expected);
    check_as(text, list, |shortcuts| Keyed { shortcuts }, expected);
}

/// What `FILE` holds.
fn shortcuts() -> Vec<Shortcut> {
    Plain::read(FILE).unwrap().value.shortcuts
}

const FIRST: &str = "action = \"switch\" # end of tag\noutside-click = true # end of flag\n";
const MIDDLE: (&str, &str) = ("action   = 'switch'", "\nrule.cel = \"true\"\n");
const LAST: &str = "keys = \"Alt+C\" # end of keys\naction = \"switch\" # end of tag\n";

fn first_changed(text: &str) -> String {
    text.replacen(
        FIRST,
        "action = \"toggle-label\" # end of tag\nlabel = \"a\"\n",
        1,
    )
}

fn middle_changed(text: &str) -> String {
    // A new key goes after the nearest one before it in the shape: the tag, wherever that is.
    text.replacen(MIDDLE.0, "action   = 'toggle-label'", 1)
        .replacen("# Above keys.", "label = \"b\"\n# Above keys.", 1)
        .replacen(MIDDLE.1, "\n", 1)
}

fn last_changed(text: &str) -> String {
    let changed = LAST.replace(
        "\"switch\" # end of tag\n",
        "\"toggle-label\" # end of tag\nlabel = \"c\"\n",
    );
    text.replacen(LAST, &changed, 1)
}

#[test]
fn a_changed_variant_keeps_its_block() {
    let [a, b, c] = ["a", "b", "c"].map(|l| toggle(&format!("Alt+{}", l.to_uppercase()), l));
    let old = shortcuts();
    check(
        FILE,
        &[a.clone(), old[1].clone(), old[2].clone()],
        &first_changed(FILE),
    );
    check(
        FILE,
        &[old[0].clone(), b.clone(), old[2].clone()],
        &middle_changed(FILE),
    );
    check(
        FILE,
        &[old[0].clone(), old[1].clone(), c.clone()],
        &last_changed(FILE),
    );
    // All at once can only be told by the keys.
    let all = last_changed(&middle_changed(&first_changed(FILE)));
    check_as(FILE, &[a, b, c], |shortcuts| Keyed { shortcuts }, &all);
}

#[test]
fn a_field_that_both_have_is_edited() {
    let old = shortcuts();
    let changed = Shortcut::ToggleLabel {
        keys: "Alt+C".into(),
        label: "c".into(),
        // The other variant's default: here it must be written.
        delay: 5,
    };
    let expected = last_changed(FILE).replace("label = \"c\"\n", "label = \"c\"\ndelay = 5\n");
    check(FILE, &[old[0].clone(), old[1].clone(), changed], &expected);
    // And back.
    let read = Plain::read(&expected).unwrap().value.shortcuts;
    check(
        &expected,
        &[
            read[0].clone(),
            read[1].clone(),
            Shortcut::Switch {
                keys: "Alt+C".into(),
                rule: None,
                outside_click: false,
                delay: 5,
            },
        ],
        &FILE.replacen(LAST, &format!("{LAST}delay = 5\n"), 1),
    );
}

#[test]
fn the_variant_and_the_keys_can_change_together() {
    let old = shortcuts();
    let changed = toggle("Alt+X", "b");
    let expected = middle_changed(FILE).replace("Alt+B", "Alt+X");
    check(FILE, &[old[0].clone(), changed, old[2].clone()], &expected);
}

#[test]
fn a_change_beside_an_added_item() {
    let old = shortcuts();
    let list = [
        old[0].clone(),
        toggle("Alt+B", "b"),
        switch("Alt+N"),
        old[2].clone(),
    ];
    let added = "[[shortcut]]\nkeys = \"Alt+N\"\naction = \"switch\"\n\n# The last one.";
    let expected = middle_changed(FILE).replace("# The last one.", added);
    check_as(FILE, &list, |shortcuts| Keyed { shortcuts }, &expected);
}

#[test]
fn a_change_beside_a_deleted_item() {
    let old = shortcuts();
    let list = [toggle("Alt+B", "b"), old[2].clone()];
    let first =
        &FILE[FILE.find("# The first one.").unwrap()..FILE.find("# The middle one.").unwrap()];
    let expected = middle_changed(FILE).replace(first, "");
    check_as(FILE, &list, |shortcuts| Keyed { shortcuts }, &expected);
    // By place alone, one of two old ones can't be picked: nothing is guessed.
    let value = Placed {
        shortcuts: list.to_vec(),
    };
    let written = value.patch(FILE).unwrap();
    assert!(
        !written.contains("The first one") && !written.contains("The middle one"),
        "{written}"
    );
    assert_eq!(Placed::read(&written).unwrap().value, value);
}

#[test]
fn a_moved_item_can_change_its_variant() {
    let old = shortcuts();
    let list = [toggle("Alt+C", "c"), old[0].clone(), old[1].clone()];
    let value = Keyed {
        shortcuts: list.to_vec(),
    };
    let written = value.patch(FILE).unwrap();
    assert!(
        written.contains("# The last one.\n[[shortcut]]\nkeys = \"Alt+C\" # end of keys\naction = \"toggle-label\" # end of tag\n"),
        "{written}"
    );
    assert!(
        written.find("The last one") < written.find("The first one"),
        "{written}"
    );
}

/// Two items with the same keys can't be told apart by them.
#[test]
fn keys_that_repeat_match_nothing() {
    let text = "# one\n[[shortcut]]\nkeys = \"K\"\naction = \"switch\"\n\n# two\n[[shortcut]]\nkeys = \"K\"\naction = \"toggle-label\"\nlabel = \"x\"\n";
    let value = Keyed {
        shortcuts: vec![toggle("K", "new"), toggle("K", "x")],
    };
    // The second is unchanged, so the first is the only one left.
    let expected = text.replacen("\"switch\"\n", "\"toggle-label\"\nlabel = \"new\"\n", 1);
    assert_eq!(value.patch(text).unwrap(), expected);
    let value = Keyed {
        shortcuts: vec![toggle("K", "p"), switch("K"), switch("K")],
    };
    let written = value.patch(text).unwrap();
    assert_eq!(Keyed::read(&written).unwrap().value, value);
}

/// A field with the same name and another shape, and a block that can't be edited into the new item.
#[test]
fn what_cannot_be_edited_in_place_is_written_again() {
    let old = shortcuts();
    let run = |args: &[&str]| Shortcut::Run {
        keys: "Alt+A".into(),
        outside_click: args.iter().map(|&a| a.into()).collect(),
    };
    let expected = FILE
        .replacen("action = \"switch\"", "action = \"run\"", 1)
        .replacen("outside-click = true", "outside-click = [\"x\"]", 1);
    check(
        FILE,
        &[run(&["x"]), old[1].clone(), old[2].clone()],
        &expected,
    );
    // `label` is unknown to a `switch`, which only warns, so nothing says what to do with it.
    let text = "# mine\n[[shortcut]]\nkeys = \"K\"\naction = \"switch\"\nlabel = 5\n";
    let value = Placed {
        shortcuts: vec![toggle("K", "l")],
    };
    let again = "\n[[shortcut]]\nkeys = \"K\"\naction = \"toggle-label\"\nlabel = \"l\"\n";
    assert_eq!(value.patch(text).unwrap(), again);
}

/// The flag can't be read, so its text is kept as it is: it can't become a list.
#[test]
fn an_item_with_an_unreadable_part_is_written_again() {
    let lenient = Mode::Lenient { on_problem: None };
    let text =
        "# mine\n[[shortcut]]\nkeys = \"K\"\naction = \"switch\"\noutside-click = \"maybe\"\n";
    let read = Keyed::read_with(text, &lenient).unwrap().value;
    assert_eq!(read.shortcuts, [switch("K")]);
    let run = Shortcut::Run {
        keys: "K".into(),
        outside_click: vec!["x".into()],
    };
    let shortcuts = vec![run];
    let saved = Keyed { shortcuts }.patch_with(text, &lenient).unwrap();
    let again = "\n[[shortcut]]\nkeys = \"K\"\naction = \"run\"\noutside-click = [\"x\"]\n";
    assert_eq!(saved.text, again);
}

#[test]
fn an_inline_list_is_edited_too() {
    let text = "shortcut = [\n  # one\n  { keys = \"K\", action = \"switch\", outside-click = true }, # end\n  { keys = \"L\", action = \"switch\" },\n]\n";
    let expected = text.replacen(
        "action = \"switch\", outside-click = true",
        "action = \"toggle-label\", label = \"k\"",
        1,
    );
    check(text, &[toggle("K", "k"), switch("L")], &expected);
}

/// Every list of up to three of these, from every other: whatever is matched, the result holds the new
/// list (`patch` reads it back) and there's always a way to write it.
#[test]
fn any_list_can_become_any_other() {
    let rule = Rule([("cel".to_owned(), "true".to_owned())].into());
    let kinds = [
        switch("K"),
        toggle("K", "l"),
        Shortcut::Switch {
            keys: "L".into(),
            rule: Some(rule),
            outside_click: true,
            delay: 9,
        },
        Shortcut::Run {
            keys: "L".into(),
            outside_click: vec!["x".into()],
        },
    ];
    let mut lists: Vec<Vec<Shortcut>> = vec![vec![]];
    let mut from = 0;
    for _ in 0..3 {
        let shorter = from..lists.len();
        from = lists.len();
        for i in shorter {
            for kind in &kinds {
                lists.push([&lists[i][..], std::slice::from_ref(kind)].concat());
            }
        }
    }
    let blocks = |list: &[Shortcut]| {
        let mut text = "# top\n\n".to_owned();
        for (i, shortcut) in list.iter().enumerate() {
            let one = Plain {
                shortcuts: vec![shortcut.clone()],
            };
            let seed = "[[shortcut]]\nkeys = \"none\"\naction = \"switch\"\n";
            text.push_str(&format!(
                "# {i}\n{}\n",
                one.patch(seed).unwrap().trim_start()
            ));
        }
        text
    };
    for old in &lists {
        let text = blocks(old);
        for new in &lists {
            let shortcuts = new.clone();
            Keyed { shortcuts }
                .patch(&text)
                .unwrap_or_else(|e| panic!("{e:?}: {text} to {new:?}"));
            let shortcuts = new.clone();
            Placed { shortcuts }
                .patch(&text)
                .unwrap_or_else(|e| panic!("{e:?}: {text} to {new:?}"));
        }
    }
}

#[test]
fn without_the_option_the_block_is_written_again() {
    let old = shortcuts();
    let list = vec![toggle("Alt+A", "a"), old[1].clone(), old[2].clone()];
    let written = Plain { shortcuts: list }.patch(FILE).unwrap();
    assert!(!written.contains("The first one"), "{written}");
}

/// The same by hand, and an unrelated tagged value is still refused.
#[test]
fn a_hand_written_list_can_say_it_too() {
    let text = "# mine\n[[item]]\nkeys = \"K\"\naction = \"switch\" # tag\n";
    let values = |list: Vec<Shortcut>| {
        Value::Table(vec![(
            "item".into(),
            Value::List(list.iter().map(FileType::to_value).collect()),
        )])
    };
    let (old, new) = (values(vec![switch("K")]), values(vec![toggle("K", "l")]));
    let shape = |variants| {
        let mut table = beals_config::TableShape::default();
        table.fields.push(beals_config::Field {
            name: "item",
            doc: String::new(),
            shape: Shape::List {
                item: Box::new(Shortcut::shape()),
                id_key: None,
                kind_key: Some("action"),
                fixed: false,
                shipped: None,
                variants,
            },
            presence: beals_config::Presence::Default(Value::List(vec![])),
            labels: beals_config::Labels::default(),
            layout: beals_config::Layout::Auto,
        });
        Shape::Table(table)
    };
    let written = patch(text, &old, &new, &shape(Some(VariantMatch { by: None }))).unwrap();
    assert_eq!(
        written,
        "# mine\n[[item]]\nkeys = \"K\"\naction = \"toggle-label\" # tag\nlabel = \"l\"\n"
    );
    let written = patch(text, &old, &new, &shape(None)).unwrap();
    assert!(!written.contains("# mine"), "{written}");
}

#[derive(Clone, Debug, PartialEq, FileType)]
struct One {
    #[file(default = switch("K"))]
    one: Shortcut,
}

impl Default for One {
    fn default() -> One {
        One { one: switch("K") }
    }
}

impl ConfigFile for One {}

#[test]
fn a_tagged_value_outside_a_list_needs_no_option() {
    let text = "[one]\nkeys = \"K\" # mine\naction = \"switch\"\n";
    let changed = One {
        one: toggle("K", "l"),
    };
    let expected = "[one]\nkeys = \"K\" # mine\naction = \"toggle-label\"\nlabel = \"l\"\n";
    assert_eq!(changed.patch(text).unwrap(), expected);
}
