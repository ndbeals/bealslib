//! Three-way merges of the test files.

mod common;

use beals_config::{
    ConfigFile, Conflicts, Deletions, FileType, KeyPath, KeyRule, MapOptions, MergeNote,
    MergeRules, NoteKind, Shape, Value, merge,
};
use common::{MouseSettings, ProfileFile, Settings, SettingsFile};

// ---- Helpers ----

/// The merged value, without its notes.
fn rebase<T: FileType>(base: &T, draft: &T, current: &T) -> Option<T> {
    beals_config::rebase(base, draft, current).map(|(value, _)| value)
}

/// A profile's file with this name and whatever `extra` adds, as it would be read.
fn profile(name: &str, extra: &str) -> ProfileFile {
    let text = format!("version = 1\nname = \"{name}\"\n{extra}");
    ProfileFile::read(&text)
        .unwrap_or_else(|diagnostics| panic!("{diagnostics:#?}"))
        .value
}

/// The merge of three profiles named "A", which must be what `expected` says.
fn check(base: &str, draft: &str, current: &str, expected: &str) {
    let merged = rebase(
        &profile("A", base),
        &profile("A", draft),
        &profile("A", current),
    );
    assert_eq!(merged.expect("a valid result"), profile("A", expected));
}

fn settings(text: &str) -> SettingsFile {
    let text = format!("version = 1\n{text}");
    SettingsFile::read(&text)
        .unwrap_or_else(|diagnostics| panic!("{diagnostics:#?}"))
        .value
}

fn id(text: &str) -> String {
    text.to_owned()
}

// ---- Tests ----

#[test]
fn changes_to_different_values_are_both_kept() {
    let base = profile("A", "apps = [\"one.exe\"]\n");
    let draft = profile("Alpha", "apps = [\"one.exe\"]\n");
    let current = profile("A", "apps = [\"one.exe\", \"two.exe\"]\n");
    let both = rebase(&base, &draft, &current).expect("a valid result");
    assert_eq!(
        both,
        profile("Alpha", "apps = [\"one.exe\", \"two.exe\"]\n")
    );

    // The same mouse: its different settings are merged too.
    check(
        "[mice.m502]\ndpi = { default_stage = 1 }\n",
        "[mice.m502]\ndpi = { default_stage = 2 }\n",
        "[mice.m502]\ndpi = { default_stage = 1 }\nlighting = { logo = { effect = \"off\" } }\n",
        "[mice.m502]\ndpi = { default_stage = 2 }\nlighting = { logo = { effect = \"off\" } }\n",
    );
    // A mouse added on each side: both stay.
    check(
        "",
        "[mice.m502]\nreport_rate = 1000\n",
        "[mice.m903]\nreport_rate = 500\n",
        "[mice.m502]\nreport_rate = 1000\n[mice.m903]\nreport_rate = 500\n",
    );

    // Settings.
    let both = rebase(
        &settings(""),
        &settings("pinned = \"work\"\n"),
        &settings("auto_switch = false\n"),
    );
    let mut expected = Settings::default();
    expected.app.auto_switch = false;
    expected.app.pinned = Some(id("work"));
    assert_eq!(both.expect("a valid result").0, expected);
}

#[test]
fn when_both_changed_the_draft_wins() {
    // A value.
    let merged = rebase(
        &profile("A", ""),
        &profile("Draft", ""),
        &profile("Hand", ""),
    );
    assert_eq!(merged, Some(profile("Draft", "")));
    // A list without ids is one value, so nothing from the hand edit's list is added.
    check(
        "apps = [\"one.exe\"]\n",
        "apps = [\"one.exe\", \"draft.exe\"]\n",
        "apps = [\"one.exe\", \"hand.exe\"]\n",
        "apps = [\"one.exe\", \"draft.exe\"]\n",
    );
    // A DPI stage.
    let stage = |dpi: u16| format!("[mice.m502.dpi.stages]\n1 = {dpi}\n");
    check(&stage(400), &stage(800), &stage(1600), &stage(800));

    // Removing an optional value is a change, and so is a hand edit that removes it.
    let pinned = |pinned: Option<&str>| {
        settings(&pinned.map_or(String::new(), |id| format!("pinned = \"{id}\"\n")))
    };
    let pinned_merged = |base, draft, current| {
        let merged = rebase(&pinned(base), &pinned(draft), &pinned(current));
        merged.expect("a valid result").0.app.pinned
    };
    assert_eq!(pinned_merged(Some("a"), None, Some("hand")), None);
    assert_eq!(pinned_merged(Some("a"), Some("a"), None), None);
    assert_eq!(
        pinned_merged(None, Some("draft"), Some("hand")),
        Some(id("draft"))
    );
    assert_eq!(
        pinned_merged(Some("a"), Some("draft"), None),
        Some(id("draft"))
    );
}

#[test]
fn an_invalid_result_is_none() {
    let base = profile("A", "");
    // Stage 0 doesn't read back, so there's no result, not one with the stage dropped.
    let mut draft = base.clone();
    let mut mouse = MouseSettings::default();
    mouse.dpi.stages.insert(0, 400);
    draft.0.mice.insert("m502".to_owned(), mouse);
    assert_eq!(rebase(&base, &draft, &profile("Hand", "")), None);
}

/// A button is a choice of one key, so two different changes never mix.
#[test]
fn a_button_changed_on_both_sides_takes_the_draft() {
    let button = |action: &str| profile("A", &format!("[mice.m502.buttons]\ng4 = {action}\n"));
    let merged = rebase(
        &button("{ mouse = \"left\" }"),
        &button("{ key = \"a\" }"),
        &button("{ media = \"mute\" }"),
    );
    assert_eq!(merged, Some(button("{ key = \"a\" }")));
}

#[test]
fn an_unchanged_side_gives_the_other_whole() {
    let files = [
        profile("A", ""),
        profile(
            "B",
            "parent = \"default\"\nauto_switch = false\napps = [\"a.exe\"]\n",
        ),
        profile(
            "A",
            "[mice.m502]\ndpi = { stages = { 1 = 400, 2 = 800 }, default_stage = 2 }\n\
             lighting = { primary = { effect = \"fixed\", rgb = \"#ff4000\" } }\n\
             buttons = { g6 = { key = \"f16\" } }\n",
        ),
        profile("A", "[mice.m903]\nreport_rate = 500\n"),
    ];
    for base in &files {
        for other in &files {
            // The draft is the base: the result is the current.
            assert_eq!(rebase(base, base, other).as_ref(), Some(other));
            // The current is the base: the result is the draft.
            assert_eq!(rebase(base, other, base).as_ref(), Some(other));
        }
    }

    let all = [
        settings(""),
        settings("auto_switch = false\npinned = \"a\"\n"),
        settings("lighting_lock = \"b\"\n"),
    ];
    for base in &all {
        for other in &all {
            assert_eq!(rebase(base, base, other).as_ref(), Some(other));
            assert_eq!(rebase(base, other, base).as_ref(), Some(other));
        }
    }
}

#[test]
fn a_map_with_exactly_one_entry_is_one_value() {
    let shape = Shape::Map {
        keys: KeyRule::ANY,
        value: Box::new(String::shape()),
        options: MapOptions {
            exactly_one: true,
            ..MapOptions::default()
        },
    };
    let rule = |language: &str, text: &str| {
        Value::Table(vec![(language.to_owned(), Value::Str(text.to_owned()))])
    };
    let (base, cel, lua) = (rule("cel", "a"), rule("cel", "b"), rule("lua", "c"));
    let conflict = [MergeNote {
        path: KeyPath::default(),
        kind: NoteKind::Conflict,
    }];
    for deletions in [Deletions::Apply, Deletions::Report] {
        let rules = |conflicts| MergeRules {
            conflicts,
            deletions,
            by_field: false,
        };
        // Both changed it: the rule picks one side, whole.
        for (conflicts, expected) in [(Conflicts::DraftWins, &cel), (Conflicts::KeepCurrent, &lua)]
        {
            let merged = merge(&base, &cel, &lua, &shape, &rules(conflicts));
            assert_eq!(&merged.value, expected);
            assert_eq!(merged.notes, conflict);
        }
        // One side changed it: that side's, whole, with no note.
        let rules = rules(Conflicts::DraftWins);
        for (draft, current) in [(&lua, &base), (&base, &lua)] {
            let merged = merge(&base, draft, current, &shape, &rules);
            assert_eq!(merged.value, lua);
            assert_eq!(merged.notes, []);
        }
    }
}
