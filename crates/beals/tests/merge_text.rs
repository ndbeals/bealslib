use beals::merge::{Choice, Conflict, Decisions, Merged, NoteKind, What, merge_lines, merge_text};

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
        &Decisions::new(),
    )
    .unwrap();
    assert_eq!(m.content, "one\n2\n3\n4\nfive\n");
    assert!(m.notes.is_empty());
}

#[test]
fn text_conflict_has_markers_and_a_note() {
    let m = merge_text("f", "a\n", "mine\n", "theirs\n", &Decisions::new()).unwrap();
    assert!(m.content.contains("<<<<<<< yours") && m.content.contains(">>>>>>> template"));
    assert!(matches!(m.notes[0].kind, NoteKind::Conflict));
}

const BASE: &str = "1\n2\n3\n4\n5\n6\n7\n8\n9\n";
const YOURS: &str = "1\nY2\n3\n4\n5\n6\n7\nY8\n9\n";
const THEIRS: &str = "1\nT2\n3\n4\n5\n6\n7\nT8\n9\n";
const MARKED_8: &str = "<<<<<<< yours\nY8\n=======\nT8\n>>>>>>> template\n";

fn two(decisions: &[(&str, Choice)]) -> Merged {
    let decisions: Decisions = decisions
        .iter()
        .map(|(id, c)| ((*id).to_owned(), *c))
        .collect();
    merge_text("f", BASE, YOURS, THEIRS, &decisions).unwrap()
}

fn conflict_notes(m: &Merged) -> Vec<&str> {
    m.notes
        .iter()
        .filter(|n| n.kind == NoteKind::Conflict)
        .map(|n| n.detail.as_str())
        .collect()
}

#[test]
fn no_decisions_is_todays_output() {
    // Captured from the code before decisions existed.
    let today = "1\n<<<<<<< yours\nY2\n=======\nT2\n>>>>>>> template\n3\n4\n5\n6\n7\n<<<<<<< yours\nY8\n=======\nT8\n>>>>>>> template\n9\n";
    let m = two(&[]);
    assert_eq!(m.content, today);
    assert_eq!(conflict_notes(&m), ["2 conflict(s)"]);
    let m = merge_text("f", "a\n", "mine\n", "theirs\n", &Decisions::new()).unwrap();
    assert_eq!(
        m.content,
        "<<<<<<< yours\nmine\n=======\ntheirs\n>>>>>>> template\n"
    );
}

#[test]
fn conflicts_are_structured() {
    let m = two(&[]);
    let hunk = |id: &str, base: &str, yours: &str, template: &str| Conflict {
        id: id.into(),
        path: "f".into(),
        what: What::Hunk {
            base: base.into(),
            yours: yours.into(),
            template: template.into(),
        },
    };
    assert_eq!(
        m.conflicts,
        [
            hunk("f#0", "2\n", "Y2\n", "T2\n"),
            hunk("f#1", "8\n", "Y8\n", "T8\n")
        ]
    );
}

#[test]
fn each_choice() {
    let first = |text: &str| format!("1\n{text}3\n4\n5\n6\n7\n{MARKED_8}9\n");
    for (choice, text) in [
        (Choice::Yours, "Y2\n"),
        (Choice::Template, "T2\n"),
        (Choice::Both, "Y2\nT2\n"),
    ] {
        let m = two(&[("f#0", choice)]);
        assert_eq!(m.content, first(text), "{choice:?}");
        assert_eq!(conflict_notes(&m), ["1 conflict(s)"], "{choice:?}");
    }
    // Every hunk decided: no Conflict note.
    for choice in [Choice::Yours, Choice::Template, Choice::Both] {
        let m = two(&[("f#0", choice), ("f#1", choice)]);
        assert!(conflict_notes(&m).is_empty(), "{choice:?}: {:?}", m.notes);
        assert!(!m.content.contains("<<<<<<<"), "{}", m.content);
    }
    let m = two(&[("f#0", Choice::Yours), ("f#1", Choice::Template)]);
    assert_eq!(m.content, "1\nY2\n3\n4\n5\n6\n7\nT8\n9\n");
    // Leave keeps the markers and the note: the count is undecided plus left.
    let m = two(&[("f#0", Choice::Leave), ("f#1", Choice::Leave)]);
    assert_eq!(m.content, two(&[]).content);
    assert_eq!(conflict_notes(&m), ["2 conflict(s)"]);
    let m = two(&[("f#0", Choice::Leave), ("f#1", Choice::Template)]);
    assert_eq!(
        m.content,
        "1\n<<<<<<< yours\nY2\n=======\nT2\n>>>>>>> template\n3\n4\n5\n6\n7\nT8\n9\n"
    );
    assert_eq!(conflict_notes(&m), ["1 conflict(s)"]);
}

#[test]
fn unknown_decision_ids_are_ignored() {
    let plain = two(&[]);
    let m = two(&[
        ("f#9", Choice::Template),
        ("g#0", Choice::Yours),
        ("f#x", Choice::Both),
    ]);
    assert_eq!(m.content, plain.content);
    assert_eq!(conflict_notes(&m), ["2 conflict(s)"]);
}

#[test]
fn conflict_on_the_last_line_without_a_newline() {
    let run = |choice| {
        let decisions: Decisions = [("f#0".to_owned(), choice)].into();
        merge_text("f", "a", "b", "c", &decisions).unwrap().content
    };
    assert_eq!(run(Choice::Yours), "b");
    assert_eq!(run(Choice::Template), "c");
    assert_eq!(run(Choice::Both), "b\nc");
}

fn base_of(text: &str) -> String {
    format!("{text}1\n2\n")
}

#[test]
fn marker_lines_in_the_text_are_just_text() {
    // A file that already holds marker-like lines is merged like any other.
    let long = format!("{} yours\n", "<".repeat(40));
    let base = format!("{long}x\n1\n2\n3\n4\n5\n6\n7\n8\n");
    let m = merge_text(
        "f",
        &base,
        &base.replace("x\n", "Y\n"),
        &base.replace("x\n", "T\n"),
        &Decisions::new(),
    )
    .unwrap();
    let What::Hunk {
        base,
        yours,
        template,
    } = &m.conflicts[0].what
    else {
        panic!()
    };
    assert_eq!(
        (
            m.conflicts.len(),
            base.as_str(),
            yours.as_str(),
            template.as_str()
        ),
        (1, "x\n", "Y\n", "T\n")
    );
    let m = merge_text(
        "f",
        &base_of(&long),
        &base_of(&long),
        &base_of(&long),
        &Decisions::new(),
    )
    .unwrap();
    assert!(m.conflicts.is_empty());
}

#[test]
fn a_line_of_hundreds_of_marker_characters_still_merges() {
    let long = "<".repeat(300);
    let body = |two: &str| format!("{long}\n1\n{two}\n3\n");
    let m = merge_text(
        "f",
        &body("2"),
        &body("mine"),
        &body("theirs"),
        &Decisions::new(),
    )
    .unwrap();
    assert!(
        m.content
            .contains("<<<<<<< yours\nmine\n=======\ntheirs\n>>>>>>> template\n"),
        "{}",
        m.content
    );
    assert_eq!(conflict_notes(&m), ["1 conflict(s)"]);
    // No structure to offer, but the plain merge is there.
    assert!(m.conflicts.is_empty());
}
