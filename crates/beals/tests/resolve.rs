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
fn undecided_defaults() {
    let mut r = Resolver::new(
        vec![key("a", "x.toml#a.b"), hunk("a", "CLAUDE.md#0")],
        vec![],
    );
    assert_eq!(
        decided(enter(&mut r)),
        [
            ("a".to_owned(), "CLAUDE.md#0".to_owned(), Choice::Leave),
            ("a".to_owned(), "x.toml#a.b".to_owned(), Choice::Yours),
        ]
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
    assert_eq!(decided(enter(&mut r))[0].2, Choice::Yours);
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
    assert_eq!(decided(enter(&mut r)).len(), 2);
}
