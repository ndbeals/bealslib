//! The beals CLI's merge rules for TOML files, with any TOML: one test per row of the table in
//! the CLI's design (`docs/superpowers/specs/2026-12-12-beals-cli-template-design.md`). Inputs
//! and expected texts are the CLI's own tests' (`crates/beals/tests/merge_toml.rs`).

use beals_config::{
    Conflicts, Deletions, KeyPath, MergeNote, MergeRules, Node, NodeKind, NoteKind, Seg, Shape,
    Value, merge, patch_from,
};

// ---- Helpers ----

/// What `text` holds.
fn value(text: &str) -> Value {
    fn of(node: &Node) -> Value {
        match &node.kind {
            NodeKind::Bool(value) => Value::Bool(*value),
            NodeKind::Int(value) => Value::Int(*value),
            NodeKind::Float(value) => Value::Float(*value),
            NodeKind::Str(text) => Value::Str(text.clone()),
            NodeKind::Datetime => panic!("no test has a date"),
            NodeKind::List(items) => Value::List(items.iter().map(of).collect()),
            NodeKind::Table(entries) => {
                let entries = entries
                    .iter()
                    .map(|(key, node)| (key.name.clone(), of(node)));
                Value::Table(entries.collect())
            }
        }
    }
    of(&Node::parse(text).unwrap_or_else(|diagnostics| panic!("{diagnostics:#?}")))
}

/// The CLI's merge of the template's change from `base` to `new` into the project's `current`:
/// the project's text, and the notes.
fn m(base: &str, current: &str, new: &str) -> (String, Vec<MergeNote>) {
    let rules = MergeRules {
        conflicts: Conflicts::KeepCurrent,
        deletions: Deletions::Report,
    };
    let current_value = value(current);
    let merged = merge(
        &value(base),
        &value(new),
        &current_value,
        &Shape::Any,
        &rules,
    );
    // As in the CLI, a file that doesn't change keeps its text exactly.
    if merged.value == current_value {
        return (current.to_owned(), merged.notes);
    }
    let patched = patch_from(
        current,
        &current_value,
        &merged.value,
        &Shape::Any,
        Some(new),
    );
    (patched.expect("a patch"), merged.notes)
}

/// A note about the key `key`.
fn note(key: &str, kind: NoteKind) -> MergeNote {
    let path = KeyPath(vec![Seg::Key(key.to_owned())]);
    MergeNote { path, kind }
}

// ---- One per row ----

#[test]
fn a_new_key_in_the_template_is_added_with_its_comment() {
    let (text, notes) = m("a = 1", "a = 1", "a = 1\nb = 2");
    assert!(text.contains("b = 2"), "{text}");
    assert!(notes.is_empty());

    // The CLI's `brings_comments_and_nested_tables`.
    let (text, notes) = m(
        "",
        "[profile.dev]\n",
        "# why\n[profile.dev.package.\"gpui-kit\"]\nopt-level = 3\n",
    );
    assert!(text.contains("# why"), "{text}");
    assert!(
        text.contains("[profile.dev.package.\"gpui-kit\"]"),
        "{text}"
    );
    value(&text);
    assert!(notes.is_empty());

    // So do `[[…]]` blocks, and a list that isn't of tables stays a line.
    let (text, _) = m(
        "",
        "a = 1\n",
        "a = 1\n\n# second binary\n[[bin]]\nname = \"b\"\n",
    );
    assert_eq!(text, "a = 1\n\n# second binary\n[[bin]]\nname = \"b\"\n");
    let (text, _) = m("", "a = 1\n", "a = 1\nb = [1, 2]\n");
    assert_eq!(text, "a = 1\nb = [1, 2]\n");

    // A line takes the comment above it and the one on it.
    let (text, _) = m("a = 1\n", "a = 1\n", "a = 1\n# why b\nb = 2  # two\n");
    assert_eq!(text, "a = 1\n# why b\nb = 2  # two\n");

    // The CLI's `preserves_app_text`.
    let current = "# my app\n\n[workspace]\nmembers   =   [ \"crates/*\" ]   # odd\n\n[tasks.run]\nrun  = \"cargo run\"\n";
    let (text, notes) = m(
        "[workspace]\nmembers = [\"crates/*\"]\n",
        current,
        "[workspace]\nmembers = [\"crates/*\"]\nresolver = \"3\"\n",
    );
    assert!(text.contains("resolver = \"3\""), "{text}");
    let mut rest = text.as_str();
    for line in current.lines() {
        let at = rest
            .find(line)
            .unwrap_or_else(|| panic!("{line:?} missing or out of order in:\n{text}"));
        rest = &rest[at + line.len()..];
    }
    assert!(notes.is_empty());
}

const RUN: &str = "[tasks.run]\nrun = \"x\"\n";
const BUILD: &str = "\n[tasks.build]\nrun = \"y\"\n";

#[test]
fn a_new_table_goes_below_a_closing_comment_and_above_a_comment_after_a_blank_line() {
    // The CLI's `closing_comment_stays_above_added_table`.
    let current = "[tasks.run]\nrun = \"x\"\n# depends = [\"build\"]\n\n[env]\nA = \"1\"\n";
    let (text, _) = m(RUN, current, &format!("{RUN}{BUILD}"));
    assert_eq!(
        text,
        "[tasks.run]\nrun = \"x\"\n# depends = [\"build\"]\n\n[tasks.build]\nrun = \"y\"\n\n[env]\nA = \"1\"\n"
    );

    // The CLI's `comment_after_blank_line_stays_with_next_table`.
    let current = "[tasks.run]\nrun = \"x\"\n\n# about env\n[env]\nA = \"1\"\n";
    let (text, _) = m(RUN, current, &format!("{RUN}{BUILD}"));
    assert_eq!(
        text,
        "[tasks.run]\nrun = \"x\"\n\n[tasks.build]\nrun = \"y\"\n\n# about env\n[env]\nA = \"1\"\n"
    );
}

#[test]
fn a_new_key_the_project_has_another_value_for_is_kept_and_reported() {
    // The CLI's `clash_on_new_key`.
    let (text, notes) = m("", "a = 1", "a = 2");
    assert_eq!(text, "a = 1");
    assert_eq!(notes, [note("a", NoteKind::Conflict)]);
}

#[test]
fn a_value_only_the_template_changed_is_updated() {
    // The CLI's `updates_untouched`.
    let (text, notes) = m("a = 1", "a = 1", "a = 2");
    assert_eq!(text.trim_end(), "a = 2");
    assert!(notes.is_empty());

    // The `[[bin]]` half of the CLI's `replacing_tables_keeps_comments`.
    let (text, _) = m(
        "[[bin]]\nname = \"a\"\npath = \"p\"\n",
        "# main binary\n[[bin]]\n# keep this\nname = \"a\"\npath = \"p\"  # p\n",
        "[[bin]]\nname = \"a\"\npath = \"q\"\n",
    );
    for part in ["# main binary", "# keep this", "path = \"q\"  # p"] {
        assert!(text.contains(part), "{part:?} missing in:\n{text}");
    }

    // The CLI's `closing_comment_stays_above_added_array_table`.
    let base = "[[bin]]\nname = \"a\"\n";
    let current = "[[bin]]\nname = \"a\"\n# path = \"src/a.rs\"\n\n[env]\nA = \"1\"\n";
    let (text, _) = m(base, current, &format!("{base}\n[[bin]]\nname = \"b\"\n"));
    assert_eq!(
        text,
        "[[bin]]\nname = \"a\"\n# path = \"src/a.rs\"\n\n[[bin]]\nname = \"b\"\n\n[env]\nA = \"1\"\n"
    );
}

#[test]
fn a_value_both_changed_keeps_the_projects_and_is_reported() {
    // The CLI's `keeps_when_both_changed`.
    let (text, notes) = m("a = 1", "a = 3", "a = 2");
    assert_eq!(text, "a = 3");
    assert_eq!(notes, [note("a", NoteKind::Conflict)]);

    // The CLI's `array_is_one_value`: arrays count as one value.
    let (text, notes) = m("a = [1]", "a = [1, 9]", "a = [1, 2]");
    assert_eq!(text, "a = [1, 9]");
    assert_eq!(notes, [note("a", NoteKind::Conflict)]);

    // The CLI's `same_change_is_quiet` and `keeps_user_edit`.
    let (text, notes) = m("a = 1", "a = 2", "a = 2");
    assert_eq!(text, "a = 2");
    assert!(notes.is_empty());
    let (text, notes) = m("a = 1", "a = 3", "a = 1");
    assert_eq!(text, "a = 3");
    assert!(notes.is_empty());
}

#[test]
fn a_key_the_project_deleted_stays_deleted_and_is_reported_if_the_template_changed_it() {
    // The CLI's `deleted_stays_deleted`.
    let (text, notes) = m("a = 1", "", "a = 2");
    assert_eq!(text, "");
    assert_eq!(notes, [note("a", NoteKind::StaysDeleted)]);

    let (text, notes) = m("a = 1\nb = 2\n", "b = 2\n", "a = 1\nb = 2\n");
    assert_eq!(text, "b = 2\n");
    assert!(notes.is_empty());
}

#[test]
fn a_key_the_template_removed_is_left_and_reported() {
    // The CLI's `removed_is_left`.
    let (text, notes) = m("a = 1\nb = 2", "a = 1\nb = 2", "a = 1");
    assert!(text.contains("b = 2"));
    assert_eq!(notes, [note("b", NoteKind::Removed)]);
}

// ---- Other rules ----

#[test]
fn a_conflict_the_draft_wins_is_reported() {
    let merged = merge(
        &value("a = 1\nb = 1\n"),
        &value("a = 2\nb = 1\n"),
        &value("a = 3\nb = 1\n"),
        &Shape::Any,
        &MergeRules::default(),
    );
    assert_eq!(merged.value, value("a = 2\nb = 1\n"));
    assert_eq!(merged.notes, [note("a", NoteKind::Conflict)]);
}

#[test]
fn by_default_the_drafts_deletions_happen() {
    let merged = merge(
        &value("a = 1\nb = 1\n"),
        &value("a = 1\n"),
        &value("a = 1\nb = 1\n"),
        &Shape::Any,
        &MergeRules::default(),
    );
    assert_eq!(merged.value, value("a = 1\n"));
    assert!(merged.notes.is_empty());
}
