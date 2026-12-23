//! `#[derive(FileType)]` against `file_struct!`, `file_enum!` and hand-written impls. The test types
//! of `tests/common` are declared again with the derive, in a module each. Each pair gives the same
//! shape, and reads the same texts, strictly and leniently, to the same values and problems.
//! Hand-written types the derive doesn't target (custom maps, messages and forms) are used as they
//! are. Then a struct with every attribute.
//!
//! Only with `json-schema`: without it, `file_struct!` and `file_enum!` have no descriptions.

#![cfg(feature = "json-schema")]

mod common;

use std::collections::BTreeSet;
use std::fmt::Debug;

use beals_config::{ConfigFile, FileType, Mode, Shape};

const LENIENT: Mode = Mode::Lenient { on_problem: None };

// ---- Helpers ----

/// `shape` as text: its `Debug` form without function addresses, then that of each
/// `Shape::Named` in it, once by name.
fn shape_text(shape: &Shape) -> String {
    let mut seen = BTreeSet::new();
    let mut todo = vec![shape.clone()];
    let mut out = String::new();
    while let Some(shape) = todo.pop() {
        out.push_str(&without_addresses(&format!("{shape:?}")));
        out.push('\n');
        named_in(&shape, &mut |name, make| {
            if seen.insert(name) {
                todo.push(make());
            }
        });
    }
    out
}

/// Calls `found` with each `Shape::Named` in `shape`, without looking inside them.
fn named_in(shape: &Shape, found: &mut dyn FnMut(&'static str, fn() -> Shape)) {
    match shape {
        Shape::Named(name, make) => found(name, *make),
        Shape::List { item, .. } => named_in(item, found),
        Shape::Map { value, .. } => named_in(value, found),
        Shape::Table(table) => {
            for field in &table.fields {
                named_in(&field.shape, found);
            }
        }
        Shape::Tagged { variants, .. } => {
            for field in variants.iter().flat_map(|(_, table)| &table.fields) {
                named_in(&field.shape, found);
            }
        }
        Shape::OneOf(shapes) => {
            for shape in shapes {
                named_in(shape, found);
            }
        }
        _ => {}
    }
}

/// `text` without function addresses: `Named("Name", 0x7ff6..)` becomes `Named("Name", <fn>)`, and
/// the same for the functions of a `StrCheck`, a `KeyRule` or a map's order. The same function can
/// have another address in each type that uses it, in a release build. The rules' texts are still
/// compared.
fn without_addresses(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("0x") {
        let (before, found) = rest.split_at(start);
        let digits = found[2..]
            .find(|c: char| !c.is_ascii_hexdigit())
            .unwrap_or(found.len() - 2);
        out.push_str(before);
        if digits >= 6 {
            out.push_str("<fn>");
            rest = &found[2 + digits..];
        } else {
            out.push_str("0x");
            rest = &found[2..];
        }
    }
    out.push_str(rest);
    out
}

#[test]
fn addresses_are_left_out_of_a_shape_text() {
    let text = "Named(\"A\", 0x7ff6a1b2c3d4) valid: 0x00401000, n: 0x1f, 0xZ";
    assert_eq!(
        without_addresses(text),
        "Named(\"A\", <fn>) valid: <fn>, n: 0x1f, 0xZ"
    );
}

/// `A` and `B` have the same shape and keys.
#[track_caller]
fn same_shape<A: FileType, B: FileType>() {
    let (a, b) = (shape_text(&A::shape()), shape_text(&B::shape()));
    assert!(
        a == b,
        "---- by hand or macro ----\n{a}\n---- derived ----\n{b}"
    );
    assert_eq!((A::ID_KEY, A::KIND_KEY), (B::ID_KEY, B::KIND_KEY));
}

/// `text` reads as `A` and as `B` to the same values, as `show_a` and `show_b` give them, and
/// the same problems, strictly and leniently. Gives whether the lenient read worked.
#[track_caller]
fn same_reads<A: ConfigFile, B: ConfigFile>(
    text: &str,
    show_a: impl Fn(&A) -> String,
    show_b: impl Fn(&B) -> String,
) -> bool {
    let mut lenient_ok = false;
    for mode in [Mode::Strict, LENIENT] {
        let a = A::read_with(text, &mode).map(|read| (show_a(&read.value), read.problems));
        let b = B::read_with(text, &mode).map(|read| (show_b(&read.value), read.problems));
        assert_eq!(a, b, "{text}");
        lenient_ok = a.is_ok();
    }
    lenient_ok
}

/// The value's `Debug` form, which names each type and field but not its module.
fn debug<T: Debug>(value: &T) -> String {
    format!("{value:?}")
}

/// The value's `Debug` form and what it writes.
fn debug_and_value<T: Debug + FileType>(value: &T) -> String {
    format!("{value:?}\n{:?}", value.to_value())
}

mod off_by_one {
    use beals_config::FileType;

    // A real app's `Sizes`, but up to 19 columns.
    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    pub struct Sizes {
        /// Cards in a row.
        #[file(range = 1..=19, default = 5)]
        pub columns: u8,
    }
}

#[test]
#[should_panic(expected = "---- derived ----")]
fn shapes_that_differ_by_a_range_dont_match() {
    same_shape::<common::shortcuts::Sizes, off_by_one::Sizes>();
}

// ---- The settings file of tests/common ----

mod settings {
    use beals_config::{ConfigFile, FileType, ValidIds};

    use crate::common::LogLevel;

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    pub struct SettingsFile {
        #[file(flatten)]
        pub app: AppSettings,
        #[file(flatten)]
        pub daemon: DaemonSettings,
        /// How the window looks.
        pub gui: GuiSettings,
    }

    impl ConfigFile for SettingsFile {
        const VERSION: Option<i64> = Some(1);
    }

    #[derive(Clone, Debug, PartialEq, FileType)]
    pub struct AppSettings {
        /// Whether the app switches profiles by itself.
        pub auto_switch: bool,
        /// The profile to use all the time. Left out, none is pinned.
        #[file(values = ValidIds)]
        pub pinned: Option<String>,
        /// The profile whose lighting is kept. Left out, none is locked.
        #[file(optional, values = ValidIds)]
        pub lighting_lock: Option<String>,
    }

    impl Default for AppSettings {
        fn default() -> Self {
            AppSettings {
                auto_switch: true,
                pinned: None,
                lighting_lock: None,
            }
        }
    }

    /// How the background program behaves.
    #[derive(Clone, Debug, PartialEq, FileType)]
    pub struct DaemonSettings {
        /// How long an app must stay in front before its profile takes over, in milliseconds.
        #[file(range = 0..=5000)]
        pub switch_delay_ms: u32,
        /// Apps that never change the active profile.
        pub never_switch_apps: Vec<String>,
        /// What a profile switch does to the DPI.
        pub dpi_on_switch: DpiOnSwitch,
        /// The battery percentage to warn at.
        #[file(range = 1..=50)]
        pub battery_warn_percent: u8,
        /// How often the battery is read, in minutes.
        #[file(range = 1..=1440)]
        pub battery_poll_minutes: u16,
        /// Whether to quit another program when this one starts.
        pub quit_other_on_start: bool,
        /// Whether the mouse's DPI lights show the DPI stage.
        pub dpi_lights: bool,
        /// Whether the lights go out while the computer is locked or asleep.
        pub lights_off_on_lock: bool,
        /// A config file is backed up before a change at most this often, in minutes.
        #[file(range = 1..=1440)]
        pub backup_minutes: u16,
        /// How many of those backups are kept for each file.
        #[file(range = 1..=200)]
        pub backup_keep: u16,
        /// What gets logged.
        #[file(values = LogLevel)]
        pub log_level: String,
    }

    impl Default for DaemonSettings {
        fn default() -> Self {
            DaemonSettings {
                switch_delay_ms: 200,
                never_switch_apps: Vec::new(),
                dpi_on_switch: DpiOnSwitch::JumpToDefault,
                battery_warn_percent: 15,
                battery_poll_minutes: 5,
                quit_other_on_start: false,
                dpi_lights: false,
                lights_off_on_lock: false,
                backup_minutes: 10,
                backup_keep: 10,
                log_level: "info".into(),
            }
        }
    }

    /// How the window looks.
    #[derive(Clone, Debug, PartialEq, FileType)]
    pub struct GuiSettings {
        /// How the window switches between devices.
        pub device_switcher: DeviceSwitcher,
        /// The window's theme, by name.
        pub theme: String,
        /// The window's icon set.
        pub icons: IconStyle,
        /// Whether the window says when the profile changes.
        pub notice_on_switch: bool,
    }

    impl Default for GuiSettings {
        fn default() -> Self {
            GuiSettings {
                device_switcher: DeviceSwitcher::Automatic,
                theme: "Tokyo Night".into(),
                icons: IconStyle::Material,
                notice_on_switch: true,
            }
        }
    }

    /// An icon set.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, FileType)]
    pub enum IconStyle {
        /// Material Symbols.
        Material,
        /// Lucide.
        Lucide,
    }

    /// How the window switches between devices.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, FileType)]
    pub enum DeviceSwitcher {
        /// By how many devices there are.
        Automatic,
        /// A rail of devices.
        Rail,
        /// A dropdown.
        Dropdown,
    }

    /// What a profile switch does to the DPI.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, FileType)]
    pub enum DpiOnSwitch {
        /// Go to the new profile's default stage.
        JumpToDefault,
        /// Stay at the same place in the stages.
        KeepStage,
    }
}

const SETTINGS: [&str; 4] = [
    "version = 1\n",
    "version = 1\nauto_switch = false\npinned = \"work\"\nswitch_delay_ms = 300\nnever_switch_apps = [\"a.exe\"]\ndpi_on_switch = \"keep_stage\"\nlog_level = \"debug\"\n\n[gui]\ntheme = \"Dark\"\nicons = \"lucide\"\ndevice_switcher = \"rail\"\n",
    "version = 1\npinned = \"Not An Id\"\nswitch_delay_ms = 9000\ndpi_on_switch = \"keep\"\nlog_level = \"loud\"\nbattery_warn_percent = \"x\"\nswitch_dealy_ms = 1\n\n[gui]\nicons = \"lucid\"\nthemes = \"x\"\n",
    "version = 1\nbackup_keep = 0\npinned = 3\n",
];

#[test]
fn settings_shapes_match() {
    same_shape::<common::SettingsFile, settings::SettingsFile>();
    same_shape::<common::DaemonSettings, settings::DaemonSettings>();
    same_shape::<common::GuiSettings, settings::GuiSettings>();
    same_shape::<common::IconStyle, settings::IconStyle>();
    same_shape::<common::DeviceSwitcher, settings::DeviceSwitcher>();
    same_shape::<common::DpiOnSwitch, settings::DpiOnSwitch>();
}

#[test]
fn settings_read_the_same() {
    // The hand-written file keeps its fields in a `Settings` of its own, so values are compared
    // by what they write.
    let show_a = |file: &common::SettingsFile| format!("{:?}", file.to_value());
    let show_b = |file: &settings::SettingsFile| format!("{:?}", file.to_value());
    let read = SETTINGS.map(|text| same_reads(text, show_a, show_b));
    assert_eq!(read, [true, true, false, false]);
}

// ---- The profile file of tests/common ----

mod profile {
    use std::collections::BTreeMap;

    use beals_config::{
        ConfigFile, Field, FieldKind, FileType, KeyRule, Labels, Layout, MapOptions, Node,
        Presence, ReadCx, Shape, TableReader, ValidIds, Value, Values,
    };

    use crate::common::{
        MACRO_NAME, MacroDef, MouseSettings, read_id_map, read_macros, read_onboard,
    };

    // No doc comment, as the hand-written shape has none.
    #[derive(Clone, Debug, PartialEq, FileType)]
    pub struct ProfileFile {
        /// The profile's name, as the app shows it.
        #[file(required)]
        pub name: String,
        /// The profile this one inherits from. Left out, it has no parent.
        #[file(values = ValidIds)]
        pub parent: Option<String>,
        /// Whether this profile inherits from nothing. Defaults to false.
        pub standalone: bool,
        /// Whether the app switches to this profile by itself.
        pub auto_switch: bool,
        /// The on-board profile slot, 2 to 5.
        #[file(values = Onboard)]
        pub onboard: Option<u8>,
        /// The programs that switch to this profile when they run.
        pub apps: Vec<String>,
        /// Programs that switch to this profile for as long as they run.
        pub running_apps: Vec<String>,
        /// Each mouse's settings, by model key.
        #[file(with = MapKind { keys: KeyRule::ID, read: |node, cx| read_id_map(node, cx, MouseSettings::from_node) })]
        pub mice: BTreeMap<String, MouseSettings>,
        /// Macros by name, which any mouse's buttons can run.
        #[file(with = MapKind { keys: MACRO_NAME, read: read_macros })]
        pub macros: BTreeMap<String, MacroDef>,
    }

    impl Default for ProfileFile {
        fn default() -> Self {
            ProfileFile {
                name: "Default".into(),
                parent: None,
                standalone: false,
                auto_switch: true,
                onboard: None,
                apps: Vec::new(),
                running_apps: Vec::new(),
                mice: BTreeMap::new(),
                macros: BTreeMap::new(),
            }
        }
    }

    impl ConfigFile for ProfileFile {
        const VERSION: Option<i64> = Some(1);
    }

    /// The hand-written slot number, with its own message.
    pub struct Onboard;

    impl Values<u8> for Onboard {
        fn shape(&self) -> Shape {
            Shape::Int(2..=5)
        }

        fn read(&self, node: &Node, cx: &mut ReadCx) -> Option<u8> {
            read_onboard(node, cx)
        }
    }

    /// A map by key, read as the hand-written file reads it: no `FileType` for `BTreeMap` can be
    /// written here.
    pub struct MapKind<V> {
        pub keys: KeyRule,
        pub read: fn(&Node, &mut ReadCx) -> Option<BTreeMap<String, V>>,
    }

    impl<V: FileType> FieldKind<BTreeMap<String, V>> for MapKind<V> {
        fn describe(
            &self,
            key: &'static str,
            doc: &str,
            _default: &BTreeMap<String, V>,
            out: &mut Vec<Field>,
        ) {
            out.push(Field {
                name: key,
                doc: doc.to_owned(),
                shape: Shape::Map {
                    keys: self.keys,
                    value: Box::new(V::shape()),
                    options: MapOptions::default(),
                },
                presence: Presence::Default(Value::Table(Vec::new())),
                labels: Labels::default(),
                layout: Layout::Auto,
            });
        }

        fn write(
            &self,
            key: &'static str,
            value: &BTreeMap<String, V>,
            out: &mut Vec<(String, Value)>,
        ) {
            let entries = value
                .iter()
                .map(|(key, value)| (key.clone(), value.to_value()));
            out.push((key.to_owned(), Value::Table(entries.collect())));
        }

        fn read(
            &self,
            key: &'static str,
            _default: BTreeMap<String, V>,
            table: &mut TableReader<'_>,
            cx: &mut ReadCx,
        ) -> Option<BTreeMap<String, V>> {
            let map = table.optional(key, cx, self.read)?;
            Some(map.unwrap_or_default())
        }
    }

    /// As the hand-written file holds it.
    pub fn by_hand(file: &ProfileFile) -> crate::common::ProfileFile {
        let file = file.clone();
        crate::common::ProfileFile(crate::common::Profile {
            name: file.name,
            parent: file.parent,
            standalone: file.standalone,
            auto_switch: file.auto_switch,
            onboard: file.onboard,
            apps: file.apps,
            running_apps: file.running_apps,
            mice: file.mice,
            macros: file.macros,
        })
    }
}

const PROFILE_PROBLEMS: [&str; 2] = [
    "version = 1\nparent = \"Not An Id\"\nonboard = 9\n\n[mice.m502]\nreport_rate = \"x\"\n\n[mice.\"Bad Key\"]\n\n[macros.m]\nkind = \"nope\"\n",
    "version = 1\nname = \"p\"\nonbaord = 2\n\n[mice.m502.dpi]\nshift = 99999\n",
];

#[test]
fn profile_shapes_match() {
    same_shape::<common::ProfileFile, profile::ProfileFile>();
}

#[test]
fn profile_files_read_the_same() {
    // The hand-written file writes `standalone` and `running_apps` only when they aren't their
    // defaults, so values are compared as the hand-written type holds them.
    let show_b = |file: &profile::ProfileFile| debug(&profile::by_hand(file));
    let fixture = include_str!("fixtures/profile.toml");
    assert!(same_reads::<common::ProfileFile, _>(fixture, debug, show_b));
    let read =
        PROFILE_PROBLEMS.map(|text| same_reads::<common::ProfileFile, _>(text, debug, show_b));
    assert_eq!(read, [false, false]);
}

// ---- a real app's device and settings files, from tests/common/unit.rs ----

mod unit {
    use beals_config::{ConfigFile, FileType, KeyRule, ValidIds};

    use crate::common::unit::{Button, Named, NamedMap, PanelMap, Trim};

    /// A panel's file.
    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    pub struct DeviceFile {
        /// The panel's model.
        #[file(required)]
        pub model: String,
        /// The panel's name.
        #[file(required)]
        pub name: String,
        /// The profiles, in order.
        pub profiles: Vec<Profile>,
    }

    impl ConfigFile for DeviceFile {
        const VERSION: Option<i64> = Some(1);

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
    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    #[file(id_key = "id")]
    pub struct Profile {
        /// The profile's id.
        #[file(required, values = ValidIds)]
        pub id: String,
        /// The profile's name.
        #[file(required)]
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

    /// A profile's lights.
    #[derive(Clone, Debug, PartialEq, FileType)]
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

    /// One light.
    #[derive(Clone, Debug, PartialEq, FileType)]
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

    /// A program whose level a light shows.
    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    pub struct LevelSource {
        /// The program.
        #[file(required)]
        pub app: String,
    }

    /// A control's settings.
    #[derive(Clone, Debug, PartialEq, FileType)]
    pub struct Control {
        /// What turning it does.
        pub turn: ActionList<Dial>,
        /// What pressing it does.
        pub press: ActionList<Button>,
        /// The part of its travel that's used, as `[min, max]` percentages.
        pub trim: Trim,
        /// How long a press must last, in milliseconds.
        #[file(range = 0..=1000)]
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

    /// How a list's actions run.
    #[derive(Clone, Copy, Debug, Default, PartialEq, FileType)]
    pub enum RunMode {
        /// All at once.
        #[default]
        AllAtOnce,
        /// One after another.
        Sequential,
    }

    // No doc comment, as the hand-written shape has none.
    #[derive(Clone, Debug, PartialEq, FileType)]
    #[file(short_form = "actions")]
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

    /// A media key.
    #[derive(Clone, Copy, Debug, Default, PartialEq, FileType)]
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

    /// What turning a knob does, by steps.
    #[derive(Clone, Debug, PartialEq, FileType)]
    pub struct Steps {
        /// How many steps make one turn.
        #[file(rename = "steps_per_turn", range = 1..=100)]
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

    /// What turning does: one kind of action here.
    #[derive(Clone, Debug, PartialEq, FileType)]
    #[file(tag = "action")]
    pub enum Dial {
        /// Steps up and down.
        Steps(Steps),
    }

    /// The app's settings.
    #[derive(Clone, Debug, Default, PartialEq, FileType)]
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

    impl ConfigFile for SettingsFile {
        const VERSION: Option<i64> = Some(1);
    }

    /// The overlay.
    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    pub struct Overlay {
        /// Whether it shows.
        pub enabled: bool,
        /// Its looks, by id.
        #[file(own_section)]
        pub looks: NamedMap<Look>,
    }

    impl Named for Look {
        const KEYS: KeyRule = KeyRule::ID;
    }

    /// How the overlay looks.
    #[derive(Clone, Debug, Default, PartialEq, FileType)]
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

    /// What an element is.
    #[derive(Clone, Copy, Debug, Default, PartialEq, FileType)]
    pub enum ElementKind {
        /// Text.
        #[default]
        Text,
        /// A bar.
        Bar,
    }

    /// A part of a look.
    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    #[file(id_key = "id")]
    pub struct Element {
        /// Its id.
        #[file(required)]
        pub id: String,
        /// The element it's in.
        #[file(rename = "in")]
        pub parent: Option<String>,
        /// What it is.
        #[file(rename = "type", required)]
        pub kind: ElementKind,
        /// Its text.
        pub text: Option<String>,
        /// Its size.
        pub size: Option<u16>,
    }

    /// A change to a look's elements while something is true.
    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    #[file(id_key = "id")]
    pub struct Rule {
        /// Its id.
        #[file(required)]
        pub id: String,
        /// When it applies.
        #[file(required)]
        pub when: String,
        /// What it sets, by element and property.
        #[file(inline)]
        pub set: NamedMap<String>,
    }

    /// OBS.
    #[derive(Clone, Debug, PartialEq, FileType)]
    pub struct Obs {
        /// Its host.
        pub host: String,
        /// Its password, which goes in the secrets file.
        #[file(secret = "`obs.password` in secrets.toml")]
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

    /// Discord.
    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    pub struct Discord {
        /// Its client id.
        pub client_id: String,
        /// Its client secret, which goes in the secrets file.
        #[file(secret = "`discord.client_secret` in secrets.toml")]
        pub client_secret: String,
    }

    /// MQTT.
    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    pub struct Mqtt {
        /// Its user.
        pub user: String,
        /// Its password, which goes in the secrets file.
        #[file(secret = "`mqtt.password` in secrets.toml")]
        pub password: String,
    }

    /// Home Assistant.
    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    pub struct HomeAssistant {
        /// Its servers.
        pub servers: Vec<HaServer>,
    }

    /// A Home Assistant server.
    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    #[file(id_key = "id")]
    pub struct HaServer {
        /// Its id.
        #[file(required)]
        pub id: String,
        /// Its name.
        #[file(required)]
        pub name: String,
        /// Its token, which goes in the secrets file.
        #[file(secret = "`home_assistant.<server id>.token` in secrets.toml")]
        pub token: String,
    }
}

const UNIT_SETTINGS: [&str; 3] = [
    "version = 1\n",
    "version = 1\n\n[overlay]\nenabled = true\n\n[overlay.looks.main]\nname = \"Main\"\nextends = \"base\"\n\n[[overlay.looks.main.element]]\nid = \"bar\"\nin = \"root\"\ntype = \"bar\"\nsize = 4\n\n[[overlay.looks.main.rule]]\nid = \"muted\"\nwhen = \"muted\"\nset = { \"bar.fill\" = \"$muted\" }\n\n[obs]\nhost = \"box\"\n\n[[home_assistant.servers]]\nid = \"home\"\nname = \"Home\"\n",
    "version = 1\n\n[overlay]\nenabled = 1\n\n[overlay.looks.Main]\nname = \"Main\"\n\n[[overlay.looks.ok.element]]\nid = \"bar\"\ntype = \"line\"\n\n[[overlay.looks.ok.rule]]\nid = \"r\"\nset = { \"bar\" = \"x\" }\n\n[obs]\npassword = \"hunter2\"\n\n[[home_assistant.servers]]\nid = \"home\"\ntoken = \"t\"\n",
];

const DEVICE_PROBLEMS: [&str; 2] = [
    "version = 1\nmodel = \"pro\"\nname = \"Desk\"\n\n[[profiles]]\nid = \"Bad Id\"\nname = \"p\"\n\n[profiles.controls.k1]\nturn = [{ action = \"steps\", steps_per_turn = 0, up = [{ action = \"run\" }] }]\npress = { run = \"sequential\", actions = [{ action = \"open_ui\" }], extra = 1 }\ntrim = [10, 5]\n\n[profiles.controls.x9]\nbutton_debounce_ms = 2000\n",
    "version = 1\nmodel = \"pro\"\n\n[[profiles]]\nname = \"p\"\nlighting = { solid = 3, custom = { l1 = { level_source = {} } } }\n",
];

#[test]
fn unit_shapes_match() {
    use common::unit as a;
    same_shape::<a::DeviceFile, unit::DeviceFile>();
    same_shape::<a::Profile, unit::Profile>();
    same_shape::<a::Lighting, unit::Lighting>();
    same_shape::<a::Light, unit::Light>();
    same_shape::<a::LevelSource, unit::LevelSource>();
    same_shape::<a::Control, unit::Control>();
    same_shape::<a::RunMode, unit::RunMode>();
    same_shape::<a::ActionList<a::Button>, unit::ActionList<a::Button>>();
    same_shape::<a::MediaKey, unit::MediaKey>();
    same_shape::<a::Steps, unit::Steps>();
    same_shape::<a::Dial, unit::Dial>();
    same_shape::<a::SettingsFile, unit::SettingsFile>();
    same_shape::<a::Overlay, unit::Overlay>();
    same_shape::<a::Look, unit::Look>();
    same_shape::<a::ElementKind, unit::ElementKind>();
    same_shape::<a::Element, unit::Element>();
    same_shape::<a::Rule, unit::Rule>();
    same_shape::<a::Obs, unit::Obs>();
    same_shape::<a::Discord, unit::Discord>();
    same_shape::<a::Mqtt, unit::Mqtt>();
    same_shape::<a::HomeAssistant, unit::HomeAssistant>();
    same_shape::<a::HaServer, unit::HaServer>();
}

#[test]
fn unit_files_read_the_same() {
    use common::unit as a;
    let device = include_str!("fixtures/device.toml");
    assert!(same_reads::<a::DeviceFile, unit::DeviceFile>(
        device,
        debug_and_value,
        debug_and_value,
    ));
    for text in DEVICE_PROBLEMS {
        same_reads::<a::DeviceFile, unit::DeviceFile>(text, debug_and_value, debug_and_value);
    }
    let read = UNIT_SETTINGS.map(|text| {
        same_reads::<a::SettingsFile, unit::SettingsFile>(text, debug_and_value, debug_and_value)
    });
    assert_eq!(read, [true, true, true]);
}

// ---- a real app's shortcut settings, from tests/common/shortcuts.rs ----

mod shortcuts {
    use beals_config::{ConfigFile, Entry, FileType, Sides, StrCheck};

    use crate::common::shortcuts::{Rule, SIDES};

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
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
        #[file(rename = "shortcut")]
        pub shortcuts: Vec<Entry<Shortcut>>,
        /// Names to tag windows with.
        #[file(rename = "label")]
        pub labels: Vec<Label>,
    }

    impl ConfigFile for Settings {}

    #[derive(Clone, Debug, PartialEq, FileType)]
    #[file(rename_all = "kebab-case")]
    pub struct Switch {
        /// How long Alt is held before the switcher shows.
        #[file(range = 0..=5000)]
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

    /// What a rule that fails does.
    #[derive(Clone, Copy, Debug, PartialEq, FileType)]
    pub enum OnRuleError {
        /// The window is left out.
        Hide,
        /// The window is shown.
        Show,
    }

    #[derive(Clone, Debug, PartialEq, FileType)]
    pub struct Sizes {
        /// Cards in a row.
        #[file(range = 1..=20)]
        pub columns: u8,
    }

    impl Default for Sizes {
        fn default() -> Self {
            Sizes { columns: 5 }
        }
    }

    #[derive(Clone, Debug, PartialEq, FileType)]
    pub struct Look {
        /// What's behind the panel.
        pub backdrop: Backdrop,
        /// The size of window titles.
        #[file(rename = "title-size", range = 6.0..=72.0)]
        pub title_size: f32,
        /// The space inside a card.
        #[file(rename = "card-padding", values = SIDES)]
        pub card_padding: Sides,
        /// The colour of text.
        #[file(rename = "text-color", check = StrCheck::HEX_COLOR)]
        pub text_color: String,
        /// What a card shows. Left out, the default ones; `element = []`, none.
        #[file(rename = "element")]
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

    /// What's behind the panel.
    #[derive(Clone, Copy, Debug, PartialEq, FileType)]
    pub enum Backdrop {
        /// The desktop, blurred.
        Blurred,
        /// Nothing.
        Opaque,
    }

    #[derive(Clone, Debug, PartialEq, FileType)]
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

    #[derive(Clone, Debug, PartialEq, FileType)]
    pub struct Telemetry {
        /// Whether usage data is sent.
        pub enabled: bool,
    }

    impl Default for Telemetry {
        fn default() -> Self {
            Telemetry { enabled: true }
        }
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    #[file(id_key = "id", unknown = "error")]
    pub struct Label {
        /// What it's called.
        #[file(required)]
        pub name: String,
        /// Its number, which stays when it's renamed.
        #[file(required)]
        pub id: u32,
    }

    // No doc comments, as the hand-written shape has none.
    #[derive(Clone, Debug, PartialEq, FileType)]
    #[file(tag = "action", rename_all = "kebab-case", unknown = "error")]
    pub enum Shortcut {
        Switch {
            #[file(required)]
            keys: String,
            rule: Option<Rule>,
            #[file(rename = "outside-click")]
            outside_click: OutsideClick,
        },
        ToggleLabel {
            #[file(required)]
            keys: String,
            #[file(required)]
            label: String,
        },
    }

    /// What a click outside the panel does.
    #[derive(Clone, Copy, Debug, Default, PartialEq, FileType)]
    pub enum OutsideClick {
        /// Focus goes back to where it was.
        #[default]
        Close,
        /// Switches to the window under the cursor.
        Focus,
    }

    #[derive(Clone, Debug, PartialEq, FileType)]
    #[file(tag = "kind", unknown = "error")]
    pub enum Element {
        Icon,
        Title {
            #[file(range = 6..=72)]
            size: Option<u8>,
        },
    }
}

const SHORTCUTS: [&str; 3] = [
    "[[shortcut]]\nkeys = \"Alt+Q\"\naction = \"switch\"\nrule.cel = \"a\"\noutside-click = \"focus\"\n\n[[shortcut]]\naction = \"toggle-label\"\nkeys = \"Alt+L\"\nlabel = \"work\"\n",
    "[[shortcut]]\nkeys = \"Alt+Q\"\naction = \"switch\"\nrule = {}\n\n[[shortcut]]\naction = \"toggle-label\"\n\n[[overlay.element]]\nkind = \"title\"\nsize = 100\n\n[[label]]\nname = \"a\"\nid = 1\ncolour = 2\n",
    "[switch]\nshow-delay-ms = 9000\non-rule-error = \"shw\"\n\n[overlay]\ntitle-size = 5\ncard-padding = { left = 1, middle = 2 }\ntext-color = \"red\"\n",
];

#[test]
fn shortcuts_shapes_match() {
    use common::shortcuts as a;
    same_shape::<a::Settings, shortcuts::Settings>();
    same_shape::<a::Switch, shortcuts::Switch>();
    same_shape::<a::OnRuleError, shortcuts::OnRuleError>();
    same_shape::<a::Sizes, shortcuts::Sizes>();
    same_shape::<a::Look, shortcuts::Look>();
    same_shape::<a::Backdrop, shortcuts::Backdrop>();
    same_shape::<a::Appearance, shortcuts::Appearance>();
    same_shape::<a::Telemetry, shortcuts::Telemetry>();
    same_shape::<a::Label, shortcuts::Label>();
    same_shape::<a::Shortcut, shortcuts::Shortcut>();
    same_shape::<a::OutsideClick, shortcuts::OutsideClick>();
    same_shape::<a::Element, shortcuts::Element>();
}

#[test]
fn shortcuts_files_read_the_same() {
    use common::shortcuts as a;
    // The hand-written `Shortcut` writes `keys` before `action`, and the derived one writes the
    // tag first, as `Element` does, so only the values' `Debug` forms are compared.
    let fixture = include_str!("fixtures/shortcuts.toml");
    assert!(same_reads::<a::Settings, shortcuts::Settings>(
        fixture, debug, debug
    ));
    let read =
        SHORTCUTS.map(|text| same_reads::<a::Settings, shortcuts::Settings>(text, debug, debug));
    assert_eq!(read, [true, true, true]);
}

// ---- Every attribute ----

mod every {
    use beals_config::{AnyValue, ConfigFile, Defaulted, FileType, StrCheck, ValidIds};

    use crate::common::unit::{NamedMap, RunMode, panel_order};

    /// # Every attribute
    ///
    /// A struct with each of the derive's attributes.
    #[derive(Clone, Debug, PartialEq, FileType)]
    #[file(
        default = Everything::new(),
        id_key = "name",
        kind_key = "kind",
        unknown = "error",
        rename_all = "kebab-case",
        ignored("start_with_windows" = "set this in the app", "theme" = "themes are gone"),
        group = "Main",
        icon = "gear",
        custom = "everything",
        wants = "anything"
    )]
    pub struct Everything {
        /// # Name
        /// What it's called,
        /// in a word or two.
        #[file(required, min_len = 2)]
        pub name: String,
        /// The colour.
        #[file(
            rename = "colour",
            check = StrCheck::HEX_COLOR,
            title = "Colour",
            group = "Look",
            icon = "palette",
            custom = "colour-picker",
            wants = "#rrggbb"
        )]
        pub color: String,
        /// A word.
        #[cfg_attr(feature = "regex", file(pattern = "^[a-z]+$", rule = "use a-z"))]
        pub word: String,
        /// Some digits.
        #[cfg_attr(feature = "regress", file(ecma_pattern = "^\\d+$", rule = "use 0-9"))]
        pub digits: String,
        /// A level.
        #[file(range = 1..=9)]
        pub level: u8,
        /// An id.
        #[file(optional, values = ValidIds)]
        pub id: Option<String>,
        /// A count.
        #[file(default = 7)]
        pub count: u16,
        #[file(flatten, title = "Extra")]
        pub extra: Extra,
        /// Sized.
        #[file(sized)]
        pub sized: Inner,
        /// A token.
        #[file(secret = "`token` in secrets.toml")]
        pub token: String,
        /// Its own kind.
        #[file(with = Defaulted(AnyValue))]
        pub custom_kind: bool,
        /// A pair.
        #[file(fixed)]
        pub pair: Vec<u8>,
        /// Panels.
        #[file(missing_is_default, order = panel_order, own_section)]
        pub panels: NamedMap<String>,
        /// Bar settings.
        #[file(all_keys = bar_keys)]
        pub bars: NamedMap<String>,
        /// Just one.
        #[file(exactly_one, inline)]
        pub one: Option<NamedMap<String>>,
        /// A mode.
        #[file(ignore_case)]
        pub mode: RunMode,
    }

    pub fn bar_keys() -> Vec<String> {
        vec!["bar.fill".to_owned(), "bar.edge".to_owned()]
    }

    impl Everything {
        pub fn new() -> Everything {
            Everything {
                name: String::new(),
                color: "#000000".into(),
                word: "abc".into(),
                digits: "1".into(),
                level: 5,
                id: None,
                count: 0,
                extra: Extra::default(),
                sized: Inner::default(),
                token: String::new(),
                custom_kind: false,
                pair: vec![0, 100],
                panels: NamedMap(std::collections::BTreeMap::default()),
                bars: NamedMap(std::collections::BTreeMap::default()),
                one: None,
                mode: RunMode::AllAtOnce,
            }
        }
    }

    impl ConfigFile for Everything {}

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    pub struct Extra {
        /// A note.
        pub note: String,
        /// Another.
        pub more: bool,
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    pub struct Inner {
        /// A size.
        pub size: u8,
    }
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "one long list of every attribute and what it does to the shape"
)]
fn every_attribute_is_in_the_shape() {
    use beals_config::{Labels, Layout, Presence, Shape, StrCheck, Unknown, Value};
    use every::Everything;

    assert_eq!(Everything::ID_KEY, Some("name"));
    assert_eq!(Everything::KIND_KEY, Some("kind"));
    let Shape::Named("Everything", make) = Everything::shape() else {
        panic!("not named")
    };
    let Shape::Table(table) = make() else {
        panic!("not a table")
    };
    assert_eq!(table.doc, "A struct with each of the derive's attributes.");
    let labels = Labels {
        title: Some("Every attribute".into()),
        group: Some("Main"),
        icon: Some("gear"),
        custom: Some("everything"),
        wants: Some("anything"),
        ..Labels::default()
    };
    assert_eq!(table.labels, labels);
    assert_eq!(table.unknown, Unknown::Error);
    assert!(table.short_form.is_none());
    let names: Vec<_> = table.fields.iter().map(|field| field.name).collect();
    let expected = [
        "name",
        "colour",
        "word",
        "digits",
        "level",
        "id",
        "count",
        "note",
        "more",
        "sized",
        "custom-kind",
        "pair",
        "panels",
        "bars",
        "one",
        "mode",
    ];
    assert_eq!(names, expected);
    let field = |name: &str| {
        let field = table.fields.iter().find(|field| field.name == name);
        field.expect("the field").clone()
    };

    let name = field("name");
    assert_eq!(name.presence, Presence::Required);
    assert_eq!(name.labels.title.as_deref(), Some("Name"));
    assert_eq!(name.doc, "What it's called,\nin a word or two.");
    assert!(matches!(name.shape, Shape::Str(ref rule) if rule.min_len == 2));

    let colour = field("colour");
    let labels = Labels {
        title: Some("Colour".into()),
        group: Some("Look"),
        icon: Some("palette"),
        custom: Some("colour-picker"),
        wants: Some("#rrggbb"),
        ..Labels::default()
    };
    assert_eq!(colour.labels, labels);
    let Shape::Str(rule) = &colour.shape else {
        panic!("{colour:?}")
    };
    assert_eq!(
        rule.check.map(|check| check.rule),
        Some(StrCheck::HEX_COLOR.rule)
    );
    #[cfg(feature = "regex")]
    {
        let Shape::Str(rule) = field("word").shape else {
            panic!("not text")
        };
        let pattern = rule.pattern.expect("a pattern");
        assert_eq!((pattern.source, pattern.rule), ("^[a-z]+$", "use a-z"));
        assert_eq!(pattern.dialect, beals_config::Dialect::Rust);
    }
    #[cfg(feature = "regress")]
    {
        let Shape::Str(rule) = field("digits").shape else {
            panic!("not text")
        };
        let pattern = rule.pattern.expect("a pattern");
        assert_eq!((pattern.source, pattern.rule), ("^\\d+$", "use 0-9"));
        assert_eq!(pattern.dialect, beals_config::Dialect::Ecma);
    }
    assert!(matches!(field("level").shape, Shape::Int(ref range) if *range == (1..=9)));
    let id = field("id");
    assert_eq!(id.presence, Presence::Optional);
    assert!(matches!(id.shape, Shape::Str(ref rule) if rule.check.is_some()));
    assert_eq!(field("count").presence, Presence::Default(Value::Int(7)));
    assert_eq!(field("note").labels.title.as_deref(), Some("Extra"));
    assert_eq!(field("more").labels, Labels::default());
    assert_eq!(
        field("sized").presence,
        Presence::Default(Value::Table(Vec::new()))
    );
    assert_eq!(
        field("custom-kind").presence,
        Presence::Default(Value::Bool(false))
    );
    assert!(matches!(
        field("pair").shape,
        Shape::List { fixed: true, .. }
    ));
    let panels = field("panels");
    assert_eq!(panels.layout, Layout::OwnSection);
    let Shape::Map { options, .. } = panels.shape else {
        panic!("{panels:?}")
    };
    assert!(options.missing_is_default && options.order.is_some() && !options.exactly_one);
    let Shape::Map { options, .. } = &field("bars").shape else {
        panic!("a map")
    };
    assert_eq!(options.all_keys.map(|all| all()), Some(every::bar_keys()));
    let one = field("one");
    assert_eq!(
        (one.layout, one.presence.clone()),
        (Layout::Inline, Presence::Optional)
    );
    assert!(matches!(one.shape, Shape::Map { options, .. } if options.exactly_one));
    assert!(matches!(
        field("mode").shape,
        Shape::Choice {
            ignore_case: true,
            ..
        }
    ));
}

#[test]
fn every_attribute_reads_and_writes() {
    use beals_config::{FileType, Severity, Value};
    use common::unit::RunMode;
    use every::Everything;

    let text = "name = \"Ab\"\ncolour = \"#a0b0c0\"\nword = \"xyz\"\ndigits = \"42\"\nlevel = 9\nid = \"ok\"\nnote = \"n\"\ncustom-kind = true\npair = [1, 2]\none = { \"a.b\" = \"c\" }\nmode = \"SEQUENTIAL\"\n";
    let everything = Everything::read(text).unwrap_or_else(|errors| panic!("{errors:#?}"));
    assert_eq!(everything.problems, []);
    let value = everything.value;
    assert_eq!((value.count, value.mode), (7, RunMode::Sequential));
    assert_eq!(value.extra.note, "n");
    let Value::Table(entries) = value.to_value() else {
        panic!("not a table")
    };
    let keys: Vec<_> = entries.iter().map(|(key, _)| key.as_str()).collect();
    let expected = [
        "name",
        "colour",
        "word",
        "digits",
        "level",
        "id",
        "count",
        "note",
        "more",
        "sized",
        "custom-kind",
        "pair",
        "panels",
        "bars",
        "one",
        "mode",
    ];
    assert_eq!(keys, expected);

    let bad = "name = \"A\"\ncolour = \"red\"\nword = \"Xyz\"\ndigits = \"x\"\nlevel = 10\nid = \"No\"\none = {}\nmode = \"seq\"\ntoken = \"t\"\ntheme = \"x\"\nextra = 1\n";
    let problems = Everything::read(bad).unwrap_err();
    let found: Vec<_> = problems
        .iter()
        .map(|problem| {
            (
                problem.severity,
                problem.path.to_string(),
                problem.message.as_str(),
            )
        })
        .collect();
    let error = Severity::Error;
    let mut expected = vec![
        (error, "name".into(), "must have at least 2 characters"),
        (
            error,
            "colour".into(),
            "not a colour: use # and six hex digits, like #ff8800",
        ),
    ];
    if cfg!(feature = "regex") {
        expected.push((error, "word".into(), "use a-z"));
    }
    if cfg!(feature = "regress") {
        expected.push((error, "digits".into(), "use 0-9"));
    }
    expected.extend([
        (error, "level".into(), "must be from 1 to 9"),
        (error, "id".into(), beals_config::ID_RULE),
        (error, "one".into(), "must have exactly one entry"),
        (error, "mode".into(), "unknown value; did you mean `sequential`?"),
        (error, "token".into(), "secrets don't go in this file: move this to `token` in secrets.toml (it isn't used here)"),
        (Severity::Warning, "theme".into(), "themes are gone"),
        (error, "extra".into(), "unknown setting"),
    ]);
    assert_eq!(found, expected);
}

// ---- Newtypes and options that don't fit ----

mod newtype {
    use beals_config::{FileType, Labels, Layout, Shape};

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    pub struct Inner {
        /// A size.
        pub size: u8,
        /// A name.
        pub name: String,
    }

    /// The labels and layout of a newtype's field go on its first field and its fields.
    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    pub struct Wrapped(#[file(title = "Inner", group = "Main", own_section)] pub Inner);

    #[test]
    fn a_newtypes_field_labels_and_layout_go_on_the_flattened_fields() {
        let Shape::Named(_, make) = Wrapped::shape() else {
            panic!("not a named shape")
        };
        let Shape::Table(table) = make() else {
            panic!("not a table")
        };
        let [size, name] = &table.fields[..] else {
            panic!("{:?}", table.fields)
        };
        assert_eq!(size.labels.title.as_deref(), Some("Inner"));
        assert_eq!(size.labels.group, Some("Main"));
        assert_eq!(name.labels, Labels::default());
        assert_eq!(
            (size.layout, name.layout),
            (Layout::OwnSection, Layout::OwnSection)
        );
    }
}

mod hints {
    use beals_config::{Field, FileFields, FileType, Hints};

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    pub struct Timing {
        /// How long.
        #[file(unit = "ms", step = 5, keywords("wait", "pause"))]
        pub delay: u32,
        /// How see-through.
        #[file(advanced, step = 0.05, range = 0.0..=1.0)]
        pub opacity: f32,
        /// What it's called.
        #[file(placeholder = "Untitled")]
        pub name: String,
        /// Kept for the program.
        #[file(hidden)]
        pub seen: bool,
        /// Nothing special.
        pub plain: bool,
        /// Each called by its text.
        #[file(item_title = "text")]
        pub notes: Vec<Note>,
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    pub struct Note {
        pub text: String,
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    pub struct Outer {
        #[file(flatten, advanced, title = "Timing")]
        pub timing: Timing,
    }

    #[derive(Clone, Debug, Default, PartialEq, FileType)]
    pub struct Newtype(#[file(hidden)] pub Timing);

    fn hints(fields: &[Field], name: &str) -> Hints {
        let field = fields.iter().find(|field| field.name == name);
        field.expect("the field").labels.hints.clone()
    }

    #[test]
    fn a_field_has_the_hints_it_was_given() {
        let fields = Timing::fields();
        let delay = Hints {
            unit: Some("ms"),
            step: Some(5.0),
            keywords: &["wait", "pause"],
            ..Hints::default()
        };
        assert_eq!(hints(&fields, "delay"), delay);
        let opacity = Hints {
            advanced: true,
            step: Some(0.05),
            ..Hints::default()
        };
        assert_eq!(hints(&fields, "opacity"), opacity);
        assert_eq!(hints(&fields, "name").placeholder, Some("Untitled"));
        assert_eq!(hints(&fields, "notes").item_title, Some("text"));
        assert!(hints(&fields, "seen").hidden);
        assert_eq!(hints(&fields, "plain"), Hints::default());
    }

    #[test]
    fn a_flattened_field_gives_every_field_its_hints_and_keeps_theirs() {
        let fields = Outer::fields();
        assert!(fields.iter().all(|field| field.labels.hints.advanced));
        // The title replaces the first field's labels, not its hints.
        assert_eq!(fields[0].labels.title.as_deref(), Some("Timing"));
        assert_eq!(hints(&fields, "delay").unit, Some("ms"));
        assert!(
            Newtype::fields()
                .iter()
                .all(|field| field.labels.hints.hidden)
        );
    }
}

#[test]
fn all_keys_is_what_a_derived_map_field_reads() {
    use beals_config::{Diagnostic, FileType, KeyPath, KeyRule, Shape, check_field};
    use every::Everything;

    let messages = |found: Vec<Diagnostic>| -> Vec<(String, String)> {
        let parts = |d: Diagnostic| (d.path.to_string(), d.message);
        found.into_iter().map(parts).collect()
    };
    let read = |bars: &str| {
        let text = format!("name = \"Ab\"\nbars = {{ {bars} }}\n");
        Everything::read(&text)
    };
    let everything = read("\"bar.fill\" = \"red\"").unwrap_or_else(|e| panic!("{e:#?}"));
    assert_eq!(everything.value.bars.0.len(), 1);
    // A key that isn't listed, one that the map's own rule refuses (reported once), and a bad value.
    let found = read("\"bar.fil\" = \"a\", nope = \"b\", \"bar.edge\" = 3").unwrap_err();
    let mut found = messages(found);
    found.sort();
    assert_eq!(found.len(), 3, "{found:?}");
    assert_eq!(
        found[1].1, "unknown key; did you mean `bar.fill`?",
        "{found:?}"
    );
    assert_eq!(found[2].1, common::unit::RULE_TARGET.rule);

    // A check without a file agrees.
    let map = |keys: KeyRule| Shape::Map {
        keys,
        value: Box::new(String::shape()),
        options: beals_config::MapOptions {
            all_keys: Some(every::bar_keys),
            ..beals_config::MapOptions::default()
        },
    };
    let value = beals_config::Value::Table(vec![("a.b".into(), "x".to_owned().to_value())]);
    let found = check_field(&map(KeyRule::ANY), &KeyPath::default(), &value).unwrap_err();
    assert_eq!(found.len(), 1, "{found:?}");
}

mod misfit {
    use beals_config::{FileType, Shape};

    use crate::common::unit::{NamedMap, RunMode};

    #[derive(Default, FileType)]
    pub struct OnAMap {
        /// Panels.
        #[file(fixed)]
        pub panels: NamedMap<String>,
    }

    #[derive(Default, FileType)]
    pub struct OnAChoice {
        /// A mode.
        #[file(exactly_one)]
        pub mode: RunMode,
    }

    #[derive(Default, FileType)]
    pub struct Fits {
        /// A mode.
        #[file(ignore_case)]
        pub mode: RunMode,
    }

    fn make<T: FileType>() -> Shape {
        match T::shape() {
            Shape::Named(_, make) => make(),
            shape => shape,
        }
    }

    // An option the field's type can't have is a panic that names the type, the field and the
    // option, when its shape is first made.
    #[test]
    #[should_panic(
        expected = "OnAMap.panels: `fixed` is for a list, but this field's shape is a map"
    )]
    fn an_option_for_another_shape_panics_when_the_shape_is_made() {
        let _ = make::<OnAMap>();
    }

    #[test]
    #[should_panic(
        expected = "OnAChoice.mode: `exactly_one` is for a map, but this field's shape is a choice"
    )]
    fn a_map_option_on_a_choice_panics_too() {
        let _ = make::<OnAChoice>();
    }

    #[test]
    fn an_option_that_fits_makes_a_shape() {
        assert!(matches!(make::<Fits>(), Shape::Table(_)));
    }
}
