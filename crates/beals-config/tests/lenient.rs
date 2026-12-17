//! Lenient reading: bad values fall back to their defaults, bad list items are dropped or kept
//! raw, and a hook can still fail the read for chosen settings.

use beals_config::{
    ConfigFile, Diagnostic, Entry, Mode, OnProblem, PatchError, Raw, Seg, Severity, Value,
    file_struct,
};

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
struct Settings {
    /// How long to wait before switching.
    switch_delay_ms: u32,
    /// Whether to wrap around.
    wrap: bool,
    /// Whether to send usage data.
    telemetry: Telemetry,
    /// The items.
    items: Vec<Item>,
    /// The shortcuts.
    shortcuts: Vec<Entry<Shortcut>>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            switch_delay_ms: 300,
            wrap: false,
            telemetry: Telemetry::default(),
            items: Vec::new(),
            shortcuts: Vec::new(),
        }
    }
}

file_struct!(Settings, default = Settings::default(), {
    switch_delay_ms in 0..=5000,
    wrap,
    telemetry,
    items => "item",
    shortcuts => "shortcut",
});

impl ConfigFile for Settings {}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
struct Telemetry {
    /// Whether it's on.
    enabled: bool,
}

impl Default for Telemetry {
    fn default() -> Self {
        Telemetry { enabled: true }
    }
}

file_struct!(Telemetry, default = Telemetry::default(), { enabled });

#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
struct Item {
    /// The name.
    name: String,
    /// The size.
    size: u8,
}

file_struct!(Item, default = Item::default(), { name: required, size in 0..=10 });

#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
struct Shortcut {
    /// The keys.
    keys: String,
    /// What it's called.
    label: Option<String>,
}

file_struct!(Shortcut, default = Shortcut::default(), unknown = error, {
    keys: required,
    label: optional,
});

/// A file with a table whose bad optional key makes the whole table fall back.
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
struct Window {
    /// Whether to wrap around.
    wrap: bool,
    /// The window.
    gui: Gui,
}

file_struct!(Window, default = Window::default(), { wrap, gui });

impl ConfigFile for Window {}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
struct Gui {
    /// A note.
    note: Option<i32>,
    /// The size.
    size: u8,
}

impl Default for Gui {
    fn default() -> Self {
        Gui {
            note: None,
            size: 3,
        }
    }
}

file_struct!(Gui, default = Gui::default(), { note: optional, size in 0..=10 });

/// A file with an optional table that has a bad value in it.
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
struct Optional {
    /// Whether to wrap around.
    wrap: bool,
    /// The window, if there is one.
    gui: Option<Panel>,
}

file_struct!(Optional, default = Optional::default(), { wrap, gui: optional });

impl ConfigFile for Optional {}

#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
struct Panel {
    /// The size.
    size: u8,
    /// The name.
    name: String,
}

file_struct!(Panel, default = Panel::default(), { size in 0..=10, name });

fn lenient(text: &str) -> Settings {
    match Settings::read_with(text, &Mode::Lenient { on_problem: None }) {
        Ok(parsed) => parsed.value,
        Err(diagnostics) => panic!("{diagnostics:#?}"),
    }
}

fn problems(text: &str) -> Vec<Diagnostic> {
    let mode = Mode::Lenient { on_problem: None };
    let parsed = Settings::read_with(text, &mode).unwrap_or_else(|d| panic!("{d:#?}"));
    parsed.problems
}

fn shortcut(keys: &str) -> Entry<Shortcut> {
    Entry::Read(Shortcut {
        keys: keys.to_owned(),
        label: None,
    })
}

#[test]
fn lenient_bad_defaulted_field_takes_its_default() {
    let text = "switch_delay_ms = 50000\n";

    let errors = Settings::read(text).unwrap_err();
    let [error] = &errors[..] else {
        panic!("{errors:#?}")
    };
    assert_eq!(error.severity, Severity::Error);

    let mode = Mode::Lenient { on_problem: None };
    let parsed = Settings::read_with(text, &mode).unwrap();
    assert_eq!(parsed.value.switch_delay_ms, 300);
    let [warning] = &parsed.problems[..] else {
        panic!("{:#?}", parsed.problems)
    };
    assert_eq!(warning.severity, Severity::Warning);
    assert_eq!(warning.path.to_string(), "switch_delay_ms");
    assert!(warning.message.ends_with(", so using 300"), "{warning:?}");
    assert!(!warning.message.contains("50000"), "{warning:?}");
}

#[test]
fn lenient_drops_a_bad_vec_item_and_keeps_the_others() {
    let text = "[[item]]\nname = \"a\"\n\n[[item]]\nname = 3\n\n[[item]]\nname = \"c\"\n";
    assert!(Settings::read(text).is_err());
    let names: Vec<_> = lenient(text).items.into_iter().map(|i| i.name).collect();
    assert_eq!(names, ["a", "c"]);
    let paths: Vec<_> = problems(text).iter().map(|d| d.path.to_string()).collect();
    assert_eq!(paths, ["item[1].name"]);
}

#[test]
fn lenient_keeps_a_bad_entry_raw_with_its_exact_text() {
    let text = "\
[[shortcut]]
keys = \"Alt+Tab\"

[[shortcut]]
keys = 3 # not text
label = \"Two\"  # why

[[shortcut]]
keys = \"Alt+Q\"
";
    assert!(Settings::read(text).is_err());
    let raw = Entry::Raw(Raw {
        value: Value::Table(vec![
            ("keys".into(), Value::Int(3)),
            ("label".into(), Value::Str("Two".into())),
        ]),
        text: "[[shortcut]]\nkeys = 3 # not text\nlabel = \"Two\"  # why".into(),
    });
    let shortcuts = lenient(text).shortcuts;
    assert_eq!(shortcuts, [shortcut("Alt+Tab"), raw, shortcut("Alt+Q")]);
}

#[test]
fn lenient_unknown_key_error_makes_an_entry_raw() {
    let text = "[[shortcut]]\nkeys = \"Alt+Tab\"\ncolour = 1\n";

    let errors = Settings::read(text).unwrap_err();
    let [error] = &errors[..] else {
        panic!("{errors:#?}")
    };
    assert_eq!(error.severity, Severity::Error);
    assert_eq!(error.path.to_string(), "shortcut[0].colour");

    let [Entry::Raw(raw)] = &lenient(text).shortcuts[..] else {
        panic!("not one raw shortcut")
    };
    assert_eq!(raw.text, "[[shortcut]]\nkeys = \"Alt+Tab\"\ncolour = 1");
    let [warning] = &problems(text)[..] else {
        panic!("not one problem")
    };
    assert_eq!(warning.severity, Severity::Warning);
    assert_eq!(warning.path.0.last(), Some(&Seg::Key("colour".into())));
}

#[test]
fn lenient_hook_can_fail_the_read_for_telemetry_only() {
    let hook = |problem: &Diagnostic| match problem.path.0.first() {
        Some(Seg::Key(key)) if key.starts_with("telemetry") => OnProblem::Fail,
        _ => OnProblem::UseDefault,
    };
    let mode = Mode::Lenient {
        on_problem: Some(&hook),
    };

    let telemetry = "[telemetry]\nenabled = \"no\"\n";
    let errors = Settings::read_with(telemetry, &mode).unwrap_err();
    assert!(errors.iter().any(|d| d.severity == Severity::Error));
    // Without the hook, the same file falls back.
    assert_eq!(lenient(telemetry).telemetry, Telemetry { enabled: true });

    // The same problem elsewhere still falls back to its default.
    let parsed = Settings::read_with("wrap = \"no\"\n", &mode).unwrap();
    assert!(!parsed.value.wrap);
    assert_eq!(parsed.problems.len(), 1);
    assert!(parsed.problems[0].message.ends_with(", so using false"));
}

#[test]
fn lenient_broken_toml_is_an_error() {
    let mode = Mode::Lenient { on_problem: None };
    assert!(Settings::read_with("a = = 1\n", &mode).is_err());
    assert!(Settings::read("a = = 1\n").is_err());
}

#[test]
fn lenient_save_never_edits_a_table_that_fell_back() {
    let text = "[gui]\nnote = \"x\" # mine\nsize = 3\n";
    let mode = Mode::Lenient { on_problem: None };
    let read = Window::read_with(text, &mode).unwrap().value;
    assert_eq!(read.gui, Gui::default());

    // Changing it would delete or rewrite text that didn't read.
    let mut edited = read.clone();
    edited.gui.size = 5;
    assert_eq!(edited.patch_with(text, &mode), Err(PatchError::Mismatch));

    // Anything else is saved around it, and it's reported.
    let mut other = read;
    other.wrap = true;
    let saved = other.patch_with(text, &mode).unwrap();
    assert!(
        saved
            .text
            .contains("[gui]\nnote = \"x\" # mine\nsize = 3\n"),
        "{saved:?}"
    );
    assert!(saved.text.contains("wrap = true"), "{saved:?}");
    let untouched: Vec<String> = saved.untouched.iter().map(ToString::to_string).collect();
    assert_eq!(untouched, ["gui"]);
}

#[test]
fn lenient_save_removes_a_fallen_back_field_with_its_table() {
    let text = "wrap = false\n\n# mine\n[gui]\nsize = 99 # why\nname = \"x\"\n";
    let mode = Mode::Lenient { on_problem: None };
    let read = Optional::read_with(text, &mode).unwrap();
    assert_eq!(read.problems[0].path.to_string(), "gui.size");

    // Removing the whole table is allowed: its bad field and comments go with it.
    let mut off = read.value.clone();
    off.gui = None;
    let saved = off.patch_with(text, &mode).unwrap();
    assert_eq!(saved.text, "wrap = false\n");
    assert!(saved.untouched.is_empty(), "{saved:?}");

    // Editing inside it would rewrite the bad field, so it's refused.
    let mut edited = read.value;
    edited.gui.as_mut().unwrap().size = 5;
    assert_eq!(edited.patch_with(text, &mode), Err(PatchError::Mismatch));
}

#[test]
fn lenient_save_refuses_a_second_copy_of_a_raw_item() {
    let text = "[[shortcut]]\nkeys = \"a\"\ncolour = 1\n\n[[shortcut]]\nkeys = \"b\"\ncolour = 2\n";
    let mode = Mode::Lenient { on_problem: None };
    let mut settings = lenient(text);
    let [Entry::Raw(_), Entry::Raw(_)] = &settings.shortcuts[..] else {
        panic!("not two raw shortcuts")
    };
    // The copy would add a problem the file didn't have.
    settings.shortcuts.push(settings.shortcuts[1].clone());
    assert_eq!(settings.patch_with(text, &mode), Err(PatchError::Mismatch));
}

#[test]
fn lenient_keeps_a_date_in_a_raw_entry() {
    let text = "wrap = false\n\n[[shortcut]]\nkeys = 1979-05-27 07:32:00Z  # a date\n";
    let errors = Settings::read(text).unwrap_err();
    let [error] = &errors[..] else {
        panic!("{errors:#?}")
    };
    // The same message as for any other wrong type, without the file's value.
    assert_eq!(error.message, "expected a string, found a date or time");

    let [Entry::Raw(raw)] = &lenient(text).shortcuts[..] else {
        panic!("not one raw shortcut")
    };
    let date = Value::Datetime("1979-05-27T07:32:00Z".parse().unwrap());
    assert_eq!(raw.value, Value::Table(vec![("keys".into(), date)]));

    // Saving another change leaves the date as it is.
    let mut settings = lenient(text);
    settings.wrap = true;
    let mode = Mode::Lenient { on_problem: None };
    let saved = settings.patch_with(text, &mode).unwrap();
    assert_eq!(saved.text, text.replace("wrap = false", "wrap = true"));
}
