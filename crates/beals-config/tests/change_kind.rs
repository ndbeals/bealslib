//! A tagged table that isn't in a list, and becomes another variant.

use beals_config::{ConfigFile, FileType, PatchError};

#[derive(Clone, Debug, Default, PartialEq, FileType)]
struct Size {
    width: i64,
    height: i64,
}

#[derive(Clone, Debug, PartialEq, FileType)]
#[file(tag = "type")]
enum Action {
    Open {
        app: String,
        /// Both kinds have it.
        name: String,
        size: Size,
        /// A table here, a number in the other.
        area: Size,
        #[file(default = 5)]
        delay: u8,
        tags: Vec<String>,
    },
    Play {
        name: String,
        sound: String,
        size: Size,
        area: i64,
        #[file(default = 9)]
        delay: u8,
    },
    Stop,
    /// Holds others, whose items may change with it.
    Many {
        #[file(edit_variants)]
        steps: Vec<Step>,
        area: Size,
    },
    Some {
        #[file(edit_variants)]
        steps: Vec<Step>,
        area: i64,
    },
}

#[derive(Clone, Debug, PartialEq, FileType)]
#[file(tag = "do")]
enum Step {
    Wait { ms: i64 },
    Press { key: String },
}

#[derive(Clone, Debug, Default, PartialEq, FileType)]
struct Inner {
    before: bool,
    action: Option<Action>,
}

#[derive(Clone, Debug, Default, PartialEq, FileType)]
struct Config {
    start: bool,
    action: Option<Action>,
    inner: Inner,
    #[file(fixed)]
    pair: Vec<Action>,
    end: Inner,
}

impl ConfigFile for Config {}

fn play(name: &str, sound: &str) -> Action {
    Action::Play {
        name: name.into(),
        sound: sound.into(),
        size: Size::default(),
        area: 0,
        delay: 9,
    }
}

/// Saves a change of what is in `text`, with LF and with CRLF.
#[track_caller]
fn check(text: &str, change: impl Fn(&mut Config), expected: &str) {
    for ending in ["\n", "\r\n"] {
        let own = text.replace('\n', ending);
        let mut value = Config::read(&own).unwrap().value;
        change(&mut value);
        let written = value.patch(&own);
        let written = written.unwrap_or_else(|error| panic!("{error:?} for\n{text}"));
        assert!(
            written == expected.replace('\n', ending),
            "---- got ----\n{written}\n---- expected ----\n{expected}"
        );
        assert_eq!(Config::read(&written).unwrap().value, value);
    }
}

#[track_caller]
fn to(text: &str, action: &Action, expected: &str) {
    check(
        text,
        |config| config.action = Some(action.clone()),
        expected,
    );
}

#[test]
fn a_section() {
    to(
        "# Top.\nstart = true # yes\n\n# Why.\n[action] # here\n# The tag.\ntype = \"open\" # end of tag\n\
         app   = 'a' # goes\n# Above the name.\nname = 'n' # the name\n\n# Next.\n[inner]\nbefore = true\n",
        &play("n", "s"),
        "# Top.\nstart = true # yes\n\n# Why.\n[action] # here\n# The tag.\ntype = \"play\" # end of tag\n\
         # Above the name.\nname = 'n' # the name\nsound = \"s\"\n\n# Next.\n[inner]\nbefore = true\n",
    );
}

#[test]
fn an_inline_table() {
    to(
        "# Why.\naction = { app = 'a', type = \"open\", name = 'n' } # end\nstart = true\n",
        &play("n", "s"),
        "# Why.\naction = { type = \"play\", name = 'n', sound = \"s\" } # end\nstart = true\n",
    );
    to(
        "action = {\n    # The tag.\n    type = \"open\", # end\n    app = \"a\", # goes\n    name = \"n\", # name\n}\n",
        &play("m", "s"),
        "action = {\n    # The tag.\n    type = \"play\", # end\n    name = \"m\", # name\n    sound = \"s\",\n}\n",
    );
}

#[test]
fn an_inline_table_with_dotted_keys() {
    to(
        "# Why.\naction = { type = \"open\", size.width = 3 } # end\nstart = true\n",
        &play("n", "s"),
        "# Why.\naction = { type = \"play\", name = \"n\", sound = \"s\" } # end\nstart = true\n",
    );
}

#[test]
fn dotted_keys() {
    to(
        "# Why.\naction.type = \"open\" # tag\naction.app = \"a\"\naction.name = \"n\" # name\naction.size.width = 3 # wide\nstart = true\n",
        &Action::Play {
            name: "n".into(),
            sound: "s".into(),
            size: Size {
                width: 3,
                height: 0,
            },
            area: 0,
            delay: 9,
        },
        "# Why.\naction.type = \"play\" # tag\naction.name = \"n\" # name\naction.sound = \"s\"\naction.size.width = 3 # wide\nstart = true\n",
    );
}

#[test]
fn tables_inside_it() {
    let text = "[action]\ntype = \"open\"\n\n# Both have it.\n[action.size] # size\nwidth = 3 # wide\n\n\
                # Goes.\n[action.area]\nwidth = 4\n\n[inner]\nbefore = true\n";
    let with = |area| Action::Play {
        name: String::new(),
        sound: "s".into(),
        size: Size {
            width: 3,
            height: 1,
        },
        area,
        delay: 9,
    };
    to(
        text,
        &with(0),
        "[action]\ntype = \"play\"\nsound = \"s\"\narea = 0\n\n# Both have it.\n[action.size] # size\nwidth = 3 # wide\nheight = 1\n\n\
         [inner]\nbefore = true\n",
    );
    // A number where the other kind has a table.
    to(
        text,
        &with(7),
        "[action]\ntype = \"play\"\nsound = \"s\"\narea = 7\n\n# Both have it.\n[action.size] # size\nwidth = 3 # wide\nheight = 1\n\n\
         [inner]\nbefore = true\n",
    );
    // And the other way.
    to(
        "[action]\ntype = \"play\"\narea = 7 # number\n",
        &Action::Open {
            app: "a".into(),
            name: String::new(),
            size: Size::default(),
            area: Size {
                width: 4,
                height: 0,
            },
            delay: 5,
            tags: vec!["t".into()],
        },
        "[action]\ntype = \"open\"\napp = \"a\"\narea = { width = 4 } # number\ntags = [\"t\"]\n",
    );
}

/// With tables of others between its own. A blank line is left where the first one was, as after any deleted table.
#[test]
fn tables_that_are_apart() {
    to(
        "[action.size]\nwidth = 3\n\n[inner]\nbefore = true\n\n# The tag.\n[action]\ntype = \"open\"\napp = \"a\"\n\n[end]\nbefore = true\n\n[action.area]\nwidth = 2\n",
        &Action::Stop,
        "\n[inner]\nbefore = true\n\n# The tag.\n[action]\ntype = \"stop\"\n\n[end]\nbefore = true\n",
    );
}

#[test]
fn one_inside_another_table() {
    let change = |config: &mut Config| config.inner.action = Some(play("n", "s"));
    check(
        "[inner]\nbefore = true # b\n\n# Why.\n[inner.action]\ntype = \"open\"\nname = \"n\" # name\n\n[end]\nbefore = true\n",
        change,
        "[inner]\nbefore = true # b\n\n# Why.\n[inner.action]\ntype = \"play\"\nname = \"n\" # name\nsound = \"s\"\n\n[end]\nbefore = true\n",
    );
    check(
        "[inner]\n# Why.\naction = { type = \"open\", name = \"n\" } # end\nbefore = true\n",
        change,
        "[inner]\n# Why.\naction = { type = \"play\", name = \"n\", sound = \"s\" } # end\nbefore = true\n",
    );
    check(
        "inner = { before = true, action = { type = \"open\", name = \"n\" } } # end\n",
        change,
        "inner = { before = true, action = { type = \"play\", name = \"n\", sound = \"s\" } } # end\n",
    );
    check(
        "[inner]\naction.type = \"open\" # tag\naction.name = \"n\"\n",
        change,
        "[inner]\naction.type = \"play\" # tag\naction.name = \"n\"\naction.sound = \"s\"\n",
    );
}

/// The default of the new kind is written if the file has the old one's.
#[test]
fn a_default_that_differs() {
    let with = |delay| Action::Play {
        name: String::new(),
        sound: String::new(),
        size: Size::default(),
        area: 0,
        delay,
    };
    let play = "[action]\ntype = \"play\"\n";
    to("[action]\ntype = \"open\"\n", &with(9), play);
    to(
        "[action]\ntype = \"open\"\n",
        &with(5),
        &format!("{play}delay = 5\n"),
    );
    to(
        "[action]\ntype = \"open\"\ndelay = 7 # mine\n",
        &with(7),
        &format!("{play}delay = 7 # mine\n"),
    );
}

#[test]
fn several_in_one_save() {
    check(
        "action = { type = \"open\", app = \"a\" } # one\n\n[inner.action]\ntype = \"open\" # two\n\n[end.action]\ntype = \"play\" # three\nsound = \"s\"\n",
        |config| {
            config.action = Some(Action::Stop);
            config.inner.action = Some(play("n", ""));
            config.end.action = Some(Action::Stop);
        },
        "action = { type = \"stop\" } # one\n\n[inner.action]\ntype = \"play\" # two\nname = \"n\"\n\n[end.action]\ntype = \"stop\" # three\n",
    );
}

/// An item of a fixed list means something by its place, so it isn't moved or written anew either.
#[test]
fn an_item_of_a_fixed_list() {
    check(
        "# One.\n[[pair]]\ntype = \"open\" # tag\napp = \"a\"\n\n# Two.\n[[pair]]\ntype = \"stop\"\n",
        |config| config.pair[0] = play("", "s"),
        "# One.\n[[pair]]\ntype = \"play\" # tag\nsound = \"s\"\n\n# Two.\n[[pair]]\ntype = \"stop\"\n",
    );
}

/// A comment inside a value that goes has to go with it.
#[test]
fn a_value_with_comments_that_changes_its_form() {
    to(
        "[action]\ntype = \"open\"\narea = { # inside\n    width = 2,\n}\n",
        &Action::Play {
            name: String::new(),
            sound: String::new(),
            size: Size::default(),
            area: 7,
            delay: 9,
        },
        "[action]\ntype = \"play\"\narea = 7\n",
    );
}

/// The table and an item of a list in it, in one save.
#[test]
fn an_item_inside_it_changes_too() {
    to(
        "[action]\ntype = \"many\" # tag\n\n[action.area]\nwidth = 2\n\n# First.\n[[action.steps]]\ndo = \"wait\" # step\nms = 3\n",
        &Action::Some {
            steps: vec![Step::Press { key: "a".into() }],
            area: 7,
        },
        "[action]\ntype = \"some\" # tag\narea = 7\n\n# First.\n[[action.steps]]\ndo = \"press\" # step\nkey = \"a\"\n",
    );
}

/// Comments in a `{ }` with dotted keys could be about any of them.
#[test]
fn what_cannot_be_edited_says_where() {
    let text =
        "start = true\naction = {\n    type = \"open\", # tag\n    size.width = 3, # wide\n}\n";
    let mut value = Config::read(text).unwrap().value;
    value.action = Some(Action::Stop);
    assert!(matches!(
        value.patch(text),
        Err(PatchError::Layout { line: 2 })
    ));
}
