use beals::engine::TemplateConflict;
use beals::merge::{Choice, Conflict, Note, NoteKind, What};
use beals::tui::resolve::{ResolveOutcome, Resolver};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

fn key(template: &str, id: &str) -> TemplateConflict {
    TemplateConflict {
        template: template.into(),
        conflict: Conflict {
            id: id.into(),
            path: id.split('#').next().unwrap().into(),
            what: What::Key {
                key: "a.b".into(),
                base: Some("1".into()),
                yours: "2".into(),
                template: "3".into(),
            },
        },
    }
}

fn hunk(template: &str, id: &str) -> TemplateConflict {
    TemplateConflict {
        template: template.into(),
        conflict: Conflict {
            id: id.into(),
            path: id.split('#').next().unwrap().into(),
            what: What::Hunk {
                base: "BASELINE\n".into(),
                yours: "mine\n".into(),
                template: "theirs\n".into(),
            },
        },
    }
}

fn press(r: &mut Resolver, c: char) -> Option<ResolveOutcome> {
    r.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE))
}

fn enter(r: &mut Resolver) -> Option<ResolveOutcome> {
    r.key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
}

fn decided(outcome: Option<ResolveOutcome>) -> Vec<(String, String, Choice)> {
    let Some(ResolveOutcome::Done(all)) = outcome else {
        panic!("expected Done")
    };
    all.iter()
        .flat_map(|(t, d)| d.iter().map(move |(id, c)| (t.clone(), id.clone(), *c)))
        .collect()
}

fn screen(r: &Resolver) -> String {
    let mut terminal = Terminal::new(TestBackend::new(110, 30)).unwrap();
    terminal.draw(|frame| r.render(frame)).unwrap();
    let buffer = terminal.backend().buffer();
    (0..buffer.area.height)
        .map(|y| {
            (0..buffer.area.width)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn decisions_use_ids_and_template_names() {
    let mut r = Resolver::new(vec![key("a", "x.toml#a.b"), key("b", "y.toml#c")], vec![]);
    assert!(press(&mut r, 't').is_none());
    assert!(press(&mut r, 'n').is_none());
    assert!(press(&mut r, 'y').is_none());
    assert_eq!(
        decided(enter(&mut r)),
        [
            ("a".to_owned(), "x.toml#a.b".to_owned(), Choice::Template),
            ("b".to_owned(), "y.toml#c".to_owned(), Choice::Yours),
        ]
    );
}

#[test]
fn arrows_and_p_move_too() {
    let mut r = Resolver::new(
        vec![key("a", "x#1"), key("a", "x#2"), key("a", "x#3")],
        vec![],
    );
    r.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
    r.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
    press(&mut r, 't');
    press(&mut r, 'p');
    press(&mut r, 'y');
    r.key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
    press(&mut r, 't');
    let got = decided(enter(&mut r));
    assert_eq!(
        got.iter()
            .map(|(_, id, c)| (id.as_str(), *c))
            .collect::<Vec<_>>(),
        [
            ("x#1", Choice::Template),
            ("x#2", Choice::Yours),
            ("x#3", Choice::Template)
        ]
    );
}

#[test]
fn undecided_conflicts_are_left_out_so_the_merge_defaults_and_notes_them() {
    let both = || {
        Resolver::new(
            vec![key("a", "x.toml#a.b"), hunk("a", "CLAUDE.md#0")],
            vec![],
        )
    };
    let mut r = both();
    assert_eq!(decided(enter(&mut r)), []);
    let mut r = both();
    press(&mut r, 'y');
    assert_eq!(
        decided(enter(&mut r)),
        [("a".to_owned(), "x.toml#a.b".to_owned(), Choice::Yours)]
    );
}

#[test]
fn both_only_for_hunks() {
    let mut r = Resolver::new(vec![key("a", "x.toml#a.b")], vec![]);
    press(&mut r, 'o');
    press(&mut r, 'l');
    assert!(
        !screen(&r).contains("[both]") && !screen(&r).contains("[leave]"),
        "{}",
        screen(&r)
    );
    assert!(
        decided(enter(&mut r)).is_empty(),
        "o and l record nothing for a key"
    );
    for (c, want) in [
        ('o', Choice::Both),
        ('l', Choice::Leave),
        ('y', Choice::Yours),
        ('t', Choice::Template),
    ] {
        let mut r = Resolver::new(vec![hunk("a", "f#0")], vec![]);
        press(&mut r, c);
        assert_eq!(decided(enter(&mut r))[0].2, want, "{c}");
    }
}

#[test]
fn base_toggle_shows_base_text() {
    let mut r = Resolver::new(vec![hunk("a", "f#0")], vec![]);
    let before = screen(&r);
    assert!(
        before.contains("mine") && before.contains("theirs"),
        "{before}"
    );
    assert!(!before.contains("BASELINE"), "{before}");
    press(&mut r, 'b');
    assert!(screen(&r).contains("BASELINE"), "{}", screen(&r));
    press(&mut r, 'b');
    assert!(!screen(&r).contains("BASELINE"));
}

#[test]
fn a_tall_hunk_scrolls() {
    let lines = |tag: &str| (1..=60).map(|n| format!("{tag}{n}\n")).collect::<String>();
    let mut conflict = hunk("a", "f#0");
    conflict.conflict.what = What::Hunk {
        base: "b\n".into(),
        yours: lines("Y"),
        template: lines("T"),
    };
    let mut r = Resolver::new(vec![conflict, hunk("a", "f#1")], vec![]);
    let page = |r: &mut Resolver, code| r.key(KeyEvent::new(code, KeyModifiers::NONE));
    assert!(!screen(&r).contains("Y60"), "{}", screen(&r));
    for _ in 0..8 {
        page(&mut r, KeyCode::PageDown);
    }
    assert!(
        screen(&r).contains("Y60") && screen(&r).contains("T60"),
        "{}",
        screen(&r)
    );
    assert!(!screen(&r).contains("Y1 "), "scrolled past the top");
    // Past the end stops at the last line, and PageUp comes back.
    for _ in 0..50 {
        page(&mut r, KeyCode::PageDown);
    }
    assert!(screen(&r).contains("Y60"), "{}", screen(&r));
    for _ in 0..50 {
        page(&mut r, KeyCode::PageUp);
    }
    assert!(screen(&r).contains("Y1 "), "{}", screen(&r));
    // Moving to another conflict starts at the top again.
    page(&mut r, KeyCode::PageDown);
    press(&mut r, 'n');
    press(&mut r, 'p');
    assert!(screen(&r).contains("Y1 "), "{}", screen(&r));
}

#[test]
fn the_list_marks_decided_conflicts_and_groups_by_file() {
    let mut r = Resolver::new(
        vec![
            hunk("a", "f.md#0"),
            hunk("a", "f.md#1"),
            key("b", "x.toml#a.b"),
        ],
        vec![],
    );
    let text = screen(&r);
    assert_eq!(
        text.matches("f.md (a)").count(),
        1,
        "one header per file: {text}"
    );
    assert!(!text.contains("[template]"), "nothing decided yet: {text}");
    press(&mut r, 't');
    assert!(screen(&r).contains("[template]"), "{}", screen(&r));
}

#[test]
fn the_summary_counts_the_other_notes() {
    let note = |kind| Note {
        kind,
        path: "p".into(),
        detail: "d".into(),
    };
    let r = Resolver::new(
        vec![key("a", "x#1")],
        vec![
            note(NoteKind::Kept),
            note(NoteKind::Removed),
            note(NoteKind::Removed),
            note(NoteKind::Conflict),
        ],
    );
    let text = screen(&r);
    assert!(
        text.contains("3 other notes") && text.contains("removed 2") && text.contains("kept 1"),
        "{text}"
    );
}

#[test]
fn esc_and_ctrl_c_cancel() {
    let mut r = Resolver::new(vec![key("a", "x#1")], vec![]);
    assert!(matches!(
        r.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
        Some(ResolveOutcome::Cancelled)
    ));
    assert!(matches!(
        r.key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)),
        Some(ResolveOutcome::Cancelled)
    ));
}

#[test]
fn release_events_ignored() {
    let mut r = Resolver::new(vec![key("a", "x#1"), key("a", "x#2")], vec![]);
    for kind in [KeyEventKind::Release, KeyEventKind::Repeat] {
        for c in ['t', 'n', 'b'] {
            assert!(
                r.key(KeyEvent::new_with_kind(
                    KeyCode::Char(c),
                    KeyModifiers::NONE,
                    kind
                ))
                .is_none()
            );
        }
        assert!(
            r.key(KeyEvent::new_with_kind(
                KeyCode::Esc,
                KeyModifiers::NONE,
                kind
            ))
            .is_none()
        );
        assert!(
            r.key(KeyEvent::new_with_kind(
                KeyCode::Enter,
                KeyModifiers::NONE,
                kind
            ))
            .is_none()
        );
    }
    // Nothing was chosen or moved: the press of y lands on the first conflict.
    press(&mut r, 'y');
    assert_eq!(
        decided(enter(&mut r)),
        [("a".to_owned(), "x#1".to_owned(), Choice::Yours)]
    );
}

#[test]
fn uppercase_keys_work_with_caps_lock() {
    let mut r = Resolver::new(vec![key("a", "x#1"), key("a", "x#2")], vec![]);
    press(&mut r, 'T');
    press(&mut r, 'N');
    press(&mut r, 'Y');
    assert_eq!(
        decided(enter(&mut r)),
        [
            ("a".to_owned(), "x#1".to_owned(), Choice::Template),
            ("a".to_owned(), "x#2".to_owned(), Choice::Yours),
        ]
    );
}

#[test]
fn the_summary_counts_clean_merges() {
    let r = Resolver::new(vec![key("a", "x#1")], vec![]).with_clean_merges(2);
    assert!(screen(&r).contains("2 clean merges"), "{}", screen(&r));
    let r = Resolver::new(vec![key("a", "x#1")], vec![]);
    assert!(screen(&r).contains("0 clean merges"), "{}", screen(&r));
}

#[test]
fn a_very_long_line_can_be_scrolled_to_its_end() {
    // One character that shows nowhere else on the screen, so a wrap cannot split it.
    let long = format!("{}Z\n", "x".repeat(499));
    let mut c = hunk("a", "f#0");
    c.conflict.what = What::Hunk {
        base: "base\n".into(),
        yours: long.clone(),
        template: long,
    };
    let mut r = Resolver::new(vec![c], vec![]);
    // A narrow terminal: the line wraps to dozens of rows in a pane a few rows high.
    let draw = |r: &Resolver| {
        let mut terminal = Terminal::new(TestBackend::new(40, 12)).unwrap();
        terminal.draw(|frame| r.render(frame)).unwrap();
        let buffer = terminal.backend().buffer();
        (0..buffer.area.height)
            .flat_map(|y| (0..buffer.area.width).map(move |x| (x, y)))
            .map(|(x, y)| buffer[(x, y)].symbol().to_owned())
            .collect::<String>()
    };
    assert!(!draw(&r).contains('Z'));
    for _ in 0..10 {
        r.key(KeyEvent::new(KeyCode::PageDown, KeyModifiers::NONE));
    }
    assert!(draw(&r).contains('Z'), "{}", draw(&r));
}
