mod common;

use std::collections::BTreeMap;

use beals_config::{ConfigFile, Diagnostic, FileType, KeyPath, PatchError, Seg, Severity, locate};
use common::{
    ButtonAction, Dpi, Lighting, MacroDef, MouseSettings, Profile, ProfileFile, Settings,
    SettingsFile, Step,
};

// ---- Helpers ----

fn profile_of(text: &str) -> Profile {
    ProfileFile::read(text)
        .unwrap_or_else(|diagnostics| panic!("{diagnostics:#?}"))
        .value
        .0
}

fn fails(text: &str) -> bool {
    ProfileFile::read(text).is_err()
}

fn id(text: &str) -> String {
    text.to_owned()
}

fn path(segs: &[&str]) -> KeyPath {
    let seg = |s: &&str| match s.parse() {
        Ok(i) => Seg::Index(i),
        Err(_) => Seg::Key((*s).to_owned()),
    };
    KeyPath(segs.iter().map(seg).collect())
}

fn read_err<T: ConfigFile>(text: &str) -> Vec<Diagnostic> {
    match T::read(text) {
        Err(diagnostics) => diagnostics,
        Ok(parsed) => panic!("read fine, with warnings {:?}", parsed.problems),
    }
}

// ---- Both files ----

#[test]
fn versions_are_checked_first_and_alone() {
    // Every other thing in these is wrong too.
    let rest = "name = 1\nauto_switch = 2\nwhat = 3\n";
    let cases = [
        ("", "version = 1"),
        ("version = 2\n", "supports"),
        ("version = 0\n", "1 or more"),
        ("version = -3\n", "1 or more"),
        ("version = \"1\"\n", "whole number"),
        ("version = 1.0\n", "whole number"),
    ];
    for (version, expected) in cases {
        for text in [format!("{version}{rest}"), version.to_owned()] {
            for diagnostics in [
                read_err::<ProfileFile>(&text),
                read_err::<SettingsFile>(&text),
            ] {
                let [only] = &diagnostics[..] else {
                    panic!("{text:?} gave {diagnostics:?}")
                };
                assert_eq!(only.severity, Severity::Error);
                assert_eq!(only.path, path(&["version"]));
                assert!(only.message.contains(expected), "{only:?}");
            }
        }
    }
}

#[test]
fn check_refuses_what_wont_read_back() {
    let profile = profile_of("version = 1\nname = \"Work\"\n");
    assert_eq!(ProfileFile(profile.clone()).check(), Ok(()));
    assert_eq!(SettingsFile(Settings::default()).check(), Ok(()));

    // Stage 0 would be written as `0`, which isn't a stage.
    let mut stage_zero = profile.clone();
    let mut mouse = MouseSettings::default();
    mouse.dpi.stages.insert(0, 400);
    stage_zero.mice.insert("g502".to_owned(), mouse);
    let errors = ProfileFile(stage_zero).check().unwrap_err();
    assert!(errors.iter().any(|d| d.severity == Severity::Error));
    assert!(
        errors.iter().any(|d| d.path.to_string().contains("stages")),
        "{errors:?}"
    );

    // A button named like no button.
    let mut bad_button = profile;
    let mut mouse = MouseSettings::default();
    mouse.buttons.insert("g17".to_owned(), ButtonAction::Off);
    bad_button.mice.insert("g502".to_owned(), mouse);
    assert!(ProfileFile(bad_button.clone()).check().is_err());
    assert_eq!(ProfileFile(bad_button).patch(""), Err(PatchError::Mismatch));
}

#[test]
fn locate_finds_the_value_or_its_nearest_parent() {
    let text = "version = 1\nname = \"a\"\n[mice.g502.dpi]\nshift = 400\n";
    assert_eq!(
        locate(text, &path(&["mice", "g502", "dpi", "shift"])),
        (4, 9)
    );
    let dpi = locate(text, &path(&["mice", "g502", "dpi"]));
    assert_eq!(
        locate(text, &path(&["mice", "g502", "dpi", "stages", "1"])),
        dpi
    );
    assert_eq!(locate(text, &KeyPath::default()), (1, 1));
    // Text that isn't TOML.
    assert_eq!(locate("= nope", &path(&["a", "b"])), (1, 1));
    // CRLF text has the same positions.
    let crlf = text.replace('\n', "\r\n");
    assert_eq!(locate(&crlf, &path(&["name"])), (2, 8));
}

// ---- Profiles ----

#[test]
fn reads_a_minimal_profile_with_defaults() {
    let profile = profile_of("version = 1\nname = \"Work\"\n");
    assert_eq!(profile.name, "Work");
    assert_eq!(profile.parent, None);
    assert!(profile.auto_switch);
    assert_eq!(profile.apps, [] as [std::string::String; 0]);
    assert!(profile.mice.is_empty());
}

#[test]
fn a_profile_needs_a_name_and_a_version() {
    assert!(fails("version = 1\n"));
    assert!(fails("name = \"Work\"\n"));
}

#[test]
fn a_mouse_round_trips_through_a_new_file() {
    let mouse = MouseSettings {
        dpi: Dpi {
            stages: BTreeMap::from([(1, 400), (2, 800)]),
            default_stage: Some(2),
            shift: Some(400),
        },
        report_rate: Some(1000),
        lighting_off: Some(false),
        lighting: BTreeMap::from([
            (
                "primary".to_owned(),
                Lighting::Fixed {
                    rgb: [255, 0, 0],
                    brightness: 100,
                },
            ),
            ("logo".to_owned(), Lighting::Off),
            (
                "zone-2".to_owned(),
                Lighting::Cycle {
                    period_ms: 16_000,
                    brightness: 40,
                },
            ),
            (
                "zone-3".to_owned(),
                Lighting::Breathing {
                    rgb: [1, 2, 3],
                    period_ms: 4000,
                    brightness: 80,
                },
            ),
        ]),
        buttons: BTreeMap::from([
            ("g4".to_owned(), ButtonAction::named("dpi", "cycle")),
            ("g5".to_owned(), ButtonAction::named("macro", "spray")),
        ]),
        gshift: BTreeMap::from([("g4".to_owned(), ButtonAction::Off)]),
    };
    let profile = Profile {
        name: "Games".to_owned(),
        parent: Some(id("base")),
        standalone: false,
        auto_switch: false,
        onboard: Some(2),
        apps: vec!["game.exe".to_owned()],
        running_apps: vec!["chat.exe".to_owned()],
        mice: BTreeMap::from([("g502-lightspeed".to_owned(), mouse)]),
        macros: BTreeMap::from([(
            "spray".to_owned(),
            MacroDef::WhileHeld {
                steps: vec![Step::text("gg"), Step::wait(50)],
            },
        )]),
    };
    let text = ProfileFile(profile.clone()).patch("").unwrap();
    assert_eq!(profile_of(&text), profile);
}

#[test]
fn patching_changes_only_what_differs() {
    let text = "version = 1\nname = \"Work\"\n";
    let mut profile = profile_of(text);
    profile.apps.push("code.exe".to_owned());
    let patched = ProfileFile(profile.clone()).patch(text).unwrap();
    assert_eq!(profile_of(&patched), profile);
}

#[test]
fn lighting_needs_a_colour_only_when_fixed() {
    let lit =
        |body: &str| format!("version = 1\nname = \"a\"\n[mice.g502.lighting.primary]\n{body}");
    assert!(!fails(&lit("effect = \"fixed\"\nrgb = \"#ff8800\"\n")));
    assert!(fails(&lit("effect = \"fixed\"\n")));
    assert!(fails(&lit("effect = \"off\"\nrgb = \"#ff8800\"\n")));
    assert!(fails(&lit("effect = \"fixed\"\nrgb = \"#ff88\"\n")));
}

#[test]
fn fixed_brightness_is_optional_and_checked() {
    let lit =
        |body: &str| format!("version = 1\nname = \"a\"\n[mice.g502.lighting.primary]\n{body}");
    let read = |body: &str| profile_of(&lit(body)).mice["g502"].lighting["primary"].clone();
    let fixed = |brightness| Lighting::Fixed {
        rgb: [255, 136, 0],
        brightness,
    };
    assert_eq!(read("effect = \"fixed\"\nrgb = \"#ff8800\"\n"), fixed(100));
    assert_eq!(
        read("effect = \"fixed\"\nrgb = \"#ff8800\"\nbrightness = 30\n"),
        fixed(30)
    );
    assert!(fails(&lit(
        "effect = \"fixed\"\nrgb = \"#ff8800\"\nbrightness = 0\n"
    )));
    assert!(fails(&lit("effect = \"off\"\nbrightness = 30\n")));
    // Full brightness isn't written, anything else is.
    let write = |brightness| {
        let mut profile = profile_of(&lit("effect = \"off\"\n"));
        let zone = profile
            .mice
            .get_mut("g502")
            .unwrap()
            .lighting
            .get_mut("primary");
        *zone.unwrap() = fixed(brightness);
        ProfileFile(profile)
            .patch(&lit("effect = \"off\"\n"))
            .unwrap()
    };
    assert!(!write(100).contains("brightness"));
    assert!(write(30).contains("brightness = 30"));
}

#[test]
fn a_dpi_stage_is_a_number_from_one() {
    assert!(fails(
        "version = 1\nname = \"a\"\n[mice.g502.dpi.stages]\n0 = 400\n"
    ));
    assert!(fails(
        "version = 1\nname = \"a\"\n[mice.g502.dpi.stages]\n256 = 400\n"
    ));
}

// ---- Settings ----

#[test]
fn old_settings_file_reads_with_defaults() {
    let settings = SettingsFile::read("version = 1\nauto_switch = false\n")
        .unwrap()
        .value
        .0;
    let mut expected = Settings::default();
    expected.app.auto_switch = false;
    assert_eq!(settings, expected);
}

#[test]
fn only_changed_keys_are_written() {
    let text = "# mine\nversion = 1\nauto_switch = true # on\n";
    let mut settings = SettingsFile::read(text).unwrap().value.0;
    settings.daemon.switch_delay_ms = 300;
    let patched = SettingsFile(settings.clone()).patch(text).unwrap();
    assert_eq!(patched, format!("{text}switch_delay_ms = 300\n"));

    settings.gui.theme = "Light".to_owned();
    let patched = SettingsFile(settings).patch(&patched).unwrap();
    assert_eq!(
        patched,
        format!("{text}switch_delay_ms = 300\n\n[gui]\ntheme = \"Light\"\n")
    );
}

#[test]
fn out_of_range_values_are_file_errors() {
    for line in [
        "switch_delay_ms = 5001",
        "battery_warn_percent = 0",
        "backup_keep = 201",
        "log_level = \"loud\"",
        "dpi_on_switch = \"never\"",
    ] {
        assert!(
            SettingsFile::read(&format!("version = 1\n{line}\n")).is_err(),
            "{line}"
        );
    }
}

#[test]
fn settings_patch_round_trips() {
    let mut settings = Settings::default();
    settings.app.auto_switch = false;
    settings.app.pinned = Some(id("work"));
    settings.daemon.never_switch_apps = vec!["launcher.exe".to_owned()];
    let text = SettingsFile(settings.clone())
        .patch("version = 1\n")
        .unwrap();
    assert_eq!(SettingsFile::read(&text).unwrap().value.0, settings);
}

#[test]
fn standalone_is_read_and_written_only_when_set() {
    let text = "version = 1\nname = \"A\"\n";
    assert!(!profile_of(text).standalone);
    let solo = profile_of(&format!("{text}standalone = true\n"));
    assert!(solo.standalone);
    let written = ProfileFile(solo).to_value();
    assert!(format!("{written:?}").contains("standalone"));
    let plain = ProfileFile(profile_of(text)).to_value();
    assert!(!format!("{plain:?}").contains("standalone"));
}
