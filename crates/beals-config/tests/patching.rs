//! Changing one thing in a file changes only that part of its text. Every test compares all of it.

mod common;

use beals_config::{ConfigFile, PatchError, normalize};
use common::{Lighting, MouseSettings, Profile, ProfileFile, default_profile};

/// A profile with comments, every form of table and an unknown key.
fn profile() -> String {
    normalize(include_str!("fixtures/profile.toml")).into_owned()
}

fn read(text: &str) -> ProfileFile {
    match ProfileFile::read(text) {
        Ok(parsed) => parsed.value,
        Err(diagnostics) => panic!("{diagnostics:#?}\n{text}"),
    }
}

fn try_change(text: &str, change: impl FnOnce(&mut Profile)) -> Result<String, PatchError> {
    let mut file = read(text);
    change(&mut file.0);
    file.patch(text)
}

#[track_caller]
fn assert_text(actual: &str, expected: &str) {
    assert!(
        actual == expected,
        "---- got ----\n{actual}\n---- expected ----\n{expected}"
    );
}

/// Makes a change to the profile in `text`, and checks that the result is `expected`.
#[track_caller]
fn assert_change(text: &str, change: impl FnOnce(&mut Profile), expected: &str) {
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

/// Changes the fixture, which should only make these replacements in its text.
#[track_caller]
fn assert_profile_change(change: impl FnOnce(&mut Profile), changes: &[(&str, &str)]) {
    let text = profile();
    assert_change(&text, change, &replaced(&text, changes));
}

/// A profile file with these lines after its name.
fn short(lines: &str) -> String {
    format!("version = 1\nname = \"A\"\n{lines}")
}

fn mouse<'a>(profile: &'a mut Profile, model: &str) -> &'a mut MouseSettings {
    profile.mice.entry(model.to_owned()).or_default()
}

fn main_mouse(profile: &mut Profile) -> &mut MouseSettings {
    mouse(profile, "g502-lightspeed")
}

fn apps(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn a_changed_value_changes_nothing_else() {
    assert_profile_change(
        |profile| profile.name = "Kim's \"cs\"".into(),
        &[("\"Counter-Strike 2\"", r#""Kim's \"cs\"""#)],
    );
    assert_profile_change(
        |profile| {
            let mouse = main_mouse(profile);
            mouse.lighting.insert(
                "primary".into(),
                Lighting::Fixed {
                    rgb: [0x00, 0xff, 0x00],
                    brightness: 100,
                },
            );
            mouse.report_rate = Some(500);
            mouse.dpi.default_stage = Some(1);
            mouse.dpi.stages.insert(2, 1600);
        },
        &[
            ("#ff4000", "#00ff00"),
            ("report_rate = 1000", "report_rate = 500"),
            ("default_stage = 2", "default_stage = 1"),
            ("2 = 800", "2 = 1600"),
        ],
    );
    // Each kind of string keeps its style if it can.
    for (old, name, new) in [
        ("'a'", "it's", "\"it's\""),
        (r#""a""#, r"C:\", r#""C:\\""#),
        ("'''\na\n'''", "b\\\nc\n", "'''\nb\\\nc\n'''"),
        (
            "\"\"\"a\nb\"\"\"",
            "\"c\"\r\n\\",
            "\"\"\"\\\"c\\\"\\r\n\\\\\"\"\"",
        ),
    ] {
        let text = |value: &str| format!("version = 1\nname = {value}\n");
        assert_change(&text(old), |profile| profile.name = name.into(), &text(new));
    }
}

#[test]
fn defaults_keep_their_lines_but_dont_get_new_ones() {
    let text = short("auto_switch = true # said anyway\napps = [] # none yet\n\n[mice.g502]\n");
    assert_change(
        &text,
        |profile| profile.name = "B".into(),
        &text.replace("\"A\"", "\"B\""),
    );
    // A new file has only what isn't a default.
    let mut new = default_profile();
    assert_text(
        &ProfileFile(new.clone()).patch("").unwrap(),
        "version = 1\nname = \"Default\"\n",
    );
    mouse(&mut new, "g502").dpi.default_stage = Some(2);
    assert_text(
        &ProfileFile(new).patch("").unwrap(),
        "version = 1\nname = \"Default\"\n\n[mice.g502]\ndpi = { default_stage = 2 }\n",
    );
}

#[test]
fn clearing_an_optional_value_deletes_its_line_and_comments() {
    assert_change(
        &short(
            "\n# not about the parent\n\n# from the base\nparent = \"base\" # mostly\n\
                # the switch\nauto_switch = false\n",
        ),
        |profile| profile.parent = None,
        &short("\n# not about the parent\n\n# the switch\nauto_switch = false\n"),
    );
    assert_change(
        &short(
            "mice = {\n  g502 = {\n    dpi = { default_stage = 2 }, # low\n    \
                # fastest\n    report_rate = 1000, # always\n  },\n}\n",
        ),
        |profile| mouse(profile, "g502").report_rate = None,
        &short("mice = {\n  g502 = {\n    dpi = { default_stage = 2 }, # low\n  },\n}\n"),
    );
    // A zone of a table on several lines goes with its comment.
    assert_profile_change(
        |profile| {
            main_mouse(profile).lighting.remove("logo");
        },
        &[("  logo = { effect = \"off\" }, # dark\n", "")],
    );
    // So does a whole mouse.
    assert_profile_change(
        |profile| {
            profile.mice.remove("g903");
        },
        &[("\n# The spare\n[mice.g903]\nreport_rate = 500\n", "")],
    );
}

#[test]
fn every_spelling_is_edited_in_place() {
    let change = |profile: &mut Profile| {
        let mouse = mouse(profile, "g502");
        mouse.report_rate = Some(500);
        mouse.dpi.shift = Some(400);
    };
    assert_change(
        &short("mice.g502.report_rate = 1000 # fast\nauto_switch = true\n"),
        change,
        &short(
            "mice.g502.dpi = { shift = 400 }\nmice.g502.report_rate = 500 # fast\nauto_switch = true\n",
        ),
    );
    assert_change(
        &short("mice = { g502 = { report_rate = 1000 } } # fast\n"),
        change,
        &short("mice = { g502 = { dpi = { shift = 400 }, report_rate = 500 } } # fast\n"),
    );
    // Quoted keys.
    assert_change(
        &short("\n[\"mice\".g502] # mine\nreport_rate = 1000\n"),
        change,
        &short("\n[\"mice\".g502] # mine\ndpi = { shift = 400 }\nreport_rate = 500\n"),
    );
}

#[test]
fn new_things_go_after_the_nearest_earlier_one() {
    assert_profile_change(
        |profile| {
            profile.auto_switch = false;
            main_mouse(profile).lighting.insert(
                "zone-3".into(),
                Lighting::Fixed {
                    rgb: [0x00, 0xff, 0x00],
                    brightness: 100,
                },
            );
            mouse(profile, "g905").report_rate = Some(250);
        },
        &[
            (
                "# inherits the rest\n",
                "# inherits the rest\nauto_switch = false\n",
            ),
            // After `primary`, the zone before it in the map's order.
            (
                "# orange\n",
                "# orange\n  zone-3 = { effect = \"fixed\", rgb = \"#00ff00\" },\n",
            ),
            (
                "report_rate = 500\n",
                "report_rate = 500\n\n[mice.g905]\nreport_rate = 250\n",
            ),
        ],
    );
    // A new first key in a section.
    assert_change(
        &short("\n[mice.g502]\n# not about the rate\n\n# fast\nreport_rate = 1000\n"),
        |profile| mouse(profile, "g502").dpi.shift = Some(400),
        &short(
            "\n[mice.g502]\n# not about the rate\n\ndpi = { shift = 400 }\n# fast\nreport_rate = 1000\n",
        ),
    );
}

#[test]
fn everything_else_in_the_file_stays() {
    let text = format!("\u{feff}{}", profile());
    let crlf = text.replace('\n', "\r\n");
    for text in [&text, &crlf, &crlf[..crlf.len() - 2].to_owned()] {
        // The unknown key has a layout that can't be edited, which doesn't matter. CRLF stays
        // CRLF, and a missing final newline stays missing.
        let unchanged = try_change(text, |_| ()).unwrap();
        assert_text(&unchanged, text);
        assert_change(
            text,
            |profile| profile.name = "CS".into(),
            &replaced(text, &[("\"Counter-Strike 2\"", "\"CS\"")]),
        );
    }
}

#[test]
fn mixed_line_endings_stay_where_nothing_changed() {
    // Nothing changed: byte for byte, with or without a final newline.
    for text in [
        "version = 1\r\nname = \"A\"\nauto_switch = true\r\n",
        "version = 1\r\nname = \"A\"\nauto_switch = true",
        "version = 1\nname = \"A\"\r\nauto_switch = true",
    ] {
        assert_text(&try_change(text, |_| ()).unwrap(), text);
    }

    // A changed line takes the ending more lines have, CRLF on a tie; the others keep theirs.
    let name_b = |profile: &mut Profile| profile.name = "B".into();
    for (text, expected) in [
        (
            "version = 1\r\nname = \"A\"\nparent = \"p\"\r\nauto_switch = true\r\n",
            "version = 1\r\nname = \"B\"\r\nparent = \"p\"\r\nauto_switch = true\r\n",
        ),
        (
            "version = 1\nname = \"A\"\r\nparent = \"p\"\nauto_switch = true\n",
            "version = 1\nname = \"B\"\nparent = \"p\"\nauto_switch = true\n",
        ),
        (
            "version = 1\r\nname = \"A\"\n",
            "version = 1\r\nname = \"B\"\r\n",
        ),
        // The last line had no ending, so it still has none, changed or not.
        (
            "version = 1\nname = \"A\"\nparent = \"p\"\r\nauto_switch = true",
            "version = 1\nname = \"B\"\nparent = \"p\"\r\nauto_switch = true",
        ),
        ("version = 1\r\nname = \"A\"", "version = 1\r\nname = \"B\""),
        ("version = 1\nname = \"A\"", "version = 1\nname = \"B\""),
    ] {
        assert_change(text, name_b, expected);
    }

    // New lines and tables take the common ending (a tie here); the blank line before the
    // comment and the `[mice.g502]` line between the new tables keep LF.
    assert_change(
        "version = 1\r\nname = \"A\"\nauto_switch = true\r\n\n[mice.g502]\nreport_rate = 1000\r\n\n# the end\r\n",
        |profile| {
            profile.parent = Some("p".into());
            mouse(profile, "g100").report_rate = Some(500);
            mouse(profile, "g903").report_rate = Some(250);
        },
        "version = 1\r\nname = \"A\"\nparent = \"p\"\r\nauto_switch = true\r\n\n\
         [mice.g100]\r\nreport_rate = 500\r\n\r\n[mice.g502]\nreport_rate = 1000\r\n\r\n\
         [mice.g903]\r\nreport_rate = 250\r\n\n# the end\r\n",
    );
}

#[test]
fn a_missing_final_newline_stays_missing_when_the_last_line_changes() {
    // The last line is deleted: the one before it, which had an ending, is now the last.
    for (text, expected) in [
        (
            "version = 1\nname = \"A\"\nparent = \"p\"",
            "version = 1\nname = \"A\"",
        ),
        (
            "version = 1\nname = \"A\"\r\nparent = \"p\"",
            "version = 1\nname = \"A\"",
        ),
    ] {
        assert_change(text, |profile| profile.parent = None, expected);
    }
    // A line is added after it.
    assert_change(
        "version = 1\nname = \"A\"",
        |profile| profile.parent = Some("p".into()),
        "version = 1\nname = \"A\"\nparent = \"p\"",
    );
    // A new file ends with a newline.
    let new = ProfileFile(default_profile()).patch("").unwrap();
    assert!(new.ends_with('\n'), "{new}");
}

#[test]
fn unsafe_edits_are_refused() {
    #[track_caller]
    fn assert_refused(text: &str, change: impl FnOnce(&mut Profile), line: u32) {
        assert_eq!(
            try_change(text, change),
            Err(PatchError::Layout { line }),
            "{text}"
        );
    }

    // `toml_edit` would put the `mice` lines together.
    assert_refused(
        &short("mice.a.report_rate = 1\nauto_switch = true\nmice.b.report_rate = 2\n"),
        |profile| profile.name = "B".into(),
        4,
    );
    // There's no telling which app the comment is about.
    assert_refused(
        &short("apps = [\n  \"a\"\n  # about b\n  , \"b\"\n]\n"),
        |profile| drop(profile.apps.remove(0)),
        3,
    );

    // Stage 0 isn't a stage, so it can't go in the stages' table.
    let stage_zero = |profile: &mut Profile| {
        main_mouse(profile).dpi.stages.insert(0, 100);
    };
    assert_refused(&profile(), stage_zero, 25);
    // Where there's nothing to edit, it's written, but it doesn't read back.
    assert_eq!(
        try_change(&short(""), stage_zero),
        Err(PatchError::Mismatch)
    );

    let broken = "version = 1\nname = 'x\n";
    let error = ProfileFile(default_profile()).patch(broken).unwrap_err();
    assert_eq!(
        error,
        PatchError::Unreadable(ProfileFile::read(broken).unwrap_err())
    );
}

#[test]
fn list_items_move_and_disappear_with_their_comments() {
    let text = profile();
    let (start, rest) = text.split_once("  # the folder\n").unwrap();
    let (folder, rest) = rest.split_once("  # the file\n").unwrap();
    let (file, end) = rest.split_once("]\n").unwrap();
    let folder = format!("  # the folder\n{folder}");
    let file = format!("  # the file\n{file}");
    let assert = |change: fn(&mut Vec<String>), expected: String| {
        assert_change(
            &text,
            |profile| change(&mut profile.apps),
            &format!("{start}{expected}]\n{end}"),
        );
    };
    let game = "  \"game.exe\",\n";
    assert(|apps| apps.swap(0, 1), format!("{file}{folder}"));
    assert(|apps| drop(apps.remove(0)), file.clone());
    assert(|apps| drop(apps.remove(1)), folder.clone());
    assert(
        |apps| apps.insert(1, "game.exe".into()),
        format!("{folder}{game}{file}"),
    );
    // A changed app is edited in place.
    assert(
        |apps| apps[1] = "game.exe".into(),
        format!("{folder}{}", file.replace("'cs2.exe'", "'game.exe'")),
    );
    // Moving and adding at the same time.
    assert(
        |apps| {
            apps.swap(0, 1);
            apps.push("game.exe".into());
        },
        format!("{file}{folder}{game}"),
    );

    // Items on the same line stay there.
    assert_change(
        &short("apps = [ # games\n  \"a\", \"c\", # two\n\n  # later\n\n  \"d\" # last\n]\n"),
        |profile| profile.apps = apps(&["a", "b", "c", "d", "e"]),
        &short(
            "apps = [ # games\n  \"a\", \"b\", \"c\", # two\n\n  # later\n\n  \
                \"d\", # last\n  \"e\",\n]\n",
        ),
    );
}

#[test]
fn lists_change_form_only_when_they_have_to() {
    let assert = |before: &str, change: fn(&mut Vec<String>), after: &str| {
        let line = |apps: &str| short(&format!("apps = {apps} # mine\n"));
        assert_change(
            &line(before),
            |profile| change(&mut profile.apps),
            &line(after),
        );
    };
    let clear: fn(&mut Vec<String>) = Vec::clear;
    assert("[\"a\"]", clear, "[]");
    assert("[\n  # skip\n  \"a\", # it\n]", clear, "[]");
    assert(
        "[ # apps\n  \"a\",\n  # more\n]",
        clear,
        "[ # apps\n  # more\n]",
    );

    // Adding to a list on one line, which only just fits, and then doesn't.
    let add: fn(&mut Vec<String>) = |apps| apps.push("b".into());
    assert("[\"a\"]", add, "[\"a\", \"b\"]");
    assert("[]", add, "[\"b\"]");
    let app = "x".repeat(50);
    for (last, fits) in [("y".repeat(35), true), ("y".repeat(36), false)] {
        assert_eq!(format!("apps = [\"{app}\", \"{last}\"]").len() <= 100, fits);
        let after = if fits {
            format!("apps = [\"{app}\", \"{last}\"] # a comment doesn't count\n")
        } else {
            format!("apps = [\n  \"{app}\",\n  \"{last}\",\n] # a comment doesn't count\n")
        };
        assert_change(
            &short(&format!("apps = [\"{app}\"] # a comment doesn't count\n")),
            |profile| profile.apps.push(last),
            &short(&after),
        );
    }
}
