//! The beals CLI's merge rules for TOML files, with any TOML: one test per row of the table in
//! the CLI's design (`docs/superpowers/specs/2026-12-12-beals-cli-template-design.md`). Inputs
//! and expected texts are the CLI's own tests' (`crates/beals/tests/merge_toml.rs`).

use beals_config::{
    Conflicts, Deletions, KeyPath, MergeNote, MergeRules, Node, NoteKind, Seg, Shape, Value, merge,
    patch, patch_from_template,
};

// ---- Helpers ----

/// What `text` holds.
fn value(text: &str) -> Value {
    Node::parse(text)
        .unwrap_or_else(|diagnostics| panic!("{diagnostics:#?}"))
        .to_value()
}

/// The CLI's merge of the template's change from `base` to `new` into the project's `current`:
/// the project's text, and the notes.
fn m(base: &str, current: &str, new: &str) -> (String, Vec<MergeNote>) {
    m_with(base, current, new, &|_, _, _| None)
}

/// [`m`] with a `merge_text`, which gets the base's, the project's and the template's text of a value.
fn m_with(
    base: &str,
    current: &str,
    new: &str,
    merge_text: &dyn Fn(&str, &str, &str) -> Option<String>,
) -> (String, Vec<MergeNote>) {
    let rules = MergeRules {
        conflicts: Conflicts::KeepCurrent,
        deletions: Deletions::Report,
        by_field: false,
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
    let patched = patch_from_template(
        current,
        &current_value,
        &merged.value,
        base,
        new,
        merge_text,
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
    assert_eq!(notes, [] as [beals_config::MergeNote; 0]);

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
    assert_eq!(notes, [] as [beals_config::MergeNote; 0]);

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
    assert_eq!(notes, [] as [beals_config::MergeNote; 0]);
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
    assert_eq!(notes, [] as [beals_config::MergeNote; 0]);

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
fn a_table_the_template_rewrote_keeps_the_projects_comments_and_extra_keys() {
    // The table half of the CLI's `replacing_tables_keeps_comments`: the template changes a
    // table's form.
    let (text, _) = m(
        "[a]\nx = 1\n",
        "# note about a\n[a]\nx = 1 # why one\n",
        "a = { x = 2 }\n",
    );
    // The CLI writes the template's form (`a = { x = 2 }`); this crate only merges values and
    // keeps the file's own form, which is the same data.
    for part in ["# note about a", "# why one"] {
        assert!(text.contains(part), "{part:?} missing in:\n{text}");
    }
    assert_eq!(value(&text), value("a = { x = 2 }"), "{text}");

    // The CLI's `inline_table_in_app`: the project's inline table, with a key of its own.
    let (text, _) = m(
        "[d]\nv = \"1\"",
        "d = { v = \"1\", x = true }",
        "[d]\nv = \"2\"",
    );
    assert_eq!(value(&text), value("d = { v = \"2\", x = true }"), "{text}");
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
    assert_eq!(notes, [] as [beals_config::MergeNote; 0]);
    let (text, notes) = m("a = 1", "a = 3", "a = 1");
    assert_eq!(text, "a = 3");
    assert_eq!(notes, [] as [beals_config::MergeNote; 0]);
}

#[test]
fn a_key_the_project_deleted_stays_deleted_and_is_reported_if_the_template_changed_it() {
    // The CLI's `deleted_stays_deleted`.
    let (text, notes) = m("a = 1", "", "a = 2");
    assert_eq!(text, "");
    assert_eq!(notes, [note("a", NoteKind::StaysDeleted)]);

    let (text, notes) = m("a = 1\nb = 2\n", "b = 2\n", "a = 1\nb = 2\n");
    assert_eq!(text, "b = 2\n");
    assert_eq!(notes, [] as [beals_config::MergeNote; 0]);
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
    assert_eq!(merged.notes, [] as [beals_config::MergeNote; 0]);
}

/// A three-way merge of texts with the same number of lines: each line from the side that changed it, and
/// `None` if both did.
fn merge_lines(base: &str, ours: &str, theirs: &str) -> Option<String> {
    let lines = base
        .split('\n')
        .zip(ours.split('\n'))
        .zip(theirs.split('\n'));
    let merged: Option<Vec<&str>> = lines
        .map(
            |((base, ours), theirs)| match (ours == base, theirs == base) {
                (true, _) => Some(theirs),
                (_, true) => Some(ours),
                _ => None,
            },
        )
        .collect();
    Some(merged?.join("\n"))
}

#[test]
fn a_value_the_template_changed_is_merged_as_text() {
    let base = "run = [\n    # one\n    \"a\",\n    # two\n    \"b\",\n]  # end\n";
    let new = base.replace("# one", "# first").replace("\"a\"", "\"a x\"");

    // Each side changed another comment in the array: both stay.
    let current = base.replace("# two", "# mine");
    let (text, notes) = m_with(base, &current, &new, &merge_lines);
    assert_eq!(text, new.replace("# two", "# mine"));
    assert_eq!(notes, [] as [beals_config::MergeNote; 0]);

    // Both changed the same comment, so only the value is edited.
    let current = base.replace("# one", "# mine");
    let (text, _) = m_with(base, &current, &new, &merge_lines);
    assert_eq!(text, current.replace("\"a\"", "\"a x\""));

    // So it is if the merged text has another value.
    let (text, _) = m_with(base, base, &new, &|_, _, _| Some("[]".to_owned()));
    assert_eq!(text, base.replace("\"a\"", "\"a x\""));
}

// ---- Dates ----

/// A file with dates spelled in every way TOML allows, in every kind of place.
const DATES: &str = "\
a = 1
when = 1979-05-27 07:32:00.500-07:00  # odd
day = 1979-05-27
time = 07:32:00
local = 1979-05-27t07:32:00
inline = { at = 1979-05-27T00:00:00Z }
dotted.at = 1979-05-27
list = [1979-05-27, 1]

[[run]]
at = 1979-05-27 07:32:00z
";

#[test]
fn a_file_with_dates_keeps_their_text() {
    let current = value(DATES);
    assert_eq!(
        patch(DATES, &current, &current, &Shape::Any).unwrap(),
        DATES
    );

    // Changing something else leaves every date as it is.
    let new = DATES.replace("a = 1", "a = 2");
    let (text, notes) = m(DATES, DATES, &new);
    assert_eq!(text, new);
    assert_eq!(notes, [] as [beals_config::MergeNote; 0]);
}

#[test]
fn a_missing_final_newline_stays_missing() {
    let text = patch("a = 1", &value("a = 1"), &value("a = 2"), &Shape::Any).unwrap();
    assert_eq!(text, "a = 2");
    let text = patch("", &value(""), &value("a = 2"), &Shape::Any).unwrap();
    assert_eq!(text, "a = 2\n");
}

#[test]
fn a_date_the_template_changed_is_updated() {
    let (text, notes) = m(
        "d = 1979-05-27
",
        "d = 1979-05-27  # day
",
        "d = 1980-01-01
",
    );
    assert_eq!(
        text,
        "d = 1980-01-01  # day
"
    );
    assert_eq!(notes, [] as [beals_config::MergeNote; 0]);

    // Dates are compared by value, not by how they're spelled.
    let current = "d = 1979-05-27 07:32:00Z
";
    let (text, notes) = m(
        "d = 1979-05-27T07:32:00Z
",
        current,
        "d = 1979-05-27t07:32:00z
",
    );
    assert_eq!(text, current);
    assert_eq!(notes, [] as [beals_config::MergeNote; 0]);
}

#[test]
fn a_hand_changed_date_the_template_made_a_string_is_a_conflict() {
    let (base, current, new) = (
        "d = 1979-05-27
",
        "d = 1980-01-01
",
        "d = \"soon\"\n",
    );
    let (text, notes) = m(base, current, new);
    assert_eq!(text, current);
    assert_eq!(notes, [note("d", NoteKind::Conflict)]);

    let merged = merge(
        &value(base),
        &value(new),
        &value(current),
        &Shape::Any,
        &MergeRules::default(),
    );
    assert_eq!(merged.value, value(new));
    assert_eq!(merged.notes, [note("d", NoteKind::Conflict)]);
    let text = patch(current, &value(current), &merged.value, &Shape::Any).unwrap();
    assert_eq!(text, new);
}

#[test]
fn a_date_the_file_already_has_keeps_its_spelling() {
    // `old` comes from the caller and can be out of date: the file already holds the new date,
    // spelled another way, so its text stays.
    let text = "d = 1979-05-27 07:32:00Z  # when\n";
    let (old, new) = (
        value("d = 1980-01-01\n"),
        value("d = 1979-05-27T07:32:00Z\n"),
    );
    assert_eq!(patch(text, &old, &new, &Shape::Any).unwrap(), text);
}

#[test]
fn a_date_the_template_added_is_written_as_a_date() {
    let current = "a = 1\nlist = [1979-05-27]\n";
    let new = value(
        "a = 1\nlist = [1979-05-27, 07:32:00]\nd = 1979-05-27T07:32:00Z\n[x]\ny.z = 1979-05-27\n",
    );
    let text = patch(current, &value(current), &new, &Shape::Any).unwrap();
    assert_eq!(value(&text), new, "{text}");
    for part in [
        "list = [1979-05-27, 07:32:00]\n",
        "d = 1979-05-27T07:32:00Z\n",
    ] {
        assert!(text.contains(part), "{part:?} missing in:\n{text}");
    }

    // With the template's text, its line is copied.
    let (text, _) = m(
        "a = 1\n",
        "a = 1\n",
        "a = 1\nd = 1979-05-27 07:32:00Z  # when\n",
    );
    assert_eq!(text, "a = 1\nd = 1979-05-27 07:32:00Z  # when\n");
}

#[test]
fn dates_in_a_list_the_template_changed_are_kept() {
    let base = "l = [1979-05-27 07:32:00Z, 1]\n";
    let (text, notes) = m(base, base, "l = [1979-05-27 07:32:00Z, 2]\n");
    assert_eq!(text, "l = [1979-05-27 07:32:00Z, 2]\n");
    assert_eq!(notes, [] as [beals_config::MergeNote; 0]);

    // A whole list replaced by the template, as a list both changed is one value.
    let merged = merge(
        &value(base),
        &value("l = [1980-01-01, 2]\n"),
        &value("l = [1979-05-27 07:32:00Z, 3]\n"),
        &Shape::Any,
        &MergeRules::default(),
    );
    assert_eq!(merged.value, value("l = [1980-01-01, 2]\n"));
}

#[test]
fn a_comment_a_blank_line_above_an_added_table_comes_along_once() {
    let base = "[a]\nx = 1\n";
    let new = "[a]\nx = 1\n\n# Tasks are plain commands.\n\n# builds\n[b]\ny = 1\n";
    let (text, _) = m(base, base, new);
    assert_eq!(text, new);

    // Not again if the project has it already.
    let current = "# Tasks are plain commands.\n\n[a]\nx = 1\n";
    let (text, _) = m(base, current, new);
    assert_eq!(text, format!("{current}\n# builds\n[b]\ny = 1\n"));

    // The same for a line.
    let new = "[a]\nx = 1\n\n# Colours.\n\n# red\ny = 1\n";
    let (text, _) = m(base, base, new);
    assert_eq!(text, new);
}

#[test]
fn an_added_inline_table_keeps_the_templates_form() {
    let new = "[a]\nx = 1\nenv = { _.file = { path = \"p\", redact = true } }\n";
    let (text, _) = m("[a]\nx = 1\n", "[a]\nx = 1\n", new);
    assert_eq!(text, new);
}

#[test]
fn blocks_the_template_made_a_value_are_replaced() {
    let current = "a = 1\n\n[[b]]\nx = 1\n\n[[b]]\nx = 2\n";
    let (text, _) = m(current, current, "a = 1\nb = \"none\"\n");
    assert_eq!(text, "a = 1\nb = \"none\"\n");
}

#[test]
fn an_inline_table_with_dotted_keys_takes_the_templates_text() {
    let base = "[a]\nenv = { _.file = \"p\" }  # mine\n";
    let (text, _) = m(base, base, "[a]\nenv = { _.file = \"q\" }\n");
    assert_eq!(text, "[a]\nenv = { _.file = \"q\" }  # mine\n");
}

#[test]
fn an_added_table_whose_sections_are_apart_is_copied() {
    let new = "x = 1\n\n# why w\n[w]\na = { b = 1 }\n\n[y]\nk = 1\n\n# why c\n[w.c]\nd = 1 # d\n";
    let (text, _) = m("", "x = 1\n\n[y]\nk = 1\n", new);
    for part in [
        "# why w\n[w]\na = { b = 1 }\n",
        "# why c\n[w.c]\nd = 1 # d\n",
    ] {
        assert!(text.contains(part), "{part:?} missing in:\n{text}");
    }
}
