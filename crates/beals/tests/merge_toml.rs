use beals::merge::{Choice, Conflict, Decisions, Merged, NoteKind, What, merge_toml};

fn m(base: &str, current: &str, new: &str) -> Merged {
    merge_toml("x.toml", base, current, new, &Decisions::new()).unwrap()
}

fn decided(base: &str, current: &str, new: &str, id: &str, choice: Choice) -> Merged {
    let decisions: Decisions = [(id.to_owned(), choice)].into();
    merge_toml("x.toml", base, current, new, &decisions).unwrap()
}

fn only_note(merged: &Merged, kind: NoteKind) {
    assert_eq!(merged.notes.len(), 1, "{:?}", merged.notes);
    assert_eq!(merged.notes[0].kind, kind);
}

#[test]
fn a_comment_only_template_change_is_reported_not_applied() {
    let base = "# old\na = 1\n";
    let new = "# new words\na = 1\n\n# more\n";
    let current = "# mine\na = 1\n";
    let r = m(base, current, new);
    assert_eq!(r.content, current);
    only_note(&r, NoteKind::Kept);
    assert!(
        r.notes[0].detail.contains("only comments or layout"),
        "{}",
        r.notes[0].detail
    );
    // Nothing to say when the project already has the template's text, or the template did not change.
    assert!(m(base, new, new).notes.is_empty());
    assert!(m(new, current, new).notes.is_empty());
}

#[test]
fn comments_that_come_with_a_value_change_are_reported() {
    // The value is merged and the project keeps its own comments: the template's new comment
    // text is not applied, and one note says so.
    let r = m("# old\na = 1\n", "# mine\na = 1\n", "# new words\na = 2\n");
    assert_eq!(r.content, "# mine\na = 2\n");
    only_note(&r, NoteKind::Kept);
    assert!(
        r.notes[0].detail.contains("comment"),
        "{}",
        r.notes[0].detail
    );
}

#[test]
fn a_new_key_brings_its_comment_and_needs_no_note() {
    let r = m("a = 1\n", "a = 1\n", "a = 1\n# about b\nb = 2\n");
    assert!(r.content.contains("# about b"), "{}", r.content);
    assert!(r.notes.is_empty(), "{:?}", r.notes);
}

#[test]
fn comment_notes_are_one_per_file() {
    // Comment-only change and a lost comment together: still one note.
    let r = m("# old\na = 1\n", "# mine\na = 1\n", "# one\n# two\na = 1\n");
    only_note(&r, NoteKind::Kept);
}

#[test]
fn adds_new_key() {
    let r = m("a = 1", "a = 1", "a = 1\nb = 2");
    assert!(r.content.contains("b = 2"), "{}", r.content);
    assert!(r.notes.is_empty());
}

#[test]
fn clash_on_new_key() {
    let r = m("", "a = 1", "a = 2");
    assert_eq!(r.content, "a = 1");
    only_note(&r, NoteKind::Conflict);
    assert!(
        r.notes[0].detail.starts_with("a: kept 1"),
        "{}",
        r.notes[0].detail
    );
}

#[test]
fn updates_untouched() {
    let r = m("a = 1", "a = 1", "a = 2");
    assert_eq!(r.content.trim_end(), "a = 2");
    assert!(r.notes.is_empty());
}

#[test]
fn keeps_when_both_changed() {
    let r = m("a = 1", "a = 3", "a = 2");
    assert_eq!(r.content, "a = 3");
    only_note(&r, NoteKind::Conflict);
}

#[test]
fn same_change_is_quiet() {
    let r = m("a = 1", "a = 2", "a = 2");
    assert_eq!(r.content, "a = 2");
    assert!(r.notes.is_empty());
}

#[test]
fn keeps_user_edit() {
    let r = m("a = 1", "a = 3", "a = 1");
    assert_eq!(r.content, "a = 3");
    assert!(r.notes.is_empty());
}

#[test]
fn deleted_stays_deleted() {
    let r = m("a = 1", "", "a = 2");
    assert_eq!(r.content, "");
    only_note(&r, NoteKind::Deleted);
}

#[test]
fn removed_is_left() {
    let r = m("a = 1\nb = 2", "a = 1\nb = 2", "a = 1");
    assert!(r.content.contains("b = 2"));
    only_note(&r, NoteKind::Removed);
}

#[test]
fn array_is_one_value() {
    let r = m("a = [1]", "a = [1, 9]", "a = [1, 2]");
    assert_eq!(r.content, "a = [1, 9]");
    only_note(&r, NoteKind::Conflict);
}

#[test]
fn preserves_app_text() {
    let current = "# my app\n\n[workspace]\nmembers   =   [ \"crates/*\" ]   # odd\n\n[tasks.run]\nrun  = \"cargo run\"\n";
    let r = m(
        "[workspace]\nmembers = [\"crates/*\"]\n",
        current,
        "[workspace]\nmembers = [\"crates/*\"]\nresolver = \"3\"\n",
    );
    assert!(r.content.contains("resolver = \"3\""), "{}", r.content);
    let mut rest = r.content.as_str();
    for line in current.lines() {
        let at = rest
            .find(line)
            .unwrap_or_else(|| panic!("{line:?} missing or out of order in:\n{}", r.content));
        rest = &rest[at + line.len()..];
    }
    assert!(r.notes.is_empty());
}

#[test]
fn brings_comments_and_nested_tables() {
    let r = m(
        "",
        "[profile.dev]\n",
        "# why\n[profile.dev.package.\"gpui-kit\"]\nopt-level = 3\n",
    );
    assert!(r.content.contains("# why"), "{}", r.content);
    assert!(
        r.content.contains("[profile.dev.package.\"gpui-kit\"]"),
        "{}",
        r.content
    );
    toml::from_str::<toml::Table>(&r.content).unwrap();
}

#[test]
fn inline_table_in_app() {
    let r = m(
        "[d]\nv = \"1\"",
        "d = { v = \"1\", x = true }",
        "[d]\nv = \"2\"",
    );
    let t: toml::Table = toml::from_str(&r.content).unwrap();
    assert_eq!(t["d"]["v"].as_str(), Some("2"), "{}", r.content);
    assert_eq!(t["d"]["x"].as_bool(), Some(true));
}

#[test]
fn replacing_tables_keeps_comments() {
    let r = m(
        "[[bin]]\nname = \"a\"\npath = \"p\"\n",
        "# main binary\n[[bin]]\n# keep this\nname = \"a\"\npath = \"p\"  # p\n",
        "[[bin]]\nname = \"a\"\npath = \"q\"\n",
    );
    for text in ["# main binary", "# keep this", "path = \"q\"  # p"] {
        assert!(
            r.content.contains(text),
            "{text:?} missing in:\n{}",
            r.content
        );
    }
    let r = m(
        "[a]\nx = 1\n",
        "# note about a\n[a]\nx = 1 # why one\n",
        "a = { x = 2 }\n",
    );
    // The file keeps its own form of the table.
    assert_eq!(r.content, "# note about a\n[a]\nx = 2 # why one\n");
}

#[test]
fn a_table_the_template_made_a_value_is_replaced() {
    let base = "[tools]\na = 1\n\n[tools.b]\nversion = \"1\"\n\n[env]\nX = 1\n";
    let new = "[tools]\na = 1\nb = \"2\"\n\n[env]\nX = 1\n";
    let r = m(base, base, new);
    assert_eq!(r.content, new);
    assert!(r.notes.is_empty(), "{:?}", r.notes);
    // And back.
    let back = m(new, new, base);
    assert_eq!(
        toml::from_str::<toml::Table>(&back.content).unwrap(),
        toml::from_str::<toml::Table>(base).unwrap(),
        "{}",
        back.content
    );
    // A comment of the project's that went with the table is reported.
    let mine = base.replace("version", "# mine\nversion");
    let r = m(base, &mine, new);
    assert_eq!(r.content, new);
    only_note(&r, NoteKind::Kept);
    assert!(r.notes[0].detail.contains("yours"), "{}", r.notes[0].detail);
}

#[test]
fn inline_tables_merge_by_key_and_stay_on_one_line() {
    let long =
        "features = [\"one-long-feature\", \"another-long-feature\", \"a-third-long-feature\"]";
    let base = "[d]\nx = { version = \"1\", default-features = false }\n";
    let r = m(
        base,
        "[d]\nx = { version = \"9\", default-features = false }\n",
        &format!("[d]\nx = {{ version = \"2\", default-features = false, {long} }}\n"),
    );
    assert_eq!(
        r.content,
        format!("[d]\nx = {{ version = \"9\", default-features = false, {long} }}\n")
    );
    assert_eq!(r.conflicts.len(), 1);
    assert_eq!(r.conflicts[0].id, "x.toml#d.x.version");
}

#[test]
fn unparseable_current_is_an_error() {
    let err = merge_toml("x.toml", "", "a = ", "a = 1", &Decisions::new()).unwrap_err();
    assert!(format!("{err:#}").contains("x.toml"), "{err:#}");
}

const RUN: &str = "[tasks.run]\nrun = \"x\"\n";
const BUILD: &str = "\n[tasks.build]\nrun = \"y\"\n";

#[test]
fn closing_comment_stays_above_added_table() {
    let current = "[tasks.run]\nrun = \"x\"\n# depends = [\"build\"]\n\n[env]\nA = \"1\"\n";
    let r = m(RUN, current, &format!("{RUN}{BUILD}"));
    assert_eq!(
        r.content,
        "[tasks.run]\nrun = \"x\"\n# depends = [\"build\"]\n\n[tasks.build]\nrun = \"y\"\n\n[env]\nA = \"1\"\n"
    );
}

#[test]
fn closing_comment_stays_above_added_array_table() {
    let base = "[[bin]]\nname = \"a\"\n";
    let current = "[[bin]]\nname = \"a\"\n# path = \"src/a.rs\"\n\n[env]\nA = \"1\"\n";
    let r = m(base, current, &format!("{base}\n[[bin]]\nname = \"b\"\n"));
    assert_eq!(
        r.content,
        "[[bin]]\nname = \"a\"\n# path = \"src/a.rs\"\n\n[[bin]]\nname = \"b\"\n\n[env]\nA = \"1\"\n"
    );
}

#[test]
fn comment_after_blank_line_stays_with_next_table() {
    let current = "[tasks.run]\nrun = \"x\"\n\n# about env\n[env]\nA = \"1\"\n";
    let r = m(RUN, current, &format!("{RUN}{BUILD}"));
    assert_eq!(
        r.content,
        "[tasks.run]\nrun = \"x\"\n\n[tasks.build]\nrun = \"y\"\n\n# about env\n[env]\nA = \"1\"\n"
    );
}

const A_B: [&str; 3] = ["[a]\nb = 1\n", "[a]\nb = 2 # mine\n", "[a]\nb = 3\n"];

#[test]
fn conflict_is_reported_with_id_and_values() {
    let r = m(A_B[0], A_B[1], A_B[2]);
    assert_eq!(
        r.conflicts,
        [Conflict {
            id: "x.toml#a.b".into(),
            path: "x.toml".into(),
            what: What::Key {
                key: "a.b".into(),
                base: Some("1".into()),
                yours: "2".into(),
                template: "3".into(),
            },
        }]
    );
    assert_eq!(r.content, A_B[1]);
    only_note(&r, NoteKind::Conflict);
    // A key the template adds that the project already has, with no base.
    let r = m("", "a = 1", "a = 2");
    assert!(matches!(&r.conflicts[0].what, What::Key { base: None, .. }));
}

#[test]
fn template_choice_replaces_value() {
    let r = decided(A_B[0], A_B[1], A_B[2], "x.toml#a.b", Choice::Template);
    assert_eq!(r.content, "[a]\nb = 3 # mine\n");
    assert!(r.notes.is_empty(), "{:?}", r.notes);
    assert_eq!(r.conflicts.len(), 1);
}

#[test]
fn yours_both_and_leave_keep_the_value() {
    for choice in [Choice::Yours, Choice::Both, Choice::Leave] {
        let r = decided(A_B[0], A_B[1], A_B[2], "x.toml#a.b", choice);
        assert_eq!(r.content, A_B[1], "{choice:?}");
        // Only Leave still asks to be looked at.
        assert_eq!(
            r.notes.len(),
            usize::from(choice == Choice::Leave),
            "{choice:?}"
        );
    }
}

#[test]
fn decisions_for_other_ids_are_ignored() {
    let r = decided(A_B[0], A_B[1], A_B[2], "x.toml#a.c", Choice::Template);
    assert_eq!(r.content, A_B[1]);
    only_note(&r, NoteKind::Conflict);
}

#[test]
fn comments_inside_an_array_are_merged() {
    let base = "run = [\n    # one\n    \"a\",\n    \"b\",\n    \"c\",\n]\n";
    let new = "run = [\n    # one, now with x\n    \"a x\",\n    \"b\",\n    \"c\",\n]\n";
    let r = m(base, base, new);
    assert_eq!(r.content, new);
    assert!(r.notes.is_empty(), "{:?}", r.notes);
    // The project's own comment stays too.
    let mine = |text: &str| text.replace("    \"c\"", "    # mine\n    \"c\"");
    let r = m(base, &mine(base), new);
    assert_eq!(r.content, mine(new));
    assert!(r.notes.is_empty(), "{:?}", r.notes);
    // Both reworded the same comment: the value is merged and the project's comment stays.
    let r = m(base, &base.replace("# one", "# my one"), new);
    assert_eq!(r.content, new.replace("# one, now with x", "# my one"),);
    only_note(&r, NoteKind::Kept);
}

/// Texts whose layouts are hard to edit in place, all with some of the same keys.
const ODD: &[&str] = &[
    "",
    "z = 1\n",
    "a = 1\nz = 1\n",
    "z = nan\na = [1, 2]\n",
    "a = { b = { _.file = \"p\", c = 1 }, d = 2 }\nz = 1\n",
    "a = { b = { _.file = \"q\" }, d = 3 }\n",
    "a.b._.file = \"r\"\na.d = 2\nz = 1\n",
    "z = 1\n[a.b]\nc = 1\n[y]\nk = 1\n[a]\nd = 2 # two\n[a.b._]\nfile = \"p\"\n",
    "[a]\nd = 9\n\n[a.b]\nc = 4\n# last\n",
    "[[a]]\nd = 1\n[y]\nk = 2\n[[a]]\nd = 2\n[a.b]\nc = 1\n",
    "[[a]]\nd = 2\n\n[[a]]\nd = 1\n\n[[a]]\nd = 3\n",
    "a = [\n  1 # one\n  , 2, # two\n]\n",
    "a = [{ d = 1 }, { d = 2, b.c = 1 }]\n[y]\nk = 1\n",
    "[ a . b ]\nc = 1\n[a.\"b\"._]\nfile = \"p\"\n['a'.x]\n[y]\n",
    "[a]\nb = [ # why\n  { c = 1 },\n]\nd = '''\n# x\n'''\n[y.a]\nk = 1\n",
];

#[test]
fn any_layout_can_be_merged() {
    for base in ODD {
        for current in ODD {
            for new in ODD {
                let merge = |decisions: &Decisions| {
                    // It checks itself that the text has the merged values.
                    merge_toml("x.toml", base, current, new, decisions).unwrap_or_else(|e| {
                        panic!("{e:#}\n--- base\n{base}\n--- current\n{current}\n--- new\n{new}")
                    })
                };
                let first = merge(&Decisions::new());
                let ids = first
                    .conflicts
                    .into_iter()
                    .map(|c| (c.id, Choice::Template));
                merge(&ids.collect());
            }
        }
    }
}

#[test]
fn an_empty_file_takes_the_templates_text() {
    let new = "# top\n\n[a]\nx = 1\n\n[b]\n\n[a.c]\n";
    assert_eq!(m("", "\n", new).content, new);
}

#[test]
fn a_chosen_template_array_comes_with_its_comments() {
    let new = "a = [\n    # two\n    2,\n]\n";
    let r = decided("", "a = [1] # mine\n", new, "x.toml#a", Choice::Template);
    assert_eq!(r.content, "a = [\n    # two\n    2,\n] # mine\n");
}
