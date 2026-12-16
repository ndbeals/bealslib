//! A settings file shaped like alt-tab's: five sections, `[[shortcut]]` with raw entries and a
//! dotted `rule.cel`, `[[label]]`, `[[overlay.element]]` and a `Sides` value, with CRLF line endings.
//! Saved leniently, around the parts that can't be read.

use std::collections::BTreeMap;

use beals_config::{
    ConfigFile, Entry, FileType, KeyRule, Labels, Layout, MapOptions, Mode, Node, PatchError,
    Presence, ReadCx, Saved, Shape, Sides, SidesIn, StrCheck, StrRule, TableShape, Unknown, Value,
    file_enum, file_struct, read_map_with, read_table,
};

#[cfg(feature = "json-schema")]
use schemars::JsonSchema;

const FIXTURE: &str = include_str!("fixtures/alt-tab.toml");

// ---- The settings file ----

#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
struct Settings {
    /// When and how the switcher shows.
    switch: Switch,
    /// The size of the panel.
    layout: Sizes,
    /// How the panel looks.
    overlay: Look,
    /// How the settings window looks.
    appearance: Appearance,
    /// Usage data.
    telemetry: Telemetry,
    /// The keyboard shortcuts.
    shortcuts: Vec<Entry<Shortcut>>,
    /// Names to tag windows with.
    labels: Vec<Label>,
}

file_struct!(Settings, default = Settings::default(), {
    switch,
    layout,
    overlay,
    appearance,
    telemetry,
    shortcuts => "shortcut",
    labels => "label",
});

impl ConfigFile for Settings {}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
struct Switch {
    /// How long Alt is held before the switcher shows.
    show_delay_ms: u32,
    /// Whether a minimized window is restored.
    restore_minimized: bool,
    /// What a rule that fails does.
    on_rule_error: OnRuleError,
}

impl Default for Switch {
    fn default() -> Self {
        Switch {
            show_delay_ms: 150,
            restore_minimized: true,
            on_rule_error: OnRuleError::Hide,
        }
    }
}

file_struct!(Switch, default = Switch::default(), {
    show_delay_ms => "show-delay-ms" in 0..=5000,
    restore_minimized => "restore-minimized",
    on_rule_error => "on-rule-error",
});

/// What a rule that fails does.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(
    feature = "json-schema",
    derive(JsonSchema),
    schemars(rename_all = "snake_case")
)]
enum OnRuleError {
    /// The window is left out.
    Hide,
    /// The window is shown.
    Show,
}

file_enum!(OnRuleError { Hide => "hide", Show => "show" });

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
struct Sizes {
    /// Cards in a row.
    columns: u8,
}

impl Default for Sizes {
    fn default() -> Self {
        Sizes { columns: 5 }
    }
}

file_struct!(Sizes, default = Sizes::default(), { columns in 1..=20 });

const SIDES: SidesIn = SidesIn {
    keys: &["left", "right", "top", "bottom"],
    range: 0.0..=64.0,
};

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
struct Look {
    /// What's behind the panel.
    backdrop: Backdrop,
    /// The size of window titles.
    title_size: f32,
    /// The space inside a card.
    card_padding: Sides,
    /// The colour of text.
    text_color: String,
    /// What a card shows. Left out, the default ones; `element = []`, none.
    elements: Option<Vec<Entry<Element>>>,
}

impl Default for Look {
    fn default() -> Self {
        Look {
            backdrop: Backdrop::Blurred,
            title_size: 13.0,
            card_padding: Sides::All(6.0),
            text_color: "#ffffff".into(),
            elements: None,
        }
    }
}

const COLOR: StrRule = StrRule {
    min_len: 0,
    check: Some(StrCheck::HEX_COLOR),
    pattern: None,
};

file_struct!(Look, default = Look::default(), {
    backdrop,
    title_size => "title-size" in 6.0..=72.0,
    card_padding => "card-padding" in SIDES,
    text_color => "text-color" in COLOR,
    elements => "element": optional,
});

/// What's behind the panel.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(
    feature = "json-schema",
    derive(JsonSchema),
    schemars(rename_all = "snake_case")
)]
enum Backdrop {
    /// The desktop, blurred.
    Blurred,
    /// Nothing.
    Opaque,
}

file_enum!(Backdrop { Blurred => "blurred", Opaque => "opaque" });

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
struct Appearance {
    /// The colour theme.
    theme: String,
}

impl Default for Appearance {
    fn default() -> Self {
        Appearance {
            theme: "system".into(),
        }
    }
}

file_struct!(Appearance, default = Appearance::default(), { theme });

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
struct Telemetry {
    /// Whether usage data is sent.
    enabled: bool,
}

impl Default for Telemetry {
    fn default() -> Self {
        Telemetry { enabled: true }
    }
}

file_struct!(Telemetry, default = Telemetry::default(), { enabled });

#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
struct Label {
    /// What it's called.
    name: String,
    /// Its number, which stays when it's renamed.
    id: u32,
}

file_struct!(Label, default = Label::default(), id_key = "id", unknown = error, {
    name: required,
    id: required,
});

// ---- Shortcuts ----

/// A keyboard shortcut.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
enum Shortcut {
    /// Shows the switcher.
    Switch {
        keys: String,
        rule: Option<Rule>,
        outside_click: OutsideClick,
    },
    /// Turns a label on or off for the window in front.
    ToggleLabel { keys: String, label: String },
}

/// Which windows a switch lists: one language and its text, as in `rule.cel = "…"`.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
struct Rule(BTreeMap<String, String>);

const RULE: MapOptions = MapOptions {
    missing_is_default: false,
    order: None,
    exactly_one: true,
};

impl FileType for Rule {
    fn shape() -> Shape {
        Shape::Map {
            keys: KeyRule::ANY,
            value: Box::new(String::shape()),
            options: RULE,
        }
    }

    fn to_value(&self) -> Value {
        let entry = |(key, text): (&String, &String)| (key.clone(), text.to_value());
        Value::Table(self.0.iter().map(entry).collect())
    }

    fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Rule> {
        let entries = read_map_with(node, cx, RULE, |key, value, cx| {
            Some((key.name.clone(), String::from_node(value, cx)?))
        })?;
        Some(Rule(entries.into_iter().collect()))
    }
}

/// What a click outside the panel does.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(
    feature = "json-schema",
    derive(JsonSchema),
    schemars(rename_all = "snake_case")
)]
enum OutsideClick {
    /// Focus goes back to where it was.
    #[default]
    Close,
    /// Switches to the window under the cursor.
    Focus,
}

file_enum!(OutsideClick { Close => "close", Focus => "focus" });

fn field(name: &'static str, shape: Shape, presence: Presence) -> beals_config::Field {
    beals_config::Field {
        name,
        doc: String::new(),
        shape,
        presence,
        labels: Labels::default(),
        layout: Layout::Auto,
    }
}

fn variant(
    tag: &'static str,
    name: &'static str,
    fields: Vec<beals_config::Field>,
) -> (&'static str, TableShape) {
    let mut variant = TableShape::variant(tag, name, "", fields);
    variant.1.unknown = Unknown::Error;
    variant
}

impl FileType for Shortcut {
    const KIND_KEY: Option<&'static str> = Some("action");

    fn shape() -> Shape {
        Shape::Named("Shortcut", || {
            let keys = || field("keys", String::shape(), Presence::Required);
            let rule = field("rule", Rule::shape(), Presence::Optional);
            let close = OutsideClick::Close.to_value();
            let click = field(
                "outside-click",
                OutsideClick::shape(),
                Presence::Default(close),
            );
            let label = field("label", String::shape(), Presence::Required);
            Shape::Tagged {
                tag: "action",
                variants: vec![
                    variant("action", "switch", vec![keys(), rule, click]),
                    variant("action", "toggle-label", vec![keys(), label]),
                ],
            }
        })
    }

    fn to_value(&self) -> Value {
        let text = |text: &str| Value::Str(text.to_owned());
        let mut out = Vec::new();
        match self {
            Shortcut::Switch {
                keys,
                rule,
                outside_click,
            } => {
                out.push(("keys".to_owned(), text(keys)));
                out.push(("action".to_owned(), text("switch")));
                if let Some(rule) = rule {
                    out.push(("rule".to_owned(), rule.to_value()));
                }
                if *outside_click != OutsideClick::Close {
                    out.push(("outside-click".to_owned(), outside_click.to_value()));
                }
            }
            Shortcut::ToggleLabel { keys, label } => {
                out.push(("keys".to_owned(), text(keys)));
                out.push(("action".to_owned(), text("toggle-label")));
                out.push(("label".to_owned(), text(label)));
            }
        }
        Value::Table(out)
    }

    fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Shortcut> {
        read_table(node, cx, |table, cx| {
            table.set_unknown(Unknown::Error);
            let keys = table.required("keys", cx, String::from_node);
            let actions = [("switch", true), ("toggle-label", false)];
            if table.tag("action", cx, actions)? {
                let rule = table.optional("rule", cx, Rule::from_node)?;
                let click = table.optional("outside-click", cx, OutsideClick::from_node)?;
                Some(Shortcut::Switch {
                    keys: keys?,
                    rule,
                    outside_click: click.unwrap_or_default(),
                })
            } else {
                let label = table.required("label", cx, String::from_node);
                Some(Shortcut::ToggleLabel {
                    keys: keys?,
                    label: label?,
                })
            }
        })
    }
}

// ---- Overlay elements ----

/// Something a card shows.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
enum Element {
    /// The app's icon.
    Icon,
    /// The window's title.
    Title { size: Option<u8> },
}

impl FileType for Element {
    const KIND_KEY: Option<&'static str> = Some("kind");

    fn shape() -> Shape {
        Shape::Named("Element", || {
            let size = field(
                "size",
                <u8 as beals_config::Number>::shape_in(6..=72),
                Presence::Optional,
            );
            Shape::Tagged {
                tag: "kind",
                variants: vec![
                    variant("kind", "icon", vec![]),
                    variant("kind", "title", vec![size]),
                ],
            }
        })
    }

    fn to_value(&self) -> Value {
        let kind = |name: &str| ("kind".to_owned(), Value::Str(name.to_owned()));
        match self {
            Element::Icon => Value::Table(vec![kind("icon")]),
            Element::Title { size } => {
                let mut out = vec![kind("title")];
                if let Some(size) = size {
                    out.push(("size".to_owned(), size.to_value()));
                }
                Value::Table(out)
            }
        }
    }

    fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Element> {
        read_table(node, cx, |table, cx| {
            table.set_unknown(Unknown::Error);
            if table.tag("kind", cx, [("icon", true), ("title", false)])? {
                return Some(Element::Icon);
            }
            let size = table.optional("size", cx, |node, cx| {
                <u8 as beals_config::Number>::from_node_in(node, 6..=72, cx)
            })?;
            Some(Element::Title { size })
        })
    }
}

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

const FIRST_SHORTCUT: &str = "# Switch between all windows.\r\n[[shortcut]]\r\nkeys = \"Alt+Tab\"\r\naction = \"switch\"\r\n\r\n";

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
    assert_eq!(*first, switch("Alt+Tab", None));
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
        settings.shortcuts[0] = switch("Alt+Tab", Some("true"));
        settings
            .shortcuts
            .push(switch("Alt+W", Some("window.app.key == \"notes\"")));
    });
    let expected = replaced(
        text,
        &[
            // After `keys`, the nearest earlier field: a variant's fields start with its tag.
            ("\"Alt+Tab\"\r\n", "\"Alt+Tab\"\r\nrule.cel = \"true\"\r\n"),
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
        settings.shortcuts[0] = switch("Alt+W", None)
    });
    let expected = format!("{telemetry}[[shortcut]]\nkeys = \"Alt+W\"\naction = \"switch\"\n");
    assert_text(&saved.text, &expected);
    assert_eq!(paths(&saved), [""; 0]);
}
