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
fn lines_put_a_new_rule_above_the_projects_first_negation() {
    // Git uses the last matching line: the project's negation must stay below the new rule.
    let m = merge_lines(
        ".gitignore",
        "build/\n",
        "build/\n!build/keep\n",
        "build/\ndist/\n!dist/keep\n",
    );
    assert_eq!(m.content, "build/\ndist/\n!build/keep\n!dist/keep\n");
    // With no negation of its own, the project's file just gets the lines at the end.
    let m = merge_lines(".gitignore", "a\n", "a\n", "a\ndist/\n!dist/keep\n");
    assert_eq!(m.content, "a\ndist/\n!dist/keep\n");
}

#[test]
fn lines_above_the_anchor_do_not_split_the_projects_comment_from_it() {
    let m = merge_lines(
        ".gitignore",
        "",
        "a\n# my exception\n# (two lines)\n!keep\n",
        "dist/\n",
    );
    assert_eq!(
        m.content,
        "a\ndist/\n# my exception\n# (two lines)\n!keep\n"
    );
    let m = merge_lines(
        ".gitattributes",
        "",
        "# mine\n*.png binary\n",
        "* text=auto\n",
    );
    assert_eq!(m.content, "* text=auto\n# mine\n*.png binary\n");
}

#[test]
fn lines_attributes_for_all_files_go_on_top() {
    let m = merge_lines(
        ".gitattributes",
        "",
        "*.png binary\n*.rs text\n",
        "*.sh text eol=lf\n* text=auto\n",
    );
    assert_eq!(
        m.content,
        "* text=auto\n*.sh text eol=lf\n*.png binary\n*.rs text\n"
    );
    // Nothing of the project's to go above: it ends up last like any other line.
    let m = merge_lines(".gitattributes", "", "# nothing\n", "* text=auto\n");
    assert_eq!(m.content, "# nothing\n* text=auto\n");
}

#[test]
fn lines_a_comment_comes_with_the_line_under_it_and_only_once() {
    let new = "# Build\ntarget/\n# Docs\ndocs/out/\n";
    // Only the added line brings its comment, not the comment of a line the project has.
    let m = merge_lines(".gitignore", "target/\n", "target/\n", new);
    assert_eq!(m.content, "target/\n# Docs\ndocs/out/\n");
    // A comment the project already has is not added again.
    let m = merge_lines(".gitignore", "", "# Docs\nmine/\n", new);
    assert_eq!(m.content, "# Docs\nmine/\n# Build\ntarget/\ndocs/out/\n");
    // A comment before a blank line belongs to nothing.
    let m = merge_lines(".gitignore", "", "x\n", "# lonely\n\ntarget/\n");
    assert_eq!(m.content, "x\n\ntarget/\n");
}

#[test]
fn lines_say_when_the_project_sets_a_pattern_itself() {
    let m = merge_lines(
        ".gitattributes",
        "",
        "*.png binary\n",
        "*.png -text\n*.rs text\n",
    );
    assert_eq!(m.content, "*.rs text\n*.png binary\n");
    let [note] = m.notes.as_slice() else {
        panic!("{:?}", m.notes)
    };
    assert_eq!(note.kind, NoteKind::Kept);
    assert_eq!(
        note.detail,
        "*.png -text: not added, the project sets this pattern itself"
    );
}

#[test]
fn lines_a_file_without_a_final_newline_still_gets_whole_lines() {
    let m = merge_lines(".gitignore", "", "x", "y\n");
    assert_eq!(m.content, "x\ny\n");
    // The same above an anchor, where the new lines go in the middle.
    let m = merge_lines(".gitignore", "", "a\n!k", "y\n");
    assert_eq!(m.content, "a\ny\n!k\n");
}

const GROUPS: &str = "# One\na/\nb/\n\n# Two\nc/\n\n# Three\nd/\n";

#[test]
fn lines_keep_a_blank_line_between_the_groups_they_add() {
    // Nothing at the very start of the file or of the lines added.
    let m = merge_lines(".gitignore", "", "", GROUPS);
    assert_eq!(m.content, GROUPS);
    // A group that is not added leaves one blank line between its neighbours, not two.
    let m = merge_lines(".gitignore", "", "c/\n", GROUPS);
    assert_eq!(m.content, "c/\n# One\na/\nb/\n\n# Three\nd/\n");
    // Lines of one group stay together.
    let m = merge_lines(".gitignore", "", "# One\na/\n", GROUPS);
    assert_eq!(m.content, GROUPS);
}

#[test]
fn lines_start_an_added_group_after_a_blank_line_unless_there_is_one() {
    let new = "# One\na/\n\n# Two\nc/\n";
    let m = merge_lines(".gitignore", "# One\na/\n", "# One\na/\n", new);
    assert_eq!(m.content, "# One\na/\n\n# Two\nc/\n");
    let m = merge_lines(".gitignore", "# One\na/\n", "# One\na/\n\n", new);
    assert_eq!(m.content, "# One\na/\n\n# Two\nc/\n");
    // The same without a final newline.
    let m = merge_lines(".gitignore", "# One\na/\n", "# One\na/", new);
    assert_eq!(m.content, "# One\na/\n\n# Two\nc/\n");
}

#[test]
fn lines_add_no_blank_line_where_nothing_is_added() {
    // An update where the template did not change, with the project's file missing a group or
    // spaced its own way.
    for current in ["", "a/\n", "c/\n\n\nd/\n", GROUPS, "x\n"] {
        let m = merge_lines(".gitignore", GROUPS, current, GROUPS);
        assert_eq!(m.content, current);
        assert!(m.notes.is_empty(), "{:?}", m.notes);
    }
    // Everything in the project already: the blank lines of the template are not copied.
    let m = merge_lines(".gitignore", "", "a/\nb/\nc/\nd/\n", GROUPS);
    assert_eq!(m.content, "a/\nb/\nc/\nd/\n");
}

#[test]
fn lines_add_a_rule_right_under_its_group_when_the_project_has_the_rules_above_it() {
    let base = "# Build\ntarget/\n\n# Editor\n/.vscode/\n";
    let new = "# Build\ntarget/\n\n# Editor\n/.vscode/\n/.idea/\n";
    let m = merge_lines(".gitignore", base, base, new);
    assert_eq!(m.content, new);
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

#[test]
fn lines_attributes_never_override_the_projects_specific_rules() {
    let merged = |current: &str, new: &str| merge_lines(".gitattributes", "", current, new).content;
    // Overlapping patterns that are spelled differently.
    assert_eq!(
        merged(
            "* text=auto\n\n# mine\nscripts/*.sh text eol=crlf\n",
            "*.sh text eol=lf\n"
        ),
        "* text=auto\n*.sh text eol=lf\n\n# mine\nscripts/*.sh text eol=crlf\n"
    );
    // The rule for all files can be the last one, without a line break.
    assert_eq!(
        merged("*.png binary\n* text=auto", "*.sh text eol=lf\n"),
        "*.png binary\n* text=auto\n*.sh text eol=lf\n"
    );
}
