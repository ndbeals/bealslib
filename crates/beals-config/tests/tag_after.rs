//! `tag_after`: where a tagged item's tag is written, in new items and in edited ones.

mod common;

use std::collections::BTreeMap;

use beals_config::{ConfigFile, FileFields, FileType, Shape, TableShape};
use common::shortcuts::Rule;

#[derive(Clone, Debug, Default, PartialEq, FileType)]
struct Settings {
    #[file(rename = "shortcut")]
    shortcuts: Vec<Shortcut>,
    #[file(inline)]
    steps: Vec<Step>,
}

impl ConfigFile for Settings {}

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
    },
    /// Turns a label on or off.
    ToggleLabel {
        #[file(required)]
        keys: String,
        #[file(required)]
        label: String,
    },
}

/// Its tag comes after a field that has a default, in the middle.
#[derive(Clone, Debug, PartialEq, FileType)]
#[file(tag = "kind", tag_after = "times")]
enum Step {
    Wait {
        #[file(required)]
        name: String,
        times: u8,
        ms: u32,
    },
}

fn switch(keys: &str) -> Shortcut {
    Shortcut::Switch {
        keys: keys.into(),
        rule: None,
        outside_click: false,
    }
}

fn wait(name: &str, times: u8, ms: u32) -> Step {
    Step::Wait {
        name: name.into(),
        times,
        ms,
    }
}

/// Changes the settings in `text` and checks what is written, which must read back the same.
#[track_caller]
fn check(text: &str, change: impl FnOnce(&mut Settings), expected: &str) {
    let mut settings = Settings::read(text).unwrap().value;
    change(&mut settings);
    let written = settings.patch(text).unwrap();
    assert!(
        written == expected,
        "---- got ----\n{written}\n---- expected ----\n{expected}"
    );
    assert_eq!(Settings::read(&written).unwrap().value, settings);
    assert_eq!(settings.patch(&written).unwrap(), written);
}

#[test]
fn a_new_item_has_its_tag_after_the_field() {
    let toggle = Shortcut::ToggleLabel {
        keys: "Alt+L".into(),
        label: "work".into(),
    };
    let first = "[[shortcut]]\nkeys = \"Alt+Tab\"\naction = \"switch\"\n";
    check(
        first,
        |s| s.shortcuts.push(toggle.clone()),
        &format!(
            "{first}\n[[shortcut]]\nkeys = \"Alt+L\"\naction = \"toggle-label\"\nlabel = \"work\"\n"
        ),
    );
    // A list the file doesn't have yet isn't written in blocks.
    check(
        "",
        |s| s.shortcuts = vec![toggle.clone()],
        "shortcut = [{ keys = \"Alt+L\", action = \"toggle-label\", label = \"work\" }]\n",
    );
}

#[test]
fn the_tag_goes_where_an_unwritten_field_would_have_been() {
    check(
        "",
        |s| s.steps = vec![wait("a", 2, 5)],
        "steps = [{ name = \"a\", times = 2, kind = \"wait\", ms = 5 }]\n",
    );
    // `times` and then `ms` too have their defaults.
    check(
        "",
        |s| s.steps = vec![wait("a", 0, 5)],
        "steps = [{ name = \"a\", kind = \"wait\", ms = 5 }]\n",
    );
    check(
        "",
        |s| s.steps = vec![wait("a", 0, 0)],
        "steps = [{ name = \"a\", kind = \"wait\" }]\n",
    );
}

/// The tag second, first and last, with comments and odd spacing.
const FILE: &str = "# Mine.\r\n[[shortcut]]\r\nkeys = \"Alt+Tab\" # all\r\naction = \"switch\"\r\n\r\n\
    # The tag first.\r\n[[shortcut]]\r\naction   = \"toggle-label\"\r\n# Why L.\r\nkeys = \"Alt+L\"\r\nlabel = \"work\"\r\n\r\n\
    [[shortcut]]\r\nkeys = \"Alt+K\"\r\nlabel = \"home\"\r\naction = \"toggle-label\" # last\r\n";

#[test]
fn editing_an_item_never_moves_its_keys() {
    check(FILE, |_| {}, FILE);
    let change = |s: &mut Settings| {
        for shortcut in &mut s.shortcuts {
            match shortcut {
                Shortcut::Switch { keys, .. } => *keys = "Alt+Esc".into(),
                Shortcut::ToggleLabel { label, .. } => label.push('!'),
            }
        }
    };
    let expected = FILE
        .replace("Alt+Tab", "Alt+Esc")
        .replace("\"work\"", "\"work!\"")
        .replace("\"home\"", "\"home!\"");
    check(FILE, change, &expected);
}

#[test]
fn a_new_key_goes_after_the_tag() {
    let change = |s: &mut Settings| {
        let Shortcut::Switch { rule, .. } = &mut s.shortcuts[0] else {
            panic!("not a switch")
        };
        *rule = Some(Rule([("cel".to_owned(), "true".to_owned())].into()));
    };
    let action = "action = \"switch\"\r\n";
    let expected = FILE.replace(action, &format!("{action}rule.cel = \"true\"\r\n"));
    check(FILE, change, &expected);
    // And gone again.
    let undo = |s: &mut Settings| s.shortcuts[0] = switch("Alt+Tab");
    check(&expected, undo, FILE);
}

#[test]
fn items_are_added_and_removed_around_the_others() {
    let added = format!("{FILE}\r\n[[shortcut]]\r\nkeys = \"Alt+N\"\r\naction = \"switch\"\r\n");
    check(FILE, |s| s.shortcuts.push(switch("Alt+N")), &added);
    check(&added, |s| drop(s.shortcuts.pop()), FILE);
    let first =
        "# Mine.\r\n[[shortcut]]\r\nkeys = \"Alt+Tab\" # all\r\naction = \"switch\"\r\n\r\n";
    let rest = FILE.strip_prefix(first).unwrap();
    check(
        FILE,
        |s| drop(s.shortcuts.remove(0)),
        &format!("\r\n{rest}"),
    );
}

// ---- By hand ----

/// The same tag place, without the derive. Its values start with the tag: the shape decides.
#[derive(Clone, Debug, PartialEq)]
struct ByHand(BTreeMap<String, String>);

impl FileType for ByHand {
    const KIND_KEY: Option<&'static str> = Some("action");

    fn shape() -> Shape {
        let (name, table) = TableShape::variant("action", "run", "Runs it.", Fields::fields());
        Shape::Tagged {
            tag: "action",
            variants: vec![(name, table.tag_after("ByHand::run", "keys"))],
        }
    }

    fn to_value(&self) -> beals_config::Value {
        let text = |text: &str| beals_config::Value::Str(text.into());
        let mut entries = vec![("action".to_owned(), text("run"))];
        entries.extend(self.0.iter().map(|(key, value)| (key.clone(), text(value))));
        beals_config::Value::Table(entries)
    }

    fn from_node(node: &beals_config::Node, cx: &mut beals_config::ReadCx) -> Option<Self> {
        beals_config::read_table(node, cx, |table, cx| {
            table.tag("action", cx, [("run", ())])?;
            let mut read = BTreeMap::new();
            for key in ["command", "keys"] {
                read.insert(key.to_owned(), table.required(key, cx, String::from_node)?);
            }
            Some(ByHand(read))
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, FileType)]
struct Fields {
    #[file(required)]
    command: String,
    #[file(required)]
    keys: String,
}

#[derive(Clone, Debug, Default, PartialEq, FileType)]
struct HandFile {
    item: Vec<ByHand>,
}

impl ConfigFile for HandFile {}

#[test]
fn a_hand_written_shape_can_say_it_too() {
    let pairs = [("command", "ls"), ("keys", "Alt+R")];
    let item = ByHand(pairs.map(|(k, v)| (k.to_owned(), v.to_owned())).into());
    let file = HandFile { item: vec![item] };
    let text = "item = [{ command = \"ls\", keys = \"Alt+R\", action = \"run\" }]\n";
    assert_eq!(file.patch("").unwrap(), text);
    assert_eq!(HandFile::read(text).unwrap().value, file);
}

// ---- Fields the derive can't see ----

/// A variant that holds another type.
#[derive(Clone, Debug, PartialEq, FileType)]
#[file(tag = "kind", tag_after = "keys")]
enum Held {
    Run(Fields),
}

#[derive(Clone, Debug, PartialEq, FileType)]
#[file(tag = "kind", tag_after = "nope")]
enum Misfit {
    Run(Fields),
}

fn keys(shape: Shape) -> Vec<&'static str> {
    match shape {
        Shape::Named(_, shape) => keys(shape()),
        Shape::Tagged { variants, .. } => variants[0].1.fields.iter().map(|f| f.name).collect(),
        _ => panic!("not tagged"),
    }
}

#[test]
fn a_held_types_field_can_be_named() {
    assert_eq!(keys(Held::shape()), ["command", "keys", "kind"]);
}

#[test]
#[should_panic(expected = "Misfit::Run: `tag_after` names the field `nope`")]
fn a_field_a_held_type_does_not_have_panics_by_name() {
    keys(Misfit::shape());
}

// ---- The schema ----

#[cfg(feature = "json-schema")]
mod schema {
    use beals_config::FileType;

    mod first {
        use beals_config::FileType;

        /// A step.
        #[derive(FileType)]
        #[file(tag = "kind")]
        pub enum Step {
            /// Waits.
            Wait {
                #[file(required)]
                name: String,
                times: u8,
            },
        }
    }

    mod after {
        use beals_config::FileType;

        /// A step.
        #[derive(FileType)]
        #[file(tag = "kind", tag_after = "name")]
        pub enum Step {
            /// Waits.
            Wait {
                #[file(required)]
                name: String,
                times: u8,
            },
        }
    }

    /// The same rules, whatever the order they are listed in.
    fn sorted(value: serde_json::Value) -> serde_json::Value {
        match value {
            serde_json::Value::Array(mut items) => {
                items = items.into_iter().map(sorted).collect();
                items.sort_by_key(ToString::to_string);
                serde_json::Value::Array(items)
            }
            serde_json::Value::Object(map) => {
                let mut entries: Vec<_> = map.into_iter().map(|(k, v)| (k, sorted(v))).collect();
                entries.sort_by(|a, b| a.0.cmp(&b.0));
                serde_json::Value::Object(entries.into_iter().collect())
            }
            value => value,
        }
    }

    fn schema<T: FileType + schemars::JsonSchema>() -> serde_json::Value {
        sorted(schemars::schema_for!(T).to_value())
    }

    #[test]
    fn the_schema_says_the_same() {
        let after = schema::<after::Step>();
        assert_eq!(schema::<first::Step>(), after);
        let text = after.to_string();
        assert!(
            text.contains("\"kind\"") && text.contains("\"wait\""),
            "{text}"
        );
    }
}
