use beals::merge::{NoteKind, merge_lines, merge_text};

#[test]
fn lines_appends_only_what_the_template_added() {
    // base a,b ; user deleted a, added mine ; template added c
    let m = merge_lines(".gitignore", "a\nb\n", "b\nmine\n", "a\nb\nc\n");
    assert_eq!(m.content, "b\nmine\nc\n");
}

#[test]
fn lines_with_empty_base_appends_missing() {
    assert_eq!(
        merge_lines(".gitignore", "", "x\ny", "y\nz\n").content,
        "x\ny\nz\n"
    );
}

#[test]
fn lines_reports_removed_and_keeps_it() {
    let m = merge_lines(".gitignore", "a\nb\n", "a\nb\n", "a\n");
    assert_eq!(m.content, "a\nb\n");
    assert!(matches!(m.notes[0].kind, NoteKind::Removed));
}

#[test]
fn lines_never_override_project_rules_or_add_orphan_comments() {
    let m = merge_lines(
        "sub/.gitattributes",
        "",
        "*.cmd text eol=crlf\n*.png binary\n",
        "# LF\n* text=auto eol=lf\n# Windows\n*.cmd text eol=crlf\n# Images\n*.png -text\n",
    );
    assert_eq!(
        m.content,
        "# LF\n* text=auto eol=lf\n*.cmd text eol=crlf\n*.png binary\n"
    );
    assert_eq!(m.notes.len(), 1);
    assert!(matches!(m.notes[0].kind, NoteKind::Kept));
}

#[test]
fn text_merges_separate_edits() {
    let m = merge_text(
        "f",
        "1\n2\n3\n4\n5\n",
        "one\n2\n3\n4\n5\n",
        "1\n2\n3\n4\nfive\n",
    )
    .unwrap();
    assert_eq!(m.content, "one\n2\n3\n4\nfive\n");
    assert!(m.notes.is_empty());
}

#[test]
fn text_conflict_has_markers_and_a_note() {
    let m = merge_text("f", "a\n", "mine\n", "theirs\n").unwrap();
    assert!(m.content.contains("<<<<<<< yours") && m.content.contains(">>>>>>> template"));
    assert!(matches!(m.notes[0].kind, NoteKind::Conflict));
}
