//! Small test types shaped like a real app's device and settings files, which use the six layout
//! and map options: a missing control or light is a default one, controls and lights go in panel
//! order, `trim` is a fixed pair, actions have a short form, looks get sections of their own
//! while a rule's `set` stays on one line, and secrets belong in another file.

use std::collections::BTreeMap;

use beals_config::{
    AnyValue, ConfigFile, Defaulted, Field, FieldKind, FileFields, FileType, KeyRule, Labels,
    Layout, MapOptions, Node, NodeKind, Number, Presence, ReadCx, Shape, TableReader, TableShape,
    ValidIds, Value, file_enum, file_struct, read_list, read_map, read_table,
};

#[cfg(feature = "json-schema")]
use schemars::JsonSchema;

// ---- The device file ----

/// A panel's file.
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
pub struct DeviceFile {
    /// The panel's model.
    pub model: String,
    /// The panel's name.
    pub name: String,
    /// The profiles, in order.
    pub profiles: Vec<Profile>,
}

file_struct!(DeviceFile, default = DeviceFile::default(), {
    model: required,
    name: required,
    profiles,
});

impl ConfigFile for DeviceFile {
    const VERSION: Option<i64> = Some(1);

    /// A default control reads as a missing one.
    fn as_loaded(&self) -> DeviceFile {
        let mut file = self.clone();
        for profile in &mut file.profiles {
            profile
                .controls
                .0
                .retain(|_, control| *control != Control::default());
        }
        file
    }
}

/// What the panel does while it's active.
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
pub struct Profile {
    /// The profile's id.
    pub id: String,
    /// The profile's name.
    pub name: String,
    /// Whether it's the one the panel starts with.
    pub is_main: bool,
    /// Whether the other profiles fall back to it.
    pub is_base_layer: bool,
    /// The programs that switch to it.
    pub activate_for_apps: Vec<String>,
    /// Whether focus goes back to the program that had it.
    pub focus_back_on_lost: bool,
    /// The lights.
    pub lighting: Lighting,
    /// Each control's settings, by name.
    pub controls: PanelMap<Control>,
}

file_struct!(Profile, default = Profile::default(), id_key = "id", {
    id: required in ValidIds,
    name: required,
    is_main,
    is_base_layer,
    activate_for_apps,
    focus_back_on_lost,
    lighting,
    controls,
});

/// A profile's lights.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
pub struct Lighting {
    /// One colour for everything.
    pub solid: String,
    /// Each light's own settings, by name.
    pub custom: PanelMap<Light>,
}

impl Default for Lighting {
    fn default() -> Lighting {
        Lighting {
            solid: "#ffffff".into(),
            custom: PanelMap::default(),
        }
    }
}

file_struct!(Lighting, default = Lighting::default(), { solid, custom });

/// One light.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
pub struct Light {
    /// Its colour.
    pub color: String,
    /// Whose level it shows, if not its control's.
    pub level_source: Option<LevelSource>,
}

impl Default for Light {
    fn default() -> Light {
        Light {
            color: "#ffffff".into(),
            level_source: None,
        }
    }
}

file_struct!(Light, default = Light::default(), {
    color,
    level_source: optional,
});

/// A program whose level a light shows.
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
pub struct LevelSource {
    /// The program.
    pub app: String,
}

file_struct!(LevelSource, default = LevelSource::default(), { app: required });

/// A control's settings.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
pub struct Control {
    /// What turning it does.
    pub turn: ActionList<Dial>,
    /// What pressing it does.
    pub press: ActionList<Button>,
    /// The part of its travel that's used, as `[min, max]` percentages.
    pub trim: Trim,
    /// How long a press must last, in milliseconds.
    pub button_debounce_ms: u16,
}

impl Default for Control {
    fn default() -> Control {
        Control {
            turn: ActionList::default(),
            press: ActionList::default(),
            trim: Trim(0, 100),
            button_debounce_ms: 50,
        }
    }
}

file_struct!(Control, default = Control::default(), {
    turn,
    press,
    trim,
    button_debounce_ms in 0..=1000,
});

/// `[min, max]`: two numbers whose places say what they are.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
pub struct Trim(pub u8, pub u8);

impl FileType for Trim {
    fn shape() -> Shape {
        Shape::List {
            item: Box::new(u8::shape_in(0..=100)),
            id_key: None,
            kind_key: None,
            fixed: true,
            shipped: None,
            variants: None,
        }
    }

    fn to_value(&self) -> Value {
        Value::List(vec![self.0.to_value(), self.1.to_value()])
    }

    fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Trim> {
        let values = read_list(node, cx, |node, cx| u8::from_node_in(node, 0..=100, cx))?;
        let [min, max] = values[..] else {
            cx.error(&node.span, "needs two numbers, [min, max]");
            return None;
        };
        if min > max {
            cx.error(&node.span, "min must not be above max");
            return None;
        }
        Some(Trim(min, max))
    }
}

// ---- Controls and lights by name ----

/// Controls or lights by name: `k1`… for knobs, `s1`… for sliders, `l1`… for labels and
/// `logo`. A missing one is a default one, so reading leaves default ones out, and new ones go in
/// that order.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
pub struct PanelMap<T>(pub BTreeMap<String, T>);

impl<T> Default for PanelMap<T> {
    fn default() -> PanelMap<T> {
        PanelMap(BTreeMap::new())
    }
}

/// Where a control or light goes: knobs, sliders, labels, then the logo, each by number.
pub fn panel_order(key: &str) -> Option<u64> {
    if key == "logo" {
        return Some(3_000);
    }
    let rank = match key.get(..1)? {
        "k" => 0,
        "s" => 1,
        "l" => 2,
        _ => return None,
    };
    let number: u64 = key[1..].parse().ok()?;
    Some(rank * 1_000 + number)
}

pub const PANEL_KEYS: KeyRule = KeyRule {
    value_for: |key, value| panel_order(key).map(|_| value.clone()),
    rule: "not a control or light: use k1, s1, l1 or logo",
};

impl<T: FileType + Default + PartialEq> FileType for PanelMap<T> {
    fn shape() -> Shape {
        Shape::Map {
            keys: PANEL_KEYS,
            value: Box::new(T::shape()),
            options: MapOptions {
                missing_is_default: true,
                order: Some(panel_order),
                exactly_one: false,
                all_keys: None,
            },
        }
    }

    fn to_value(&self) -> Value {
        let entries = self
            .0
            .iter()
            .map(|(key, value)| (key.clone(), value.to_value()));
        Value::Table(entries.collect())
    }

    fn from_node(node: &Node, cx: &mut ReadCx) -> Option<PanelMap<T>> {
        let entries = read_map(node, cx, |key, value, cx| {
            if panel_order(&key.name).is_none() {
                cx.error(&key.span, PANEL_KEYS.rule);
                return None;
            }
            Some((key.name.clone(), T::from_node(value, cx)?))
        })?;
        let entries = entries
            .into_iter()
            .filter(|(_, value)| *value != T::default());
        Some(PanelMap(entries.collect()))
    }
}

// ---- Actions ----

/// How a list's actions run.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(
    feature = "json-schema",
    derive(JsonSchema),
    schemars(rename_all = "snake_case")
)]
pub enum RunMode {
    /// All at once.
    #[default]
    AllAtOnce,
    /// One after another.
    Sequential,
}

file_enum!(RunMode {
    AllAtOnce => "all_at_once",
    Sequential => "sequential",
});

/// A list of actions. One that runs all at once is written as just the list.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
pub struct ActionList<T> {
    /// How they run.
    pub run: RunMode,
    /// The actions.
    pub actions: Vec<T>,
}

impl<T> Default for ActionList<T> {
    fn default() -> ActionList<T> {
        ActionList {
            run: RunMode::AllAtOnce,
            actions: Vec::new(),
        }
    }
}

fn field(name: &'static str, doc: &str, shape: Shape, presence: Presence) -> Field {
    Field {
        name,
        doc: doc.to_owned(),
        shape,
        presence,
        labels: Labels::default(),
        layout: Layout::Auto,
    }
}

impl<T: FileType> FileType for ActionList<T> {
    fn shape() -> Shape {
        let run = field(
            "run",
            "How they run.",
            RunMode::shape(),
            Presence::Default(RunMode::AllAtOnce.to_value()),
        );
        let actions = field(
            "actions",
            "The actions.",
            Vec::<T>::shape(),
            Presence::Default(Value::List(Vec::new())),
        );
        Shape::OneOf(vec![
            Vec::<T>::shape(),
            Shape::Table(TableShape {
                fields: vec![run, actions],
                short_form: Some("actions"),
                ..TableShape::default()
            }),
        ])
    }

    fn to_value(&self) -> Value {
        if self.run == RunMode::AllAtOnce {
            return self.actions.to_value();
        }
        Value::Table(vec![
            ("run".to_owned(), self.run.to_value()),
            ("actions".to_owned(), self.actions.to_value()),
        ])
    }

    fn from_node(node: &Node, cx: &mut ReadCx) -> Option<ActionList<T>> {
        if let NodeKind::List(_) = node.kind {
            let actions = Vec::<T>::from_node(node, cx)?;
            return Some(ActionList {
                run: RunMode::AllAtOnce,
                actions,
            });
        }
        read_table(node, cx, |table, cx| {
            let run = table.optional("run", cx, RunMode::from_node);
            let actions = table.optional("actions", cx, Vec::<T>::from_node);
            Some(ActionList {
                run: run?.unwrap_or_default(),
                actions: actions?.unwrap_or_default(),
            })
        })
    }
}

/// A media key.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(
    feature = "json-schema",
    derive(JsonSchema),
    schemars(rename_all = "snake_case")
)]
pub enum MediaKey {
    /// Play or pause.
    #[default]
    PlayPause,
    /// The next track.
    Next,
    /// The track before.
    Previous,
    /// Stop.
    Stop,
    /// Mute.
    Mute,
}

file_enum!(MediaKey {
    PlayPause => "play_pause",
    Next => "next",
    Previous => "previous",
    Stop => "stop",
    Mute => "mute",
});

/// What a press does.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
pub enum Button {
    /// Presses a media key.
    Media(MediaKey),
    /// Runs a command.
    Run(String),
    /// Switches to a profile, or the next one.
    SwitchProfile(Option<String>),
    /// Opens the app.
    OpenUi,
}

pub fn media(key: MediaKey) -> Button {
    Button::Media(key)
}

fn text(text: &str) -> Value {
    Value::Str(text.to_owned())
}

impl FileType for Button {
    const KIND_KEY: Option<&'static str> = Some("action");

    fn shape() -> Shape {
        Shape::Named("Button", || {
            let key = field(
                "key",
                "The key.",
                MediaKey::shape(),
                Presence::Default(MediaKey::PlayPause.to_value()),
            );
            let command = field(
                "command",
                "The command.",
                String::shape(),
                Presence::Required,
            );
            let profile = field(
                "profile",
                "The profile.",
                String::shape(),
                Presence::Optional,
            );
            Shape::Tagged {
                tag: "action",
                variants: vec![
                    TableShape::variant("action", "media", "Presses a media key.", vec![key]),
                    TableShape::variant("action", "run", "Runs a command.", vec![command]),
                    TableShape::variant("action", "switch_profile", "Switches.", vec![profile]),
                    TableShape::variant("action", "open_ui", "Opens the app.", vec![]),
                ],
            }
        })
    }

    fn to_value(&self) -> Value {
        let mut out = Vec::new();
        let name = match self {
            Button::Media(key) => {
                out.push(("key".to_owned(), key.to_value()));
                "media"
            }
            Button::Run(command) => {
                out.push(("command".to_owned(), text(command)));
                "run"
            }
            Button::SwitchProfile(profile) => {
                if let Some(profile) = profile {
                    out.push(("profile".to_owned(), text(profile)));
                }
                "switch_profile"
            }
            Button::OpenUi => "open_ui",
        };
        out.insert(0, ("action".to_owned(), text(name)));
        Value::Table(out)
    }

    fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Button> {
        read_table(node, cx, |table, cx| {
            let names = ["media", "run", "switch_profile", "open_ui"];
            match table.tag("action", cx, names.map(|name| (name, name)))? {
                "media" => {
                    let key = table.optional("key", cx, MediaKey::from_node)?;
                    Some(Button::Media(key.unwrap_or_default()))
                }
                "run" => table
                    .required("command", cx, String::from_node)
                    .map(Button::Run),
                "switch_profile" => {
                    let profile = table.optional("profile", cx, String::from_node)?;
                    Some(Button::SwitchProfile(profile))
                }
                _ => Some(Button::OpenUi),
            }
        })
    }
}

/// What turning a knob does, by steps.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
pub struct Steps {
    /// How many steps make one turn.
    pub per_turn: u8,
    /// What a step up does.
    pub up: ActionList<Button>,
    /// What a step down does.
    pub down: ActionList<Button>,
}

impl Default for Steps {
    fn default() -> Steps {
        Steps {
            per_turn: 20,
            up: ActionList::default(),
            down: ActionList::default(),
        }
    }
}

file_struct!(Steps, default = Steps::default(), {
    per_turn => "steps_per_turn" in 1..=100,
    up,
    down,
});

/// What turning does: one kind of action here.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
pub enum Dial {
    /// Steps up and down.
    Steps(Steps),
}

impl FileType for Dial {
    const KIND_KEY: Option<&'static str> = Some("action");

    fn shape() -> Shape {
        Shape::Named("Dial", || Shape::Tagged {
            tag: "action",
            variants: vec![TableShape::variant(
                "action",
                "steps",
                "Steps up and down.",
                Steps::fields(),
            )],
        })
    }

    fn to_value(&self) -> Value {
        let Dial::Steps(steps) = self;
        let mut out = vec![("action".to_owned(), text("steps"))];
        steps.write_fields(&mut out);
        Value::Table(out)
    }

    fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Dial> {
        read_table(node, cx, |table, cx| {
            table.tag("action", cx, [("steps", ())])?;
            Steps::read_fields(table, cx).map(Dial::Steps)
        })
    }
}

// ---- The settings file ----

/// The app's settings.
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
pub struct SettingsFile {
    /// The overlay.
    pub overlay: Overlay,
    /// OBS.
    pub obs: Obs,
    /// Discord.
    pub discord: Discord,
    /// MQTT.
    pub mqtt: Mqtt,
    /// Home Assistant.
    pub home_assistant: HomeAssistant,
}

file_struct!(SettingsFile, default = SettingsFile::default(), {
    overlay,
    obs,
    discord,
    mqtt,
    home_assistant,
});

impl ConfigFile for SettingsFile {
    const VERSION: Option<i64> = Some(1);
}

/// A field kind that gives its field a layout.
pub struct Laid<K>(pub Layout, pub K);

impl<T, K: FieldKind<T>> FieldKind<T> for Laid<K> {
    fn describe(&self, key: &'static str, doc: &str, default: &T, out: &mut Vec<Field>) {
        let start = out.len();
        self.1.describe(key, doc, default, out);
        for field in &mut out[start..] {
            field.layout = self.0;
        }
    }

    fn write(&self, key: &'static str, value: &T, out: &mut Vec<(String, Value)>) {
        self.1.write(key, value, out);
    }

    fn read(
        &self,
        key: &'static str,
        default: T,
        table: &mut TableReader<'_>,
        cx: &mut ReadCx,
    ) -> Option<T> {
        self.1.read(key, default, table, cx)
    }
}

/// The overlay.
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
pub struct Overlay {
    /// Whether it shows.
    pub enabled: bool,
    /// Its looks, by id.
    pub looks: NamedMap<Look>,
}

file_struct!(Overlay, default = Overlay::default(), {
    enabled,
    looks: custom in Laid(Layout::OwnSection, Defaulted(AnyValue)),
});

/// Entries by name. A missing one isn't the same as a default one.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
pub struct NamedMap<T>(pub BTreeMap<String, T>);

impl<T> Default for NamedMap<T> {
    fn default() -> NamedMap<T> {
        NamedMap(BTreeMap::new())
    }
}

/// An element's id and one of its properties: `"bar.fill"`.
pub const RULE_TARGET: KeyRule = KeyRule {
    value_for: |key, value| {
        let name = |text: &str| {
            !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        };
        let split = key.split_once('.');
        split
            .is_some_and(|(element, property)| name(element) && name(property))
            .then(|| value.clone())
    },
    rule: "write the element's id and the property: \"bar.fill\"",
};

/// What a [`NamedMap`] of this type's keys are.
pub trait Named {
    const KEYS: KeyRule;
}

impl Named for Look {
    const KEYS: KeyRule = KeyRule::ID;
}

impl Named for String {
    const KEYS: KeyRule = RULE_TARGET;
}

impl<T: FileType + Named> FileType for NamedMap<T> {
    fn shape() -> Shape {
        Shape::Map {
            keys: T::KEYS,
            value: Box::new(T::shape()),
            options: MapOptions::default(),
        }
    }

    fn to_value(&self) -> Value {
        let entries = self
            .0
            .iter()
            .map(|(key, value)| (key.clone(), value.to_value()));
        Value::Table(entries.collect())
    }

    fn from_node(node: &Node, cx: &mut ReadCx) -> Option<NamedMap<T>> {
        let entries = read_map(node, cx, |key, value, cx| {
            let shape = T::shape();
            if (T::KEYS.value_for)(&key.name, &shape).is_none() {
                cx.error(&key.span, T::KEYS.rule);
                return None;
            }
            Some((key.name.clone(), T::from_node(value, cx)?))
        })?;
        Some(NamedMap(entries.into_iter().collect()))
    }
}

/// How the overlay looks.
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
pub struct Look {
    /// Its name.
    pub name: String,
    /// The look it starts from.
    pub extends: Option<String>,
    /// Its elements.
    pub element: Vec<Element>,
    /// Its rules.
    pub rule: Vec<Rule>,
}

file_struct!(Look, default = Look::default(), {
    name,
    extends: optional,
    element,
    rule,
});

/// What an element is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(
    feature = "json-schema",
    derive(JsonSchema),
    schemars(rename_all = "snake_case")
)]
pub enum ElementKind {
    /// Text.
    #[default]
    Text,
    /// A bar.
    Bar,
}

file_enum!(ElementKind { Text => "text", Bar => "bar" });

/// A part of a look.
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
pub struct Element {
    /// Its id.
    pub id: String,
    /// The element it's in.
    pub parent: Option<String>,
    /// What it is.
    pub kind: ElementKind,
    /// Its text.
    pub text: Option<String>,
    /// Its size.
    pub size: Option<u16>,
}

file_struct!(Element, default = Element::default(), id_key = "id", {
    id: required,
    parent => "in": optional,
    kind => "type": required,
    text: optional,
    size: optional,
});

/// A change to a look's elements while something is true.
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
pub struct Rule {
    /// Its id.
    pub id: String,
    /// When it applies.
    pub when: String,
    /// What it sets, by element and property.
    pub set: NamedMap<String>,
}

file_struct!(Rule, default = Rule::default(), id_key = "id", {
    id: required,
    when: required,
    set: custom in Laid(Layout::Inline, Defaulted(AnyValue)),
});

/// OBS.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
pub struct Obs {
    /// Its host.
    pub host: String,
    /// Its password, which goes in the secrets file.
    pub password: String,
}

impl Default for Obs {
    fn default() -> Obs {
        Obs {
            host: "localhost".into(),
            password: String::new(),
        }
    }
}

file_struct!(Obs, default = Obs::default(), {
    host,
    password: secret in "`obs.password` in secrets.toml",
});

/// Discord.
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
pub struct Discord {
    /// Its client id.
    pub client_id: String,
    /// Its client secret, which goes in the secrets file.
    pub client_secret: String,
}

file_struct!(Discord, default = Discord::default(), {
    client_id,
    client_secret: secret in "`discord.client_secret` in secrets.toml",
});

/// MQTT.
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
pub struct Mqtt {
    /// Its user.
    pub user: String,
    /// Its password, which goes in the secrets file.
    pub password: String,
}

file_struct!(Mqtt, default = Mqtt::default(), {
    user,
    password: secret in "`mqtt.password` in secrets.toml",
});

/// Home Assistant.
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
pub struct HomeAssistant {
    /// Its servers.
    pub servers: Vec<HaServer>,
}

file_struct!(HomeAssistant, default = HomeAssistant::default(), {
    servers
});

/// A Home Assistant server.
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(JsonSchema))]
pub struct HaServer {
    /// Its id.
    pub id: String,
    /// Its name.
    pub name: String,
    /// Its token, which goes in the secrets file.
    pub token: String,
}

file_struct!(HaServer, default = HaServer::default(), id_key = "id", {
    id: required,
    name: required,
    token: secret in "`home_assistant.<server id>.token` in secrets.toml",
});
