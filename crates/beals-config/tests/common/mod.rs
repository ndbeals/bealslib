//! Small test types shaped like a real app's profile and settings files: a profile with mice,
//! lighting, buttons and macros, and a settings file declared with `file_struct!`.

#![allow(dead_code)]

pub mod alt_tab;
pub mod pcpanel;

use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use beals_config::{
    ConfigFile, Field, FileFields, FileType, KeyRule, Labels, Layout, MapOptions, Node, NodeKey,
    NodeKind, Presence, ReadCx, Seg, Shape, StrCheck, StrRule, TableShape, ValidIds, Value, Values,
    closest_name, file_enum, file_struct, parse_str, read_choice, read_map, read_table,
};

// ---- Profiles ----

#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub name: String,
    pub parent: Option<String>,
    pub standalone: bool,
    pub auto_switch: bool,
    pub onboard: Option<u8>,
    pub apps: Vec<String>,
    pub running_apps: Vec<String>,
    pub mice: BTreeMap<String, MouseSettings>,
    pub macros: BTreeMap<String, MacroDef>,
}

pub fn default_profile() -> Profile {
    Profile {
        name: "Default".into(),
        parent: None,
        standalone: false,
        auto_switch: true,
        onboard: None,
        apps: vec![],
        running_apps: vec![],
        mice: BTreeMap::new(),
        macros: BTreeMap::new(),
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MouseSettings {
    pub dpi: Dpi,
    pub report_rate: Option<u16>,
    pub lighting_off: Option<bool>,
    pub lighting: BTreeMap<String, Lighting>,
    pub buttons: BTreeMap<String, ButtonAction>,
    pub gshift: BTreeMap<String, ButtonAction>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dpi {
    pub stages: BTreeMap<u8, u16>,
    pub default_stage: Option<u8>,
    pub shift: Option<u16>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Lighting {
    Off,
    Fixed {
        rgb: [u8; 3],
        brightness: u8,
    },
    Cycle {
        period_ms: u16,
        brightness: u8,
    },
    Breathing {
        rgb: [u8; 3],
        period_ms: u16,
        brightness: u8,
    },
}

pub const LIGHTING_PERIOD_MS: RangeInclusive<u16> = 500..=20_000;
pub const LIGHTING_BRIGHTNESS: RangeInclusive<u8> = 1..=100;
pub const LIGHTING_FULL: u8 = 100;

/// What a button does: `"off"`, `"battery"` or a table with one key, kept as that key and its
/// value in file form.
#[derive(Clone, Debug, PartialEq)]
pub enum ButtonAction {
    Off,
    Battery,
    Do(String, Value),
}

impl ButtonAction {
    pub fn named(key: &str, value: &str) -> ButtonAction {
        ButtonAction::Do(key.to_owned(), Value::Str(value.to_owned()))
    }
}

/// A macro step: a table with one key, kept as that key and its value in file form.
#[derive(Clone, Debug, PartialEq)]
pub struct Step(pub String, pub Value);

impl Step {
    pub fn text(text: &str) -> Step {
        Step("text".to_owned(), Value::Str(text.to_owned()))
    }

    pub fn wait(ms: u16) -> Step {
        Step("wait".to_owned(), Value::Int(ms.into()))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum MacroDef {
    Once {
        steps: Vec<Step>,
    },
    WhileHeld {
        steps: Vec<Step>,
    },
    Toggle {
        steps: Vec<Step>,
    },
    Sequence {
        press: Vec<Step>,
        hold: Vec<Step>,
        release: Vec<Step>,
    },
}

/// A profile's file, which holds everything in a [`Profile`].
#[derive(Clone, Debug, PartialEq)]
pub struct ProfileFile(pub Profile);

const NAME_DOC: &str = "The profile's name, as the app shows it.";
const PARENT_DOC: &str = "The profile this one inherits from. Left out, it has no parent.";
const STANDALONE_DOC: &str = "Whether this profile inherits from nothing. Defaults to false.";
const AUTO_SWITCH_DOC: &str = "Whether the app switches to this profile by itself.";
const APPS_DOC: &str = "The programs that switch to this profile when they run.";
const RUNNING_APPS_DOC: &str = "Programs that switch to this profile for as long as they run.";
const ONBOARD_DOC: &str = "The on-board profile slot, 2 to 5.";
const MACROS_DOC: &str = "Macros by name, which any mouse's buttons can run.";
const ONBOARD_RULE: &str = "onboard must be 2–5 (slot 1 is default's)";
const MICE_DOC: &str = "Each mouse's settings, by model key.";

fn map(keys: KeyRule, value: Shape) -> Shape {
    Shape::Map {
        keys,
        value: Box::new(value),
        options: MapOptions::default(),
    }
}

fn id_shape() -> Shape {
    Values::<String>::shape(&ValidIds)
}

fn read_id(node: &Node, cx: &mut ReadCx) -> Option<String> {
    ValidIds.read(node, cx)
}

impl FileType for ProfileFile {
    fn shape() -> Shape {
        Shape::Named("ProfileFile", || {
            Shape::Table(TableShape {
                fields: vec![
                    Field {
                        name: "name",
                        doc: NAME_DOC.to_owned(),
                        shape: String::shape(),
                        presence: Presence::Required,
                        labels: Labels::default(),
                        layout: Layout::Auto,
                    },
                    Field {
                        name: "parent",
                        doc: PARENT_DOC.to_owned(),
                        shape: id_shape(),
                        presence: Presence::Optional,
                        labels: Labels::default(),
                        layout: Layout::Auto,
                    },
                    Field {
                        name: "standalone",
                        doc: STANDALONE_DOC.to_owned(),
                        shape: bool::shape(),
                        presence: Presence::Default(Value::Bool(false)),
                        labels: Labels::default(),
                        layout: Layout::Auto,
                    },
                    Field {
                        name: "auto_switch",
                        doc: AUTO_SWITCH_DOC.to_owned(),
                        shape: bool::shape(),
                        presence: Presence::Default(Value::Bool(true)),
                        labels: Labels::default(),
                        layout: Layout::Auto,
                    },
                    Field {
                        name: "onboard",
                        doc: ONBOARD_DOC.to_owned(),
                        shape: Shape::Int(2..=5),
                        presence: Presence::Optional,
                        labels: Labels::default(),
                        layout: Layout::Auto,
                    },
                    Field {
                        name: "apps",
                        doc: APPS_DOC.to_owned(),
                        shape: Vec::<String>::shape(),
                        presence: Presence::Default(Value::List(Vec::new())),
                        labels: Labels::default(),
                        layout: Layout::Auto,
                    },
                    Field {
                        name: "running_apps",
                        doc: RUNNING_APPS_DOC.to_owned(),
                        shape: Vec::<String>::shape(),
                        presence: Presence::Default(Value::List(Vec::new())),
                        labels: Labels::default(),
                        layout: Layout::Auto,
                    },
                    Field {
                        name: "mice",
                        doc: MICE_DOC.to_owned(),
                        shape: map(KeyRule::ID, MouseSettings::shape()),
                        presence: Presence::Default(Value::Table(Vec::new())),
                        labels: Labels::default(),
                        layout: Layout::Auto,
                    },
                    Field {
                        name: "macros",
                        doc: MACROS_DOC.to_owned(),
                        shape: map(MACRO_NAME, MacroDef::shape()),
                        presence: Presence::Default(Value::Table(Vec::new())),
                        labels: Labels::default(),
                        layout: Layout::Auto,
                    },
                ],
                ..TableShape::default()
            })
        })
    }

    fn to_value(&self) -> Value {
        let profile = &self.0;
        let mut entries = vec![("name".to_owned(), profile.name.to_value())];
        if let Some(parent) = &profile.parent {
            entries.push(("parent".to_owned(), parent.to_value()));
        }
        if profile.standalone {
            entries.push(("standalone".to_owned(), profile.standalone.to_value()));
        }
        entries.push(("auto_switch".to_owned(), profile.auto_switch.to_value()));
        if let Some(slot) = profile.onboard {
            entries.push(("onboard".to_owned(), slot.to_value()));
        }
        entries.push(("apps".to_owned(), profile.apps.to_value()));
        if !profile.running_apps.is_empty() {
            let running = profile.running_apps.to_value();
            entries.push(("running_apps".to_owned(), running));
        }
        let mice: Vec<_> = profile
            .mice
            .iter()
            .map(|(model, settings)| (model.clone(), settings.to_value()))
            .collect();
        entries.push(("mice".to_owned(), Value::Table(mice)));
        let macros = profile
            .macros
            .iter()
            .map(|(name, m)| (name.clone(), m.to_value()));
        entries.push(("macros".to_owned(), Value::Table(macros.collect())));
        Value::Table(entries)
    }

    fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Self> {
        read_table(node, cx, |table, cx| {
            let name = table.required("name", cx, String::from_node);
            let parent = table.optional("parent", cx, read_id);
            let standalone = table.optional("standalone", cx, bool::from_node);
            let auto_switch = table.optional("auto_switch", cx, bool::from_node);
            let onboard = table.optional("onboard", cx, read_onboard);
            let apps = table.optional("apps", cx, Vec::<String>::from_node);
            let running_apps = table.optional("running_apps", cx, Vec::<String>::from_node);
            let mice = table.optional("mice", cx, |node, cx| {
                read_id_map(node, cx, MouseSettings::from_node)
            });
            let macros = table.optional("macros", cx, read_macros);
            Some(ProfileFile(Profile {
                name: name?,
                parent: parent?,
                standalone: standalone?.unwrap_or(false),
                auto_switch: auto_switch?.unwrap_or(true),
                onboard: onboard?,
                apps: apps?.unwrap_or_default(),
                running_apps: running_apps?.unwrap_or_default(),
                mice: mice?.unwrap_or_default(),
                macros: macros?.unwrap_or_default(),
            }))
        })
    }
}

pub fn read_onboard(node: &Node, cx: &mut ReadCx) -> Option<u8> {
    let NodeKind::Int(n) = node.kind else {
        cx.wrong_type(node, "a whole number");
        return None;
    };
    let slot = u8::try_from(n).ok().filter(|n| (2..=5).contains(n));
    if slot.is_none() {
        cx.error(&node.span, ONBOARD_RULE);
    }
    slot
}

impl ConfigFile for ProfileFile {
    const VERSION: Option<i64> = Some(1);
}

// ---- A mouse ----

const DPI_DOC: &str = "The mouse's DPI settings.";
const REPORT_RATE_DOC: &str = "How often the mouse reports its position.";
const LIGHTING_DOC: &str = "Each light zone's lighting, by zone name.";
const BUTTONS_DOC: &str = "What each button does, by button name from `g1` to `g16`.";
const GSHIFT_DOC: &str = "What each button does while a G-Shift button is held.";
const STAGES_DOC: &str = "Each DPI stage, by its number from 1, and the DPI it has.";
const DEFAULT_STAGE_DOC: &str = "The number of the stage the mouse starts on.";
const SHIFT_DOC: &str = "The DPI to use while the shift button is held.";
const LIGHTING_OFF_DOC: &str = "`true` turns every light zone off.";
const EFFECT_DOC: &str = "What the light does.";
const RGB_DOC: &str = "The colour, as #rrggbb.";
const PERIOD_DOC: &str = "How long one round takes, in milliseconds.";
const BRIGHTNESS_DOC: &str = "The brightness in percent.";

const STAGE_RULE: &str = "not a DPI stage: use a number from 1 to 255";
const RGB_RULE: &str = "not a colour: use # and six hex digits, like #ff8800";

/// A DPI stage's number, from 1.
pub const STAGE: KeyRule = KeyRule {
    value_for: |key, value| stage_number(key).map(|_| value.clone()),
    rule: STAGE_RULE,
};

/// A button's name, `g1` to `g16`.
pub const BUTTON: KeyRule = KeyRule {
    value_for: |key, value| button_key(key).map(|_| value.clone()),
    rule: BUTTON_RULE,
};

/// A macro's name.
pub const MACRO_NAME: KeyRule = KeyRule {
    value_for: |key, value| is_macro_name(key).then(|| value.clone()),
    rule: NAME_RULE,
};

impl FileType for Dpi {
    fn shape() -> Shape {
        Shape::Named("Dpi", || {
            Shape::Table(TableShape {
                fields: vec![
                    Field {
                        name: "stages",
                        doc: STAGES_DOC.to_owned(),
                        shape: map(STAGE, u16::shape()),
                        presence: Presence::Default(Value::Table(Vec::new())),
                        labels: Labels::default(),
                        layout: Layout::Auto,
                    },
                    Field {
                        name: "default_stage",
                        doc: DEFAULT_STAGE_DOC.to_owned(),
                        shape: u8::shape(),
                        presence: Presence::Optional,
                        labels: Labels::default(),
                        layout: Layout::Auto,
                    },
                    Field {
                        name: "shift",
                        doc: SHIFT_DOC.to_owned(),
                        shape: u16::shape(),
                        presence: Presence::Optional,
                        labels: Labels::default(),
                        layout: Layout::Auto,
                    },
                ],
                ..TableShape::default()
            })
        })
    }

    fn to_value(&self) -> Value {
        let stages: Vec<_> = self
            .stages
            .iter()
            .map(|(stage, dpi)| (stage.to_string(), dpi.to_value()))
            .collect();
        let mut entries = vec![("stages".to_owned(), Value::Table(stages))];
        if let Some(stage) = self.default_stage {
            entries.push(("default_stage".to_owned(), stage.to_value()));
        }
        if let Some(shift) = self.shift {
            entries.push(("shift".to_owned(), shift.to_value()));
        }
        Value::Table(entries)
    }

    fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Self> {
        read_table(node, cx, |table, cx| {
            let stages = table.optional("stages", cx, read_stages);
            let default_stage = table.optional("default_stage", cx, u8::from_node);
            let shift = table.optional("shift", cx, u16::from_node);
            Some(Dpi {
                stages: stages?.unwrap_or_default(),
                default_stage: default_stage?,
                shift: shift?,
            })
        })
    }
}

/// A stage's number: digits with no leading zero, from 1 to 255.
fn stage_number(key: &str) -> Option<u8> {
    let plain = key.bytes().all(|b| b.is_ascii_digit()) && !key.starts_with('0');
    if plain { key.parse().ok() } else { None }
}

fn read_stages(node: &Node, cx: &mut ReadCx) -> Option<BTreeMap<u8, u16>> {
    let entries = read_map(node, cx, |key, value, cx| {
        let stage = stage_number(&key.name);
        if stage.is_none() {
            cx.error(&key.span, STAGE_RULE);
        }
        let dpi = u16::from_node(value, cx);
        Some((stage?, dpi?))
    })?;
    Some(entries.into_iter().collect())
}

impl FileType for MouseSettings {
    fn shape() -> Shape {
        Shape::Named("MouseSettings", || {
            Shape::Table(TableShape {
                fields: vec![
                    Field {
                        name: "dpi",
                        doc: DPI_DOC.to_owned(),
                        shape: Dpi::shape(),
                        presence: Presence::Default(Dpi::default().to_value()),
                        labels: Labels::default(),
                        layout: Layout::Auto,
                    },
                    Field {
                        name: "report_rate",
                        doc: REPORT_RATE_DOC.to_owned(),
                        shape: u16::shape(),
                        presence: Presence::Optional,
                        labels: Labels::default(),
                        layout: Layout::Auto,
                    },
                    Field {
                        name: "lighting_off",
                        doc: LIGHTING_OFF_DOC.to_owned(),
                        shape: bool::shape(),
                        presence: Presence::Optional,
                        labels: Labels::default(),
                        layout: Layout::Auto,
                    },
                    Field {
                        name: "lighting",
                        doc: LIGHTING_DOC.to_owned(),
                        shape: map(KeyRule::ID, Lighting::shape()),
                        presence: Presence::Default(Value::Table(Vec::new())),
                        labels: Labels::default(),
                        layout: Layout::Auto,
                    },
                    Field {
                        name: "buttons",
                        doc: BUTTONS_DOC.to_owned(),
                        shape: buttons_shape(),
                        presence: Presence::Default(Value::Table(Vec::new())),
                        labels: Labels::default(),
                        layout: Layout::Auto,
                    },
                    Field {
                        name: "gshift",
                        doc: GSHIFT_DOC.to_owned(),
                        shape: buttons_shape(),
                        presence: Presence::Default(Value::Table(Vec::new())),
                        labels: Labels::default(),
                        layout: Layout::Auto,
                    },
                ],
                ..TableShape::default()
            })
        })
    }

    fn to_value(&self) -> Value {
        let mut entries = vec![("dpi".to_owned(), self.dpi.to_value())];
        if let Some(rate) = self.report_rate {
            entries.push(("report_rate".to_owned(), rate.to_value()));
        }
        if let Some(off) = self.lighting_off {
            entries.push(("lighting_off".to_owned(), off.to_value()));
        }
        let lighting: Vec<_> = self
            .lighting
            .iter()
            .map(|(zone, light)| (zone.clone(), light.to_value()))
            .collect();
        entries.push(("lighting".to_owned(), Value::Table(lighting)));
        entries.push(("buttons".to_owned(), buttons_value(&self.buttons)));
        entries.push(("gshift".to_owned(), buttons_value(&self.gshift)));
        Value::Table(entries)
    }

    fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Self> {
        read_table(node, cx, |table, cx| {
            let dpi = table.optional("dpi", cx, Dpi::from_node);
            let report_rate = table.optional("report_rate", cx, u16::from_node);
            let lighting_off = table.optional("lighting_off", cx, bool::from_node);
            let lighting = table.optional("lighting", cx, |node, cx| {
                read_id_map(node, cx, Lighting::from_node)
            });
            let buttons = table.optional("buttons", cx, read_buttons);
            let gshift = table.optional("gshift", cx, read_buttons);
            Some(MouseSettings {
                dpi: dpi?.unwrap_or_default(),
                report_rate: report_rate?,
                lighting_off: lighting_off?,
                lighting: lighting?.unwrap_or_default(),
                buttons: buttons?.unwrap_or_default(),
                gshift: gshift?.unwrap_or_default(),
            })
        })
    }
}

fn buttons_shape() -> Shape {
    map(BUTTON, ButtonAction::shape())
}

fn buttons_value(buttons: &BTreeMap<String, ButtonAction>) -> Value {
    let entries = buttons
        .iter()
        .map(|(name, action)| (name.clone(), action.to_value()));
    Value::Table(entries.collect())
}

impl FileType for Lighting {
    fn shape() -> Shape {
        Shape::Named("Lighting", || {
            let optional = |name, doc: &str, shape| Field {
                name,
                doc: doc.to_owned(),
                shape,
                presence: Presence::Optional,
                labels: Labels::default(),
                layout: Layout::Auto,
            };
            Shape::Table(TableShape {
                fields: vec![
                    Field {
                        name: "effect",
                        doc: EFFECT_DOC.to_owned(),
                        shape: Shape::Choice {
                            choices: vec![
                                ("off", "No light.".to_owned()),
                                ("fixed", "One colour, always on.".to_owned()),
                                ("cycle", "Through all the colours.".to_owned()),
                                ("breathing", "One colour fading in and out.".to_owned()),
                            ],
                            ignore_case: false,
                        },
                        presence: Presence::Required,
                        labels: Labels::default(),
                        layout: Layout::Auto,
                    },
                    optional(
                        "rgb",
                        RGB_DOC,
                        Shape::Str(StrRule::checked(StrCheck::HEX_COLOR)),
                    ),
                    optional(
                        "period_ms",
                        PERIOD_DOC,
                        Values::<u16>::shape(&LIGHTING_PERIOD_MS),
                    ),
                    optional(
                        "brightness",
                        BRIGHTNESS_DOC,
                        Values::<u8>::shape(&LIGHTING_BRIGHTNESS),
                    ),
                ],
                ..TableShape::default()
            })
        })
    }

    fn to_value(&self) -> Value {
        let (effect, rgb, period_ms, brightness) = match *self {
            Lighting::Off => ("off", None, None, None),
            // Full brightness is what a `fixed` light has without the key, so it isn't written.
            Lighting::Fixed { rgb, brightness } => (
                "fixed",
                Some(rgb),
                None,
                Some(brightness).filter(|&b| b != LIGHTING_FULL),
            ),
            Lighting::Cycle {
                period_ms,
                brightness,
            } => ("cycle", None, Some(period_ms), Some(brightness)),
            Lighting::Breathing {
                rgb,
                period_ms,
                brightness,
            } => ("breathing", Some(rgb), Some(period_ms), Some(brightness)),
        };
        let mut entries = vec![("effect".to_owned(), Value::Str(effect.to_owned()))];
        if let Some(rgb) = rgb {
            entries.push(("rgb".to_owned(), Value::Str(rgb_text(rgb))));
        }
        if let Some(period_ms) = period_ms {
            entries.push(("period_ms".to_owned(), period_ms.to_value()));
        }
        if let Some(brightness) = brightness {
            entries.push(("brightness".to_owned(), brightness.to_value()));
        }
        Value::Table(entries)
    }

    fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Self> {
        read_table(node, cx, |table, cx| {
            let choices = ["off", "fixed", "cycle", "breathing"].map(|e| (e, e));
            let effect = table.required("effect", cx, |node, cx| read_choice(node, cx, choices));
            // `None` for a missing or bad value; the bad one is already reported
            let colour = matches!(effect, Some("fixed" | "breathing"));
            let timed = matches!(effect, Some("cycle" | "breathing"));
            let mut field = |key: &'static str, wanted: bool, why: &str| {
                let node = table.get(key);
                match node {
                    Some(node) if effect.is_some() && !wanted => {
                        cx.within(Seg::Key(key.to_owned()), |cx| cx.error(&node.span, why));
                    }
                    None if wanted => table.missing(key, cx, format!("missing `{key}`")),
                    _ => {}
                }
                node
            };
            let rgb = field("rgb", colour, "only `fixed` and `breathing` have an `rgb`");
            let period = field(
                "period_ms",
                timed,
                "only `cycle` and `breathing` have a `period_ms`",
            );
            // A `fixed` light may leave it out.
            let brightness = match effect {
                Some("fixed") => table.get("brightness"),
                _ => field(
                    "brightness",
                    timed,
                    "only `fixed`, `cycle` and `breathing` have a `brightness`",
                ),
            };
            let rgb = rgb.and_then(|node| {
                cx.within(Seg::Key("rgb".to_owned()), |cx| {
                    parse_str(node, cx, RGB_RULE, parse_rgb)
                })
            });
            let period_ms: Option<u16> = period.and_then(|node| {
                cx.within(Seg::Key("period_ms".to_owned()), |cx| {
                    LIGHTING_PERIOD_MS.read(node, cx)
                })
            });
            let brightness: Option<u8> = brightness.and_then(|node| {
                cx.within(Seg::Key("brightness".to_owned()), |cx| {
                    LIGHTING_BRIGHTNESS.read(node, cx)
                })
            });
            match effect? {
                "off" => Some(Lighting::Off),
                "fixed" => Some(Lighting::Fixed {
                    rgb: rgb?,
                    // Left out is full; one that's there but bad is already reported.
                    brightness: match table.get("brightness") {
                        Some(_) => brightness?,
                        None => LIGHTING_FULL,
                    },
                }),
                "cycle" => Some(Lighting::Cycle {
                    period_ms: period_ms?,
                    brightness: brightness?,
                }),
                _ => Some(Lighting::Breathing {
                    rgb: rgb?,
                    period_ms: period_ms?,
                    brightness: brightness?,
                }),
            }
        })
    }
}

/// A colour as #rrggbb, with either case of hex digit.
fn parse_rgb(text: &str) -> Option<[u8; 3]> {
    let hex = text.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?])
}

fn rgb_text(rgb: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])
}

/// Reads a table keyed by ids, such as a mouse's zones, with `read` for each value. A key that
/// isn't an id is an error.
pub fn read_id_map<T>(
    node: &Node,
    cx: &mut ReadCx,
    read: fn(&Node, &mut ReadCx) -> Option<T>,
) -> Option<BTreeMap<String, T>> {
    let entries = read_map(node, cx, |key, value, cx| {
        let id = if (KeyRule::ID.value_for)(&key.name, &Shape::Bool).is_some() {
            Some(key.name.clone())
        } else {
            cx.error(&key.span, KeyRule::ID.rule);
            None
        };
        let value = read(value, cx);
        Some((id?, value?))
    })?;
    Some(entries.into_iter().collect())
}

// ---- Buttons, steps and macros ----

const BUTTON_RULE: &str = "not a button: use g1 to g16";
const NAME_RULE: &str = "not a macro name: use 1 to 64 characters, not all spaces";
const SEQUENCE_RULE: &str = "a `sequence` has `press`, `hold` and `release`, not `steps`";

const MOUSE_BUTTONS: [(&str, &str); 5] = [
    ("left", "The left button."),
    ("right", "The right button."),
    ("middle", "The middle button (wheel click)."),
    ("back", "The back button."),
    ("forward", "The forward button."),
];
const DPI_ACTIONS: [(&str, &str); 5] = [
    ("shift", "The shift DPI while held."),
    ("next", "The next stage, stopping at the last."),
    ("previous", "The previous stage, stopping at the first."),
    ("cycle", "The next stage, after the last the first."),
    ("default", "The default stage."),
];
const TILTS: [(&str, &str); 2] = [("left", "Scrolls left."), ("right", "Scrolls right.")];
const KINDS: [(&str, &str); 4] = [
    ("once", "Runs `steps` once per press."),
    (
        "while_held",
        "Runs `steps`, then again while the button is held.",
    ),
    ("toggle", "A press starts repeating `steps`."),
    (
        "sequence",
        "`press` once, `hold` repeated while held, `release` on release.",
    ),
];

fn choice(entries: &[(&'static str, &str)]) -> Shape {
    let entries = entries.iter().map(|(name, doc)| (*name, (*doc).to_owned()));
    Shape::Choice {
        choices: entries.collect(),
        ignore_case: false,
    }
}

fn read_in(node: &Node, cx: &mut ReadCx, entries: &[(&'static str, &str)]) -> Option<Value> {
    let names = entries.iter().map(|(name, _)| (*name, *name));
    read_choice(node, cx, names).map(|name| Value::Str(name.to_owned()))
}

/// A table of fields, each optional, of which a value has exactly one.
fn one_of(fields: &[(&'static str, &str, Shape)]) -> Shape {
    let field = |(name, doc, shape): &(&'static str, &str, Shape)| Field {
        name,
        doc: (*doc).to_owned(),
        shape: shape.clone(),
        presence: Presence::Optional,
        labels: Labels::default(),
        layout: Layout::Auto,
    };
    Shape::Table(TableShape {
        fields: fields.iter().map(field).collect(),
        ..TableShape::default()
    })
}

/// The only key of a table, and its value. `what` is "a button" or "a step".
fn only_key<'a>(node: &'a Node, cx: &mut ReadCx, what: &str) -> Option<(&'a NodeKey, &'a Node)> {
    let NodeKind::Table(entries) = &node.kind else {
        cx.wrong_type(node, "a table");
        return None;
    };
    if let [(key, value)] = &entries[..] {
        return Some((key, value));
    }
    cx.error(&node.span, format!("{what} is one table with one key"));
    None
}

fn unknown_key(key: &NodeKey, cx: &mut ReadCx, what: &str, names: &[&str]) {
    let message = match closest_name(&key.name, names.iter().copied()) {
        Some(name) => format!("unknown {what}; did you mean `{name}`?"),
        None => format!("unknown {what}; use one of `{}`", names.join("`, `")),
    };
    cx.error(&key.span, message);
}

/// A macro's name is what the window shows, so any short text on one line.
fn is_macro_name(name: &str) -> bool {
    !name.trim().is_empty() && name.chars().count() <= 64 && !name.chars().any(char::is_control)
}

fn read_macro_name(node: &Node, cx: &mut ReadCx) -> Option<Value> {
    parse_str(node, cx, NAME_RULE, |name| {
        is_macro_name(name).then(|| Value::Str(name.to_owned()))
    })
}

fn read_text(node: &Node, cx: &mut ReadCx) -> Option<Value> {
    String::from_node(node, cx).map(Value::Str)
}

pub fn read_macros(node: &Node, cx: &mut ReadCx) -> Option<BTreeMap<String, MacroDef>> {
    let entries = read_map(node, cx, |key, value, cx| {
        let name = is_macro_name(&key.name).then(|| key.name.clone());
        if name.is_none() {
            cx.error(&key.span, NAME_RULE);
        }
        let def = MacroDef::from_node(value, cx);
        Some((name?, def?))
    })?;
    Some(entries.into_iter().collect())
}

fn one(key: &str, value: Value) -> Value {
    Value::Table(vec![(key.to_owned(), value)])
}

const ACTIONS: [&str; 9] = [
    "mouse", "key", "media", "dpi", "profile", "macro", "stop", "tilt", "gshift",
];

impl FileType for ButtonAction {
    fn shape() -> Shape {
        Shape::Named("ButtonAction", || {
            Shape::OneOf(vec![
                Shape::Choice {
                    choices: vec![
                        ("off", "Does nothing.".to_owned()),
                        ("battery", "Shows the battery level.".to_owned()),
                    ],
                    ignore_case: false,
                },
                one_of(&[
                    (
                        "mouse",
                        "Acts as this mouse button.",
                        choice(&MOUSE_BUTTONS),
                    ),
                    ("key", "Presses keys.", Shape::Str(StrRule::ANY)),
                    ("media", "Presses a media key.", Shape::Str(StrRule::ANY)),
                    ("dpi", "Changes the DPI stage.", choice(&DPI_ACTIONS)),
                    (
                        "profile",
                        "Switches profile.",
                        Shape::Str(StrRule::checked(StrCheck::ID)),
                    ),
                    (
                        "macro",
                        "Runs the macro with this name.",
                        Shape::Str(StrRule::ANY),
                    ),
                    (
                        "stop",
                        "Stops the macro with this name.",
                        Shape::Str(StrRule::ANY),
                    ),
                    ("tilt", "Scrolls sideways while held.", choice(&TILTS)),
                    ("gshift", "`true`: G-Shift while held.", Shape::Bool),
                ]),
            ])
        })
    }

    fn to_value(&self) -> Value {
        match self {
            ButtonAction::Off => Value::Str("off".to_owned()),
            ButtonAction::Battery => Value::Str("battery".to_owned()),
            ButtonAction::Do(key, value) => one(key, value.clone()),
        }
    }

    fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Self> {
        if let NodeKind::Str(_) = node.kind {
            return read_choice(
                node,
                cx,
                [
                    ("off", ButtonAction::Off),
                    ("battery", ButtonAction::Battery),
                ],
            );
        }
        if !matches!(node.kind, NodeKind::Table(_)) {
            cx.wrong_type(node, "`\"off\"`, `\"battery\"` or a table");
            return None;
        }
        let (key, value) = only_key(node, cx, "a button")?;
        let read = cx.within(Seg::Key(key.name.clone()), |cx| match key.name.as_str() {
            "mouse" => read_in(value, cx, &MOUSE_BUTTONS),
            "dpi" => read_in(value, cx, &DPI_ACTIONS),
            "tilt" => read_in(value, cx, &TILTS),
            "key" | "media" | "profile" => read_text(value, cx),
            "macro" | "stop" => read_macro_name(value, cx),
            "gshift" => {
                let on = bool::from_node(value, cx)?;
                if !on {
                    cx.error(&value.span, "`gshift` can only be `true`");
                }
                on.then_some(Value::Bool(true))
            }
            _ => {
                unknown_key(key, cx, "action", &ACTIONS);
                None
            }
        });
        read.map(|value| ButtonAction::Do(key.name.clone(), value))
    }
}

const STEPS: [&str; 7] = ["tap", "down", "up", "wait", "text", "click", "media"];

impl FileType for Step {
    fn shape() -> Shape {
        Shape::Named("Step", || {
            one_of(&[
                (
                    "tap",
                    "Presses and releases keys.",
                    Shape::Str(StrRule::ANY),
                ),
                (
                    "down",
                    "Presses keys and keeps them down.",
                    Shape::Str(StrRule::ANY),
                ),
                ("up", "Releases keys.", Shape::Str(StrRule::ANY)),
                ("wait", "Waits this many milliseconds.", u16::shape()),
                ("text", "Types this text.", Shape::Str(StrRule::ANY)),
                ("click", "Clicks this mouse button.", choice(&MOUSE_BUTTONS)),
                ("media", "Presses a media key.", Shape::Str(StrRule::ANY)),
            ])
        })
    }

    fn to_value(&self) -> Value {
        one(&self.0, self.1.clone())
    }

    fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Self> {
        let (key, value) = only_key(node, cx, "a step")?;
        let read = cx.within(Seg::Key(key.name.clone()), |cx| match key.name.as_str() {
            "tap" | "down" | "up" | "text" | "media" => read_text(value, cx),
            "wait" => u16::from_node(value, cx).map(|ms| Value::Int(ms.into())),
            "click" => read_in(value, cx, &MOUSE_BUTTONS),
            _ => {
                unknown_key(key, cx, "step", &STEPS);
                None
            }
        });
        read.map(|value| Step(key.name.clone(), value))
    }
}

/// Makes a macro of this kind from its `steps`; `None` for a `sequence`, which has three lists.
type Make = Option<fn(Vec<Step>) -> MacroDef>;

impl FileType for MacroDef {
    fn shape() -> Shape {
        // A table like `Lighting`, not `Shape::Tagged`: a patch can then change a macro's kind.
        Shape::Named("MacroDef", || {
            let steps = |name, doc: &str| Field {
                name,
                doc: doc.to_owned(),
                shape: Vec::<Step>::shape(),
                presence: Presence::Optional,
                labels: Labels::default(),
                layout: Layout::Auto,
            };
            Shape::Table(TableShape {
                fields: vec![
                    Field {
                        name: "kind",
                        doc: "How the macro runs.".to_owned(),
                        shape: choice(&KINDS),
                        presence: Presence::Required,
                        labels: Labels::default(),
                        layout: Layout::Auto,
                    },
                    steps(
                        "steps",
                        "The steps of a macro that isn't a `sequence`, in order.",
                    ),
                    steps("press", "A `sequence`'s steps run once on press."),
                    steps("hold", "A `sequence`'s steps repeated while held."),
                    steps("release", "A `sequence`'s steps run once on release."),
                ],
                ..TableShape::default()
            })
        })
    }

    fn to_value(&self) -> Value {
        let (kind, lists) = match self {
            MacroDef::Once { steps } => ("once", vec![("steps", steps)]),
            MacroDef::WhileHeld { steps } => ("while_held", vec![("steps", steps)]),
            MacroDef::Toggle { steps } => ("toggle", vec![("steps", steps)]),
            MacroDef::Sequence {
                press,
                hold,
                release,
            } => (
                "sequence",
                vec![("press", press), ("hold", hold), ("release", release)],
            ),
        };
        let mut entries = vec![("kind".to_owned(), Value::Str(kind.to_owned()))];
        entries.extend(lists.into_iter().map(|(k, v)| (k.to_owned(), v.to_value())));
        Value::Table(entries)
    }

    fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Self> {
        read_table(node, cx, |table, cx| {
            let kinds: [(&str, Make); 4] = [
                ("once", Some(|steps| MacroDef::Once { steps })),
                ("while_held", Some(|steps| MacroDef::WhileHeld { steps })),
                ("toggle", Some(|steps| MacroDef::Toggle { steps })),
                ("sequence", None),
            ];
            if let Some(make) = table.tag("kind", cx, kinds)? {
                return table
                    .required("steps", cx, Vec::<Step>::from_node)
                    .map(make);
            }
            let stray = table.get("steps");
            if let Some(node) = stray {
                let seg = Seg::Key("steps".to_owned());
                cx.within(seg, |cx| cx.error(&node.span, SEQUENCE_RULE));
            }
            let press = table.optional("press", cx, Vec::<Step>::from_node);
            let hold = table.optional("hold", cx, Vec::<Step>::from_node);
            let release = table.optional("release", cx, Vec::<Step>::from_node);
            let sequence = MacroDef::Sequence {
                press: press?.unwrap_or_default(),
                hold: hold?.unwrap_or_default(),
                release: release?.unwrap_or_default(),
            };
            stray.is_none().then_some(sequence)
        })
    }
}

/// A button's number from its name, written only as `g1` to `g16`.
fn button_key(name: &str) -> Option<u8> {
    let n: u8 = name.strip_prefix('g')?.parse().ok()?;
    ((1..=16).contains(&n) && format!("g{n}") == name).then_some(n)
}

/// Reads a table of buttons by name, `g1` to `g16`. Another name is an error.
fn read_buttons(node: &Node, cx: &mut ReadCx) -> Option<BTreeMap<String, ButtonAction>> {
    let entries = read_map(node, cx, |key, value, cx| {
        let name = button_key(&key.name).map(|_| key.name.clone());
        if name.is_none() {
            cx.error(&key.span, BUTTON_RULE);
        }
        let action = ButtonAction::from_node(value, cx);
        Some((name?, action?))
    })?;
    Some(entries.into_iter().collect())
}

// ---- Settings ----

/// Everything in the settings file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    pub app: AppSettings,
    pub daemon: DaemonSettings,
    pub gui: GuiSettings,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AppSettings {
    pub auto_switch: bool,
    pub pinned: Option<String>,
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
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
pub struct DaemonSettings {
    /// How long an app must stay in front before its profile takes over, in milliseconds.
    pub switch_delay_ms: u32,
    /// Apps that never change the active profile.
    pub never_switch_apps: Vec<String>,
    /// What a profile switch does to the DPI.
    pub dpi_on_switch: DpiOnSwitch,
    /// The battery percentage to warn at.
    pub battery_warn_percent: u8,
    /// How often the battery is read, in minutes.
    pub battery_poll_minutes: u16,
    /// Whether to quit another program when this one starts.
    pub quit_other_on_start: bool,
    /// Whether the mouse's DPI lights show the DPI stage.
    pub dpi_lights: bool,
    /// Whether the lights go out while the computer is locked or asleep.
    pub lights_off_on_lock: bool,
    /// A config file is backed up before a change at most this often, in minutes.
    pub backup_minutes: u16,
    /// How many of those backups are kept for each file.
    pub backup_keep: u16,
    /// What gets logged.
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
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "json-schema", derive(schemars::JsonSchema))]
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(
    feature = "json-schema",
    derive(schemars::JsonSchema),
    schemars(rename_all = "snake_case")
)]
pub enum IconStyle {
    /// Material Symbols.
    Material,
    /// Lucide.
    Lucide,
}

/// How the window switches between devices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(
    feature = "json-schema",
    derive(schemars::JsonSchema),
    schemars(rename_all = "snake_case")
)]
pub enum DeviceSwitcher {
    /// By how many devices there are.
    Automatic,
    /// A rail of devices.
    Rail,
    /// A dropdown.
    Dropdown,
}

/// What a profile switch does to the DPI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(
    feature = "json-schema",
    derive(schemars::JsonSchema),
    schemars(rename_all = "snake_case")
)]
pub enum DpiOnSwitch {
    /// Go to the new profile's default stage.
    JumpToDefault,
    /// Stay at the same place in the stages.
    KeepStage,
}

/// The settings as they're in the settings file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SettingsFile(pub Settings);

const GUI_DOC: &str = "How the window looks.";

const LOG_LEVELS: [&str; 6] = ["off", "error", "warn", "info", "debug", "trace"];

/// One of [`LOG_LEVELS`].
pub struct LogLevel;

impl Values<String> for LogLevel {
    fn shape(&self) -> Shape {
        Shape::Choice {
            choices: LOG_LEVELS.map(|l| (l, format!("Log `{l}`."))).to_vec(),
            ignore_case: false,
        }
    }

    fn read(&self, node: &Node, cx: &mut ReadCx) -> Option<String> {
        read_choice(node, cx, LOG_LEVELS.map(|l| (l, l.to_owned())))
    }
}

file_enum!(DpiOnSwitch { JumpToDefault => "jump_to_default", KeepStage => "keep_stage" });
file_enum!(IconStyle { Material => "material", Lucide => "lucide" });
file_enum!(DeviceSwitcher { Automatic => "automatic", Rail => "rail", Dropdown => "dropdown" });

file_struct!(DaemonSettings, default = DaemonSettings::default(), {
    switch_delay_ms in 0..=5000,
    never_switch_apps,
    dpi_on_switch,
    battery_warn_percent in 1..=50,
    battery_poll_minutes in 1..=1440,
    quit_other_on_start,
    dpi_lights,
    lights_off_on_lock,
    backup_minutes in 1..=1440,
    backup_keep in 1..=200,
    log_level in LogLevel,
});

file_struct!(GuiSettings, default = GuiSettings::default(), {
    device_switcher,
    theme,
    icons,
    notice_on_switch,
});

const AUTO_SWITCH_SETTING_DOC: &str = "Whether the app switches profiles by itself.";
const PINNED_DOC: &str = "The profile to use all the time. Left out, none is pinned.";
const LIGHTING_LOCK_DOC: &str = "The profile whose lighting is kept. Left out, none is locked.";

impl FileType for SettingsFile {
    fn shape() -> Shape {
        Shape::Named("SettingsFile", || {
            let mut fields = vec![
                Field {
                    name: "auto_switch",
                    doc: AUTO_SWITCH_SETTING_DOC.to_owned(),
                    shape: bool::shape(),
                    presence: Presence::Default(Value::Bool(true)),
                    labels: Labels::default(),
                    layout: Layout::Auto,
                },
                Field {
                    name: "pinned",
                    doc: PINNED_DOC.to_owned(),
                    shape: id_shape(),
                    presence: Presence::Optional,
                    labels: Labels::default(),
                    layout: Layout::Auto,
                },
                Field {
                    name: "lighting_lock",
                    doc: LIGHTING_LOCK_DOC.to_owned(),
                    shape: id_shape(),
                    presence: Presence::Optional,
                    labels: Labels::default(),
                    layout: Layout::Auto,
                },
            ];
            fields.extend(DaemonSettings::fields());
            fields.push(Field {
                name: "gui",
                doc: GUI_DOC.to_owned(),
                shape: GuiSettings::shape(),
                presence: Presence::Default(GuiSettings::default().to_value()),
                labels: Labels::default(),
                layout: Layout::Auto,
            });
            Shape::Table(TableShape {
                fields,
                ..TableShape::default()
            })
        })
    }

    fn to_value(&self) -> Value {
        let settings = &self.0.app;
        let mut entries = vec![("auto_switch".to_owned(), settings.auto_switch.to_value())];
        if let Some(pinned) = &settings.pinned {
            entries.push(("pinned".to_owned(), pinned.to_value()));
        }
        if let Some(lighting_lock) = &settings.lighting_lock {
            entries.push(("lighting_lock".to_owned(), lighting_lock.to_value()));
        }
        self.0.daemon.write_fields(&mut entries);
        entries.push(("gui".to_owned(), self.0.gui.to_value()));
        Value::Table(entries)
    }

    fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Self> {
        read_table(node, cx, |table, cx| {
            let auto_switch = table.optional("auto_switch", cx, bool::from_node);
            let pinned = table.optional("pinned", cx, read_id);
            let lighting_lock = table.optional("lighting_lock", cx, read_id);
            let daemon = DaemonSettings::read_fields(table, cx);
            let gui = table.optional("gui", cx, GuiSettings::from_node);
            Some(SettingsFile(Settings {
                app: AppSettings {
                    auto_switch: auto_switch?.unwrap_or(true),
                    pinned: pinned?,
                    lighting_lock: lighting_lock?,
                },
                daemon: daemon?,
                gui: gui?.unwrap_or_default(),
            }))
        })
    }
}

impl ConfigFile for SettingsFile {
    const VERSION: Option<i64> = Some(1);
}
