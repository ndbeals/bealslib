//! The six layout and map options, with test types shaped like a real app's files. The cases from
//! that app's tests keep their inputs and expected texts.

mod common;

use beals_config::{
    ConfigFile, Diagnostic, KeyPath, Parsed, PatchError, Seg, Severity, normalize, rebase,
};
use common::unit::*;

// ---- Helpers ----

/// The design's example, with comments.
fn device() -> String {
    normalize(include_str!("fixtures/device.toml")).into_owned()
}

fn read<T: ConfigFile>(text: &str) -> T {
    match T::read(text) {
        Ok(parsed) => parsed.value,
        Err(diagnostics) => panic!("{diagnostics:#?}\n{text}"),
    }
}

fn read_ok<T: ConfigFile>(text: &str) -> Parsed<T> {
    T::read(text).unwrap_or_else(|diagnostics| panic!("{diagnostics:#?}"))
}

fn read_err<T: ConfigFile + std::fmt::Debug>(text: &str) -> Vec<Diagnostic> {
    match T::read(text) {
        Err(diagnostics) => diagnostics,
        Ok(parsed) => panic!("read fine, with warnings {:?}", parsed.problems),
    }
}

/// The line and column of the first `needle` in `text`.
fn at(text: &str, needle: &str) -> (u32, u32) {
    position_of(text, text.find(needle).expect("the text has it"))
}

fn position_of(text: &str, offset: usize) -> (u32, u32) {
    let before = &text[..offset];
    let line = before.matches('\n').count() + 1;
    let column = before.chars().rev().take_while(|&c| c != '\n').count() + 1;
    (
        u32::try_from(line).unwrap_or(u32::MAX),
        u32::try_from(column).unwrap_or(u32::MAX),
    )
}

fn position(diagnostic: &Diagnostic) -> (u32, u32) {
    (diagnostic.line, diagnostic.column)
}

fn path(segs: &[&str]) -> KeyPath {
    let seg = |s: &&str| match s.parse() {
        Ok(i) => Seg::Index(i),
        Err(_) => Seg::Key((*s).to_owned()),
    };
    KeyPath(segs.iter().map(seg).collect())
}

fn try_change<T: ConfigFile>(
    text: &str,
    change: impl FnOnce(&mut T),
) -> Result<String, PatchError> {
    let mut file = read(text);
    change(&mut file);
    file.patch(text)
}

#[track_caller]
fn assert_text(actual: &str, expected: &str) {
    assert!(
        actual == expected,
        "---- got ----\n{actual}\n---- expected ----\n{expected}"
    );
}

/// Makes a change to the file in `text`, and checks that the result is `expected`.
#[track_caller]
fn assert_change<T: ConfigFile>(text: &str, change: impl FnOnce(&mut T), expected: &str) {
    match try_change(text, change) {
        Ok(actual) => assert_text(&actual, expected),
        Err(error) => panic!("{error:?}\n{text}"),
    }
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

/// Changes the device file, which should only make these replacements in its text.
#[track_caller]
fn assert_device_change(change: impl FnOnce(&mut Profile), changes: &[(&str, &str)]) {
    let text = device();
    let expected = replaced(&text, changes);
    assert_change::<DeviceFile>(&text, |file| change(&mut file.profiles[0]), &expected);
}

fn control<'a>(profile: &'a mut Profile, name: &str) -> &'a mut Control {
    profile.controls.0.entry(name.to_owned()).or_default()
}

fn presses(profile: &mut Profile) -> &mut Vec<Button> {
    &mut control(profile, "k1").press.actions
}

fn steps(profile: &mut Profile) -> &mut Steps {
    let Dial::Steps(steps) = &mut control(profile, "k2").turn.actions[0];
    steps
}

/// A Mini's file whose only profile has these lines.
fn mini(profile: &str) -> String {
    format!(
        "version = 1\nmodel = \"mini\"\nname = \"Desk\"\n\n\
         [[profiles]]\nid = \"main\"\nname = \"Main\"\n{profile}"
    )
}

#[track_caller]
fn assert_mini_change(before: &str, change: impl FnOnce(&mut Profile), after: &str) {
    let change = |file: &mut DeviceFile| change(&mut file.profiles[0]);
    assert_change(&mini(before), change, &mini(after));
}

// ---- Missing means default, key order and fixed lists ----

#[test]
fn a_changed_value_changes_nothing_else() {
    assert_device_change(
        |profile| {
            profile.lighting.solid = "#ff0000".into();
            presses(profile)[0] = Button::Run(r"C:\tv.exe".into());
            steps(profile).per_turn = 12;
            steps(profile).up.actions[0] = media(MediaKey::Stop);
            control(profile, "k2").trim.0 = 96;
        },
        &[
            ("#8a5cff", "#ff0000"),
            (
                r#"'"C:\Program Files\PowerShell\7\pwsh.exe" -f "C:\scripts\tv_on.ps1"'"#,
                r"'C:\tv.exe'",
            ),
            ("steps_per_turn = 10,", "steps_per_turn = 12,"),
            ("\"next\"", "\"stop\""),
            ("[0, 96]", "[96, 96]"),
        ],
    );
}

#[test]
fn defaults_keep_their_lines_but_dont_get_new_ones() {
    // `up`'s only action, `trim` and `steps_per_turn` all go back to their defaults.
    assert_device_change(
        |profile| {
            steps(profile).per_turn = 20;
            steps(profile).up.actions[0] = media(MediaKey::default());
            control(profile, "k2").trim.1 = 100;
            control(profile, "k3");
        },
        &[
            ("steps_per_turn = 10,", "steps_per_turn = 20,"),
            ("\"next\"", "\"play_pause\""),
            ("[0, 96]", "[0, 100]"),
        ],
    );

    // Deleting a control sets it back to its defaults. One that's already default stays too.
    let text = mini(
        "is_main = true # the main one\n\n\
         [profiles.controls.k1]\npress = [] # nothing\n\n\
         [profiles.controls.k2]\nbutton_debounce_ms = 5 # fast\n\n\
         [[profiles]]\nid = \"second\"\nname = \"Second\"\nis_main = true # ignored\n",
    );
    let renamed = replaced(
        &text,
        &[("\"Second\"", "\"2nd\""), ("ms = 5 #", "ms = 50 #")],
    );
    assert_change::<DeviceFile>(
        &text,
        |file| {
            file.profiles[1].name = "2nd".into();
            file.profiles[0].controls.0.clear();
        },
        &renamed,
    );
}

#[test]
fn every_spelling_is_edited_in_place() {
    let change = |profile: &mut Profile| {
        control(profile, "k1").button_debounce_ms = 30;
        control(profile, "k2").trim.1 = 90;
        control(profile, "k2").button_debounce_ms = 20;
    };
    assert_mini_change(
        "controls.k2.trim = [0, 96] # cap it\nis_main = true\n",
        change,
        "controls.k1 = { button_debounce_ms = 30 }\n\
         controls.k2.trim = [0, 90] # cap it\n\
         controls.k2.button_debounce_ms = 20\nis_main = true\n",
    );
    assert_mini_change(
        "controls = { k2 = { trim = [0, 96] } } # cap it\n",
        change,
        "controls = { k1 = { button_debounce_ms = 30 }, \
         k2 = { trim = [0, 90], button_debounce_ms = 20 } } # cap it\n",
    );
    // Quoted keys, and actions as blocks.
    assert_mini_change(
        "\n[profiles.\"controls\".k2] # cap it\ntrim = [0, 96]\n\n\
         # skip\n[[profiles.\"controls\".k2.press]] # next\naction = \"media\"\nkey = \"next\"\n",
        |profile| {
            change(profile);
            let press = &mut control(profile, "k2").press.actions;
            press.insert(0, media(MediaKey::Stop));
        },
        "\n[profiles.\"controls\".k1]\nbutton_debounce_ms = 30\n\n\
         [profiles.\"controls\".k2] # cap it\ntrim = [0, 90]\nbutton_debounce_ms = 20\n\n\
         [[profiles.\"controls\".k2.press]]\naction = \"media\"\nkey = \"stop\"\n\n\
         # skip\n[[profiles.\"controls\".k2.press]] # next\naction = \"media\"\nkey = \"next\"\n",
    );
}

#[test]
fn new_things_go_after_the_nearest_earlier_one() {
    let turn = || {
        let mut steps = Steps::default();
        steps.up.actions.push(media(MediaKey::Next));
        steps.down.run = RunMode::Sequential;
        steps.down.actions = vec![media(MediaKey::Stop), media(MediaKey::Previous)];
        Dial::Steps(steps)
    };
    assert_device_change(
        |profile| {
            control(profile, "k1").button_debounce_ms = 30;
            control(profile, "k3").turn.actions.push(turn());
            control(profile, "k3")
                .press
                .actions
                .push(media(MediaKey::Mute));
            // Only what's changed is written, for only this light.
            let light = profile.lighting.custom.0.entry("k2".into()).or_default();
            light.color = "#00ff00".into();
            light.level_source = Some(LevelSource {
                app: "a.exe".into(),
            });
            profile.focus_back_on_lost = true;
        },
        &[
            (
                "# more later\n",
                "# more later\nfocus_back_on_lost = true\n",
            ),
            (
                "# purple\n",
                "# purple\n\n[profiles.lighting.custom.k2]\ncolor = \"#00ff00\"\n\
                 level_source = { app = \"a.exe\" }\n",
            ),
            (
                "# quiet lights\n]\n",
                "# quiet lights\n]\nbutton_debounce_ms = 30\n",
            ),
            (
                "# response = \"logarithmic\"\n",
                r#"# response = "logarithmic"

[profiles.controls.k3]
turn = [
  {
    action = "steps",
    up = [{ action = "media", key = "next" }],
    down = {
      run = "sequential",
      actions = [
        { action = "media", key = "stop" },
        { action = "media", key = "previous" },
      ],
    },
  },
]
press = [{ action = "media", key = "mute" }]
"#,
            ),
        ],
    );

    // Between other tables, before the first one, and in a table that gets its own header.
    assert_mini_change(
        "\n# first\n[profiles.controls.k1]\npress = []\n\n# third\n[profiles.controls.k3]\n",
        |profile| control(profile, "k2").button_debounce_ms = 1,
        "\n# first\n[profiles.controls.k1]\npress = []\n\n\
         [profiles.controls.k2]\nbutton_debounce_ms = 1\n\n# third\n[profiles.controls.k3]\n",
    );

    // A new first key in a section.
    assert_mini_change(
        "\n[profiles.controls.k1]\n# not about the button\n\n# fast\nbutton_debounce_ms = 1\n",
        |profile| control(profile, "k1").trim.1 = 90,
        "\n[profiles.controls.k1]\n# not about the button\n\ntrim = [0, 90]\n\
         # fast\nbutton_debounce_ms = 1\n",
    );
}

#[test]
fn a_default_control_is_the_same_as_a_missing_one() {
    let text = "version = 1\nmodel = \"mini\"\nname = \"x\"\n[[profiles]]\nid = \"a\"\nname = \"A\"\n\
                [profiles.controls.k1]\n[profiles.controls.k2]\ntrim = [0, 96]\n";
    let file = read_ok::<DeviceFile>(text).value;
    let keys: Vec<_> = file.profiles[0].controls.0.keys().collect();
    assert_eq!(keys, ["k2"]);
    // The config can hold one too: it's saved, and then it's gone, and that isn't an error.
    let mut with_default = file.clone();
    with_default.profiles[0]
        .controls
        .0
        .insert("k1".into(), Control::default());
    assert_eq!(with_default.check(), Ok(()));
}

#[test]
fn new_entries_go_in_the_maps_order() {
    // Sliders come before labels, though "l1" sorts before "s1".
    assert_mini_change(
        "\n[profiles.lighting.custom.l1]\ncolor = \"#ff0000\"\n",
        |profile| {
            let light = profile.lighting.custom.0.entry("s1".into()).or_default();
            light.color = "#00ff00".into();
        },
        "\n[profiles.lighting.custom.s1]\ncolor = \"#00ff00\"\n\n\
         [profiles.lighting.custom.l1]\ncolor = \"#ff0000\"\n",
    );
}

#[test]
fn a_fixed_list_is_edited_where_each_item_is() {
    // Matching the items would keep the old 96 and its comment, and add a new one.
    assert_mini_change(
        "\n[profiles.controls.k2]\ntrim = [\n  0, # min\n  96, # max\n]\n",
        |profile| control(profile, "k2").trim.0 = 96,
        "\n[profiles.controls.k2]\ntrim = [\n  96, # min\n  96, # max\n]\n",
    );
}

#[test]
fn a_missing_control_is_merged_as_a_default_one() {
    let device = |profile: &str| -> DeviceFile {
        read(&format!(
            "version = 1\nmodel = \"mini\"\nname = \"Desk\"\n{profile}"
        ))
    };
    let profile = |id: &str, name: &str, extra: &str| {
        format!("[[profiles]]\nid = \"{id}\"\nname = \"{name}\"\n{extra}")
    };
    let check = |base: &str, draft: &str, current: &str, expected: &str| {
        let merged = rebase(&device(base), &device(draft), &device(current));
        assert_eq!(merged.expect("a valid result").0, device(expected));
    };

    let base = profile(
        "a",
        "A",
        "activate_for_apps = [\"one.exe\"]\n[profiles.controls.k1]\ntrim = [0, 90]\n",
    );
    let draft = profile(
        "a",
        "Alpha",
        "activate_for_apps = [\"one.exe\"]\n[profiles.controls.k1]\ntrim = [10, 90]\n",
    );
    let current = profile(
        "a",
        "A",
        "activate_for_apps = [\"one.exe\", \"two.exe\"]\n[profiles.controls.k1]\ntrim = [0, 90]\n\
         [profiles.controls.k2]\ntrim = [5, 100]\n",
    );
    // A control that's missing is the same as a default one, so k2 doesn't hide k1's change.
    let expected = profile(
        "a",
        "Alpha",
        "activate_for_apps = [\"one.exe\", \"two.exe\"]\n[profiles.controls.k1]\ntrim = [10, 90]\n\
         [profiles.controls.k2]\ntrim = [5, 100]\n",
    );
    check(&base, &draft, &current, &expected);

    // The same control: its different fields are merged too.
    let base = profile("a", "A", "[profiles.controls.k1]\ntrim = [0, 90]\n");
    let draft = profile("a", "A", "[profiles.controls.k1]\ntrim = [10, 90]\n");
    let current = profile(
        "a",
        "A",
        "[profiles.controls.k1]\ntrim = [0, 90]\npress = [{ action = \"open_ui\" }]\n",
    );
    let expected = profile(
        "a",
        "A",
        "[profiles.controls.k1]\ntrim = [10, 90]\npress = [{ action = \"open_ui\" }]\n",
    );
    check(&base, &draft, &current, &expected);

    // A control that's in neither the base nor the draft's change keeps the hand edit.
    let base = profile("a", "A", "");
    let draft = profile("a", "A", "[profiles.controls.k1]\ntrim = [10, 90]\n");
    let current = profile(
        "a",
        "A",
        "[profiles.controls.k1]\npress = [{ action = \"open_ui\" }]\n",
    );
    let expected = profile(
        "a",
        "A",
        "[profiles.controls.k1]\ntrim = [10, 90]\npress = [{ action = \"open_ui\" }]\n",
    );
    check(&base, &draft, &current, &expected);
}

// ---- Short form ----

#[test]
fn unsafe_edits_are_refused() {
    // A block can't be turned into `{ run, actions }`.
    let text = mini("\n[[profiles.controls.k1.press]]\naction = \"open_ui\"\n");
    let change = |file: &mut DeviceFile| {
        control(&mut file.profiles[0], "k1").press.run = RunMode::Sequential;
    };
    assert_eq!(
        try_change(&text, change),
        Err(PatchError::Layout { line: 9 }),
        "{text}"
    );
}

#[test]
fn list_items_move_and_disappear_with_their_comments() {
    let text = device();
    let (start, rest) = text.split_once("  # turn the TV on\n").unwrap();
    let (run, rest) = rest.split_once("  # back to work\n").unwrap();
    let (switch, end) = rest.split_once("]\n").unwrap();
    let run = format!("  # turn the TV on\n{run}");
    let switch = format!("  # back to work\n{switch}");
    let assert = |change: fn(&mut Vec<Button>), expected: String| {
        let change = |file: &mut DeviceFile| change(presses(&mut file.profiles[0]));
        assert_change(&text, change, &format!("{start}{expected}]\n{end}"));
    };
    let stop = "  { action = \"media\", key = \"stop\" },\n";
    assert(|items| items.swap(0, 1), format!("{switch}{run}"));
    assert(|items| drop(items.remove(0)), switch.clone());
    assert(|items| drop(items.remove(1)), run.clone());
    assert(
        |items| items.insert(1, media(MediaKey::Stop)),
        format!("{run}{stop}{switch}"),
    );
    // A different kind of action is a different item.
    assert(
        |items| items[1] = media(MediaKey::Stop),
        format!("{run}{stop}"),
    );
    // Moving and adding at the same time.
    assert(
        |items| {
            items.swap(0, 1);
            items.push(media(MediaKey::Stop));
        },
        format!("{switch}{run}{stop}"),
    );
}

#[test]
fn lists_change_form_only_when_they_have_to() {
    let k1 = |press: &str| format!("\n[profiles.controls.k1]\npress = {press} # K1\n");
    let assert = |before: &str, change: fn(&mut Control), after: &str| {
        assert_mini_change(
            &k1(before),
            |profile| change(control(profile, "k1")),
            &k1(after),
        );
    };

    let item = r#"{ action = "media", key = "next" }"#;
    let clear: fn(&mut Control) = |control| {
        control.turn = ActionList::default();
        control.press = ActionList::default();
        control.trim.1 = 100;
    };
    assert(&format!("[{item}]"), clear, "[]");
    assert(&format!("[\n  # skip\n  {item}, # it\n]"), clear, "[]");
    assert(
        &format!("[ # buttons\n  {item},\n  # more\n]"),
        clear,
        "[ # buttons\n  # more\n]",
    );
    assert(
        &format!("{{ run = \"sequential\", actions = [{item}] }}"),
        clear,
        "{ run = \"all_at_once\", actions = [] }",
    );
    // Clearing only the actions doesn't change how they run.
    assert(
        &format!("{{ actions = [{item}], run = \"sequential\" }}"),
        |control| control.press.actions.clear(),
        "{ actions = [], run = \"sequential\" }",
    );
    assert(
        &format!("[\n  # skip\n  {item}, # it\n]"),
        |control| control.press.run = RunMode::Sequential,
        &format!("{{ run = \"sequential\", actions = [\n  # skip\n  {item}, # it\n] }}"),
    );
    assert(
        &format!("{{ actions = [{item}] }}"),
        |control| control.press.run = RunMode::Sequential,
        &format!("{{ run = \"sequential\", actions = [{item}] }}"),
    );

    // Adding to a list on one line, which only just fits, and then doesn't.
    let add: fn(&mut Control) = |control| control.press.actions.push(media(MediaKey::Stop));
    let stop = r#"{ action = "media", key = "stop" }"#;
    assert(&format!("[{item}]"), add, &format!("[{item}, {stop}]"));
    assert("[]", add, &format!("[{stop}]"));
    assert(
        &format!("[{item}, {item}]"),
        add,
        &format!("[\n  {item},\n  {item},\n  {stop},\n]"),
    );
}

// ---- Layout hints ----

const LOOKS: &str = r#"version = 1

[overlay]
enabled = true # on

# A copy of the Pill.
[overlay.looks.pill2]
name = "Pill 2"
extends = "pill"

# Its own label.
[[overlay.looks.pill2.element]]
id = "label"
in = "root"
type = "text"
text = "{title}" # the app
size = 12

[[overlay.looks.pill2.rule]]
id = "muted"
when = "muted"
set = { "bar.fill" = "$muted" }

# Kept for later.
[overlay.looks.old]
extends = "toast"
"#;

fn pill2(file: &mut SettingsFile) -> &mut Look {
    file.overlay.looks.0.get_mut("pill2").unwrap()
}

#[test]
fn a_new_look_gets_sections_of_its_own() {
    let look = Look {
        name: "Big".into(),
        extends: Some("classic".into()),
        element: vec![Element {
            id: "number".into(),
            parent: Some("root".into()),
            kind: ElementKind::Text,
            text: None,
            size: Some(30),
        }],
        rule: vec![Rule {
            id: "quiet".into(),
            when: "level == 0".into(),
            set: NamedMap([("number.text".to_owned(), "Off".to_owned())].into()),
        }],
    };
    assert_change::<SettingsFile>(
        LOOKS,
        |file| {
            file.overlay.looks.0.insert("big".into(), look);
        },
        &replaced(
            LOOKS,
            &[(
                "# A copy of the Pill.",
                "[overlay.looks.big]\nname = \"Big\"\nextends = \"classic\"\n\n\
                 [[overlay.looks.big.element]]\nid = \"number\"\nin = \"root\"\ntype = \"text\"\nsize = 30\n\n\
                 [[overlay.looks.big.rule]]\nid = \"quiet\"\nwhen = \"level == 0\"\nset = { \"number.text\" = \"Off\" }\n\n\
                 # A copy of the Pill.",
            )],
        ),
    );
}

#[test]
fn one_element_property_changes_alone() {
    assert_change::<SettingsFile>(
        LOOKS,
        |file| {
            let label = &mut pill2(file).element[0];
            label.text = Some("{title:upper}".into());
            label.size = Some(14);
            pill2(file).rule[0]
                .set
                .0
                .insert("bar.fill".into(), "#808080".into());
        },
        &replaced(
            LOOKS,
            &[
                ("\"{title}\" # the app", "\"{title:upper}\" # the app"),
                ("size = 12", "size = 14"),
                ("\"$muted\"", "\"#808080\""),
            ],
        ),
    );
}

#[test]
fn a_deleted_look_goes_with_its_comments() {
    assert_change::<SettingsFile>(
        LOOKS,
        |file| {
            file.overlay.looks.0.remove("old");
        },
        &replaced(
            LOOKS,
            &[(
                "\n# Kept for later.\n[overlay.looks.old]\nextends = \"toast\"\n",
                "",
            )],
        ),
    );
    let without_pill2 = "version = 1\n\n[overlay]\nenabled = true # on\n\n\
                         # Kept for later.\n[overlay.looks.old]\nextends = \"toast\"\n";
    assert_change::<SettingsFile>(
        LOOKS,
        |file| {
            file.overlay.looks.0.remove("pill2");
        },
        without_pill2,
    );
}

// ---- Secrets ----

#[test]
fn secrets_in_settings_say_where_they_belong() {
    let text = "version = 1\n[obs]\npassword = \"hunter2\"\n\
                [discord]\nclient_secret = \"hunter2\"\n[mqtt]\npassword = \"hunter2\"\n\
                [[home_assistant.servers]]\nid = \"home\"\nname = \"Home\"\ntoken = \"hunter2\"\n";
    let errors = read_err::<SettingsFile>(text);
    assert_eq!(errors.len(), 4, "{errors:?}");
    assert!(errors.iter().all(|d| d.severity == Severity::Error));
    assert!(errors.iter().all(|d| d.message.contains("secrets.toml")));
    assert!(!format!("{errors:?}").contains("hunter2"));
    let messages: String = errors.iter().map(|d| d.message.as_str()).collect();
    for place in [
        "obs.password",
        "discord.client_secret",
        "mqtt.password",
        "home_assistant.<server id>.token",
    ] {
        assert!(messages.contains(place), "{place}");
    }
    assert_eq!(
        position(&errors[0]),
        at(text, "password = \"hunter2\"\n[discord]")
    );
    assert_eq!(errors[0].path, path(&["obs", "password"]));
}

#[test]
fn secret_key_names_its_place_and_hides_its_value() {
    let errors = read_err::<SettingsFile>("version = 1\n[obs]\npassword = \"hunter2\"\n");
    let [error] = &errors[..] else {
        panic!("{errors:?}")
    };
    assert_eq!(error.severity, Severity::Error);
    assert!(error.message.contains("obs.password"), "{error:?}");
    assert!(!error.message.contains("hunter2"), "{error:?}");
    assert!(!format!("{errors:?}").contains("hunter2"));
    // It isn't part of the shape, so it's never written.
    let file = SettingsFile {
        obs: Obs {
            host: "pc".into(),
            ..Obs::default()
        },
        ..SettingsFile::default()
    };
    let text = file.patch("version = 1\n").unwrap();
    assert!(
        text.contains("host = \"pc\"") && !text.contains("password"),
        "{text}"
    );
}
