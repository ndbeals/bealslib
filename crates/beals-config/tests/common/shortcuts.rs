//! A settings file shaped like a real app's: five sections, `[[shortcut]]` with raw entries and a
//! dotted `rule.cel`, `[[label]]`, `[[overlay.element]]` and a `Sides` value.

use std::collections::BTreeMap;

use beals_config::{
    ConfigFile, Entry, FileType, KeyRule, Labels, Layout, MapOptions, Node, Presence, ReadCx,
    Shape, Sides, SidesIn, StrCheck, StrRule, TableShape, Unknown, Value, file_enum, file_struct,
    read_map_with, read_table,
};

#[cfg(feature = "json-schema")]
use schemars::JsonSchema;

// ---- The settings file ----

#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
pub struct Settings {
    /// When and how the switcher shows.
    pub switch: Switch,
    /// The size of the panel.
    pub layout: Sizes,
    /// How the panel looks.
    pub overlay: Look,
    /// How the settings window looks.
    pub appearance: Appearance,
    /// Usage data.
    pub telemetry: Telemetry,
    /// The keyboard shortcuts.
    pub shortcuts: Vec<Entry<Shortcut>>,
    /// Names to tag windows with.
    pub labels: Vec<Label>,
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
pub struct Switch {
    /// How long Alt is held before the switcher shows.
    pub show_delay_ms: u32,
    /// Whether a minimized window is restored.
    pub restore_minimized: bool,
    /// What a rule that fails does.
    pub on_rule_error: OnRuleError,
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
pub enum OnRuleError {
    /// The window is left out.
    Hide,
    /// The window is shown.
    Show,
}

file_enum!(OnRuleError { Hide => "hide", Show => "show" });

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
pub struct Sizes {
    /// Cards in a row.
    pub columns: u8,
}

impl Default for Sizes {
    fn default() -> Self {
        Sizes { columns: 5 }
    }
}

file_struct!(Sizes, default = Sizes::default(), { columns in 1..=20 });

pub const SIDES: SidesIn = SidesIn {
    keys: &["left", "right", "top", "bottom"],
    range: 0.0..=64.0,
};

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
pub struct Look {
    /// What's behind the panel.
    pub backdrop: Backdrop,
    /// The size of window titles.
    pub title_size: f32,
    /// The space inside a card.
    pub card_padding: Sides,
    /// The colour of text.
    pub text_color: String,
    /// What a card shows. Left out, the default ones; `element = []`, none.
    pub elements: Option<Vec<Entry<Element>>>,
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

pub const COLOR: StrRule = StrRule {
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
pub enum Backdrop {
    /// The desktop, blurred.
    Blurred,
    /// Nothing.
    Opaque,
}

file_enum!(Backdrop { Blurred => "blurred", Opaque => "opaque" });

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
pub struct Appearance {
    /// The colour theme.
    pub theme: String,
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
pub struct Telemetry {
    /// Whether usage data is sent.
    pub enabled: bool,
}

impl Default for Telemetry {
    fn default() -> Self {
        Telemetry { enabled: true }
    }
}

file_struct!(Telemetry, default = Telemetry::default(), { enabled });

#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
pub struct Label {
    /// What it's called.
    pub name: String,
    /// Its number, which stays when it's renamed.
    pub id: u32,
}

file_struct!(Label, default = Label::default(), id_key = "id", unknown = error, {
    name: required,
    id: required,
});

// ---- Shortcuts ----

/// A keyboard shortcut.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
pub enum Shortcut {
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
pub struct Rule(pub BTreeMap<String, String>);

pub const RULE: MapOptions = MapOptions {
    missing_is_default: false,
    order: None,
    exactly_one: true,
    all_keys: None,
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
pub enum OutsideClick {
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
pub enum Element {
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
