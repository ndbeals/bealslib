use beals::merge::{Merged, NoteKind, merge_toml};

fn m(base: &str, current: &str, new: &str) -> Merged {
    merge_toml("x.toml", base, current, new).unwrap()
}

fn only_note(merged: &Merged, kind: NoteKind) {
    assert_eq!(merged.notes.len(), 1, "{:?}", merged.notes);
    assert_eq!(merged.notes[0].kind, kind);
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
    for text in ["# note about a", "# why one", "a = { x = 2 }"] {
        assert!(
            r.content.contains(text),
            "{text:?} missing in:\n{}",
            r.content
        );
    }
}

#[test]
fn unparseable_current_is_an_error() {
    let err = merge_toml("x.toml", "", "a = ", "a = 1").unwrap_err();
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
