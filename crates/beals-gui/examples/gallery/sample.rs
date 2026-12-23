//! The settings that the gallery shows: every shape, hint and named control. The test of the gallery draws them too.

use std::collections::BTreeMap;

use beals_config::{
    ConfigFile, FileType, KeyRule, MapOptions, Node, ReadCx, Shape, Value, read_map,
};
use beals_gui::settings::{Controls, key_path};
use gpui_kit::component::button::Button;
use gpui_kit::component::rating::Rating;
use gpui_kit::component::{ActiveTheme, Selectable, StyledExt, h_flex};
use gpui_kit::{ParentElement, SharedString, Styled, div};

/// The file that the gallery starts with.
pub const START: &str = r##"# The gallery's settings. Change them in the window and see that these comments stay.

# Runs when the app has started.
on_start = { action = "mute" }

[general]
start_with_system = true
delay = 150 # before the window shows
language = "german"
days = ["monday", "friday"]

[look]
# "system" follows the desktop.
theme = "system"
accent = "#3b82f6"
opacity = 0.9
columns = 2
stars = 4

[look.text]
size = 15

[look.window]
size = [1024, 768] # width and height

[account]
name = "desk"
words = ["work", "home"]
ports = [80, 443]

[[profiles]]
id = "work"
purpose = "At work"
enabled = true

# The rules of a profile are a list inside it.
[[profiles.rules]]
name = "Mail"
weight = 3

[[profiles]]
id = "home"
purpose = "At home"

[[actions]]
action = "open"
target = "https://example.org"

[[actions]]
action = "wait"
time = 500 # half a second

[sound.volumes]
music = 60
calls = 90
"##;

#[derive(Clone, Debug, Default, PartialEq, FileType)]
pub struct Sample {
    /// How the app starts and what it speaks.
    #[file(icon = "settings")]
    general: General,
    /// Colours, text and the window. The pane beside it follows what is changed.
    #[file(title = "Appearance", icon = "palette")]
    look: Look,
    /// Who you are, and where to connect.
    #[file(icon = "user")]
    account: Account,
    /// A list whose items have ids, and a list inside each.
    #[file(group = "Profiles", item_title = "purpose")]
    profiles: Vec<Profile>,
    /// What to do, one after the other.
    #[file(group = "Automation")]
    actions: Vec<Action>,
    /// One action, or none.
    on_start: Option<Action>,
    /// How loud each thing is.
    #[file(icon = "bell")]
    sound: Sound,
}

impl ConfigFile for Sample {}

#[derive(Clone, Debug, Default, PartialEq, FileType)]
struct General {
    /// Starts when you sign in.
    #[file(keywords("boot", "autostart"))]
    start_with_system: bool,
    /// Left unset, the system decides.
    check_updates: Option<bool>,
    /// How long to wait before the window shows.
    #[file(range = 0..=5000, unit = "ms", step = 50)]
    delay: u32,
    /// The language of the app.
    language: Language,
    /// The days it is active on.
    days: Vec<Day>,
    /// What to call this computer.
    #[file(placeholder = "Not set")]
    nickname: Option<String>,
    /// How much goes to the log.
    #[file(advanced, range = 0..=5)]
    log_level: u8,
    /// Kept by the app. It is in the file, but on no page.
    #[file(hidden)]
    times_opened: u32,
}

#[derive(Clone, Debug, Default, PartialEq, FileType)]
enum Language {
    /// English.
    #[default]
    English,
    /// Deutsch.
    German,
    /// Français.
    French,
}

#[derive(Clone, Debug, Default, PartialEq, FileType)]
enum Day {
    /// Monday.
    #[default]
    Monday,
    /// Tuesday.
    Tuesday,
    /// Wednesday.
    Wednesday,
    /// Thursday.
    Thursday,
    /// Friday.
    Friday,
    /// Saturday.
    Saturday,
    /// Sunday.
    Sunday,
}

#[derive(Clone, Debug, Default, PartialEq, FileType)]
struct Look {
    /// Light or dark.
    #[file(custom = "segmented")]
    theme: Appearance,
    /// The colour of what stands out.
    #[file(custom = "colour", placeholder = "#rrggbb")]
    accent: String,
    /// How solid the window is.
    #[file(custom = "slider", range = 0.0..=1.0, step = 0.05)]
    opacity: f32,
    /// How many columns the window has, or 0 to leave that to the app, which draws this control itself.
    #[file(range = 0..=4)]
    columns: u8,
    /// A control that the app has under a name of its own.
    #[file(custom = "stars", range = 0..=5)]
    stars: u8,
    /// The letters in the window.
    #[file(icon = "a-large-small")]
    text: TextLook,
    /// The window itself.
    #[file(icon = "frame")]
    window: WindowLook,
}

#[derive(Clone, Debug, Default, PartialEq, FileType)]
enum Appearance {
    /// As the desktop.
    #[default]
    System,
    /// Dark on light.
    Light,
    /// Light on dark.
    Dark,
}

#[derive(Clone, Debug, Default, PartialEq, FileType)]
struct TextLook {
    /// The family of the letters.
    #[file(group = "Font", placeholder = "The system's")]
    family: String,
    /// Their size.
    #[file(range = 0..=40, unit = "px")]
    size: u8,
    /// How much larger everything is drawn.
    #[file(group = "Scaling")]
    zoom: f32,
}

#[derive(Clone, Debug, PartialEq, FileType)]
struct WindowLook {
    /// Width and height. A fixed pair has no control: it is edited in the file.
    #[file(fixed)]
    size: Vec<u32>,
    /// Opens where it was closed.
    remember: bool,
}

impl Default for WindowLook {
    fn default() -> Self {
        WindowLook {
            size: vec![800, 600],
            remember: false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, FileType)]
struct Account {
    /// The name that others see.
    #[file(placeholder = "Your name")]
    name: String,
    /// Only hidden while you type: it is in the file like any other text. A real secret belongs elsewhere.
    #[file(custom = "password")]
    password: String,
    /// Sent along with each message.
    #[file(custom = "multiline")]
    signature: String,
    /// Words to watch for.
    words: Vec<String>,
    /// The ports to try, in turn.
    #[file(advanced)]
    ports: Vec<u16>,
}

#[derive(Clone, Debug, Default, PartialEq, FileType)]
#[file(id_key = "id")]
struct Profile {
    /// Other settings name the profile by it.
    #[file(required)]
    id: String,
    /// What it is for.
    purpose: String,
    /// Whether it is used.
    enabled: bool,
    /// What it does with what comes in.
    rules: Vec<Rule>,
}

#[derive(Clone, Debug, Default, PartialEq, FileType)]
struct Rule {
    /// What the rule is for.
    name: String,
    /// Heavier ones go first.
    #[file(range = 0..=10)]
    weight: u8,
}

#[derive(Clone, Debug, PartialEq, FileType)]
#[file(tag = "action")]
enum Action {
    /// Opens a program or a page.
    Open {
        /// What to open.
        #[file(placeholder = "A path or an address")]
        target: String,
    },
    /// Waits before the next one.
    Wait {
        /// How long.
        #[file(range = 0..=60_000, unit = "ms", step = 100)]
        time: u32,
    },
    /// Mutes the sound, or unmutes it.
    Mute,
}

#[derive(Clone, Debug, Default, PartialEq, FileType)]
struct Sound {
    /// A row for each, by name.
    volumes: Volumes,
}

/// The derive has no maps.
#[derive(Clone, Debug, Default, PartialEq)]
struct Volumes(BTreeMap<String, u8>);

impl FileType for Volumes {
    fn shape() -> Shape {
        Shape::Map {
            keys: KeyRule::ANY,
            value: Box::new(u8::shape()),
            options: MapOptions::default(),
        }
    }

    fn to_value(&self) -> Value {
        let entries = self.0.iter();
        Value::Table(
            entries
                .map(|(key, level)| (key.clone(), level.to_value()))
                .collect(),
        )
    }

    fn from_node(node: &Node, cx: &mut ReadCx) -> Option<Self> {
        let entries = read_map(node, cx, |key, value, cx| {
            Some((key.name.clone(), u8::from_node(value, cx)?))
        })?;
        Some(Volumes(entries.into_iter().collect()))
    }
}

/// What the app adds to the controls, and replaces.
pub fn controls() -> Controls {
    Controls::new()
        // Adds to the setting's own control: a button after it.
        .at("general.nickname", |field, window, cx| {
            let control = field.default_control(window, cx);
            let suggest = Button::new(field.id("suggest")).label("Suggest");
            let field = field.clone();
            let suggest = suggest.on_click(move |_, _, cx| field.write(&"Desk".to_owned(), cx));
            h_flex().gap_2().child(control).child(suggest)
        })
        // Replaces the control of one setting.
        .at("look.columns", |field, _, cx| {
            let chosen = field.read::<u8>(cx);
            h_flex().gap_1().children((1..=4_u8).map(|count| {
                let field = field.clone();
                Button::new(SharedString::from(format!("columns:{count}")))
                    .label(count.to_string())
                    .selected(chosen == Some(count))
                    .on_click(move |_, _, cx| field.write(&count, cx))
            }))
        })
        // The control of every setting with `custom = "stars"`.
        .named("stars", |field, _, cx| {
            let stars = field.read::<u8>(cx).unwrap_or_default();
            let rating = Rating::new(field.id("control"))
                .value(stars.into())
                .disabled(field.read_only(cx));
            let field = field.clone();
            rating.on_click(move |stars, _, cx| {
                field.write(&u8::try_from(*stars).unwrap_or_default(), cx);
            })
        })
        .beside("look", |form, _, cx| {
            let form = form.read(cx);
            let accent = match form.get(&key_path("look.accent")) {
                Some(Value::Str(accent)) => accent,
                _ => String::new(),
            };
            let text = format!("The accent is now: {accent}");
            div().text_sm().child(text)
        })
        .badge("group:Profiles", |form, _, cx| {
            let count = match form.read(cx).get(&key_path("profiles")) {
                Some(Value::List(profiles)) => profiles.len(),
                _ => 0,
            };
            let muted = cx.theme().muted_foreground;
            let count = div().text_xs().font_normal().child(count.to_string());
            count.text_color(muted)
        })
        .row("account", "token", "Access token", |_, cx| {
            let text = "Kept in the system's keyring, not in the file";
            let muted = cx.theme().muted_foreground;
            div().text_sm().text_color(muted).child(text)
        })
        .on_open_file(|path, _, _| println!("edit {path} in the file"))
}
